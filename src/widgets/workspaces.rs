//! DriftWM windows and Hyprland workspaces with application icons.
//! DriftWM streams snapshots over IPC. Its state file is a fallback.
//! Hyprland uses Lua dispatchers and JSON output from hyprctl.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{Box, Button, Orientation};
use gtk4 as gtk;
use serde::Deserialize;

use crate::{
    monitor::{Monitor, command},
    util::{icon_for_class, image_for_icon},
};

mod map;
mod projects;
mod stream;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use map::{Camera, MapWindow};

// DriftWM's dynamic zoom floor can be exactly 50% on compact layouts.
// Keep in sync with [zoom].interact_min and overview.py.
const PICK_LIMIT: f64 = 0.501;

#[derive(Deserialize)]
struct HWorkspace {
    #[serde(default)]
    id: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    lastwindow: String,
}

#[derive(Deserialize)]
struct HActive {
    id: i32,
}

#[derive(Deserialize)]
struct HClient {
    address: String,
    #[serde(default)]
    class: String,
}

#[derive(Deserialize)]
struct DriftWindow {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    app_id: String,
    #[serde(default)]
    position: [i64; 2],
    #[serde(default)]
    size: [i32; 2],
    #[serde(default)]
    is_focused: bool,
    #[serde(default)]
    is_widget: bool,
}

impl DriftWindow {
    fn into_map(self) -> Option<MapWindow> {
        if self.is_widget || (self.app_id.is_empty() && self.id.is_none()) {
            return None;
        }
        // A client can publish a frame before setting its app_id and title.
        // It is still selectable by ID and must not disappear from the graph.
        let title = match self.id {
            Some(id) if self.title.trim().is_empty() && self.app_id.is_empty() => {
                format!("Window {id}")
            }
            _ => self.title,
        };
        Some(MapWindow {
            id: self.id,
            pid: self.pid,
            app_id: self.app_id,
            title,
            position: self.position,
            size: self.size,
            focused: self.is_focused,
        })
    }
}

#[derive(Deserialize)]
struct Pinned {
    position: [i32; 2],
    size: [i32; 2],
}

#[derive(Default, PartialEq)]
struct Snapshot {
    layout_short: String,
    windows: Vec<MapWindow>,
    active_output: Option<String>,
    picker_active: bool,
    search_active: bool,
    fullscreen: HashMap<String, Option<u64>>,
    pinned: Vec<(String, [i32; 2], [i32; 2])>,
    views: HashMap<String, [Option<f64>; 3]>,
}

#[derive(Clone, PartialEq)]
struct WsItem {
    label: String,
    icon: String,
    focused: bool,
    dispatch: String,
}

#[derive(Clone, PartialEq)]
struct WsData {
    regular: Vec<WsItem>,
    special: Option<WsItem>,
}

fn driftwm_state_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("driftwm").join("state"))
}

pub fn is_driftwm() -> bool {
    if std::env::var("XDG_CURRENT_DESKTOP")
        .map(|s| s.eq_ignore_ascii_case("driftwm"))
        .unwrap_or(false)
    {
        return true;
    }
    if std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        return false;
    }
    driftwm_state_path().is_some_and(|p| p.exists())
}

fn parse_driftwm_state(content: &str) -> Snapshot {
    let mut state = Snapshot::default();
    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (output, field) = key
            .strip_prefix("outputs.")
            .and_then(|k| k.rsplit_once('.'))
            .unwrap_or(("", key));
        match field {
            "layout_short" => state.layout_short = value.to_owned(),
            "windows" => {
                let wins: Vec<DriftWindow> = serde_json::from_str(value).unwrap_or_default();
                state.windows = wins.into_iter().filter_map(DriftWindow::into_map).collect();
            }
            "fullscreen" if value.starts_with('{') => {
                let id = serde_json::from_str::<serde_json::Value>(value)
                    .ok()
                    .and_then(|w| w["id"].as_u64());
                state.fullscreen.insert(output.to_owned(), id);
            }
            "pinned" => {
                let items: Vec<Pinned> = serde_json::from_str(value).unwrap_or_default();
                state.pinned.extend(
                    items
                        .into_iter()
                        .map(|p| (output.to_owned(), p.position, p.size)),
                );
            }
            "camera_x" | "x" | "camera_y" | "y" | "zoom" => {
                let i = match field {
                    "zoom" => 2,
                    "y" | "camera_y" => 1,
                    _ => 0,
                };
                state.views.entry(output.into()).or_default()[i] =
                    value.parse::<f64>().ok().filter(|v| v.is_finite());
            }
            _ => {}
        }
    }
    state
}

fn fetch_driftwm_workspaces() -> Snapshot {
    let content = driftwm_state_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();
    parse_driftwm_state(&content)
}

fn special_dispatch(name: &str) -> String {
    // The dispatcher is one hyprctl argument. Quote only the Lua string.
    format!(
        r#"hl.dsp.workspace.toggle_special("{}")"#,
        name.escape_debug()
    )
}

async fn fetch_hyprland_workspaces() -> Option<WsData> {
    let workspaces: Vec<HWorkspace> =
        serde_json::from_str(&command(&["hyprctl", "-j", "workspaces"]).await?).ok()?;
    let active =
        serde_json::from_str::<HActive>(&command(&["hyprctl", "-j", "activeworkspace"]).await?)
            .ok()?
            .id;
    let clients: Vec<HClient> =
        serde_json::from_str(&command(&["hyprctl", "-j", "clients"]).await?).ok()?;

    let mut addr_map: HashMap<String, String> = HashMap::new();
    for c in &clients {
        addr_map.insert(c.address.clone(), c.class.clone());
    }

    let mut regular_by_id: Vec<(i32, WsItem)> = Vec::new();
    let mut special = None;
    let mut wses = workspaces;
    wses.sort_by_key(|w| w.id);
    for w in wses {
        let class = addr_map.get(&w.lastwindow).cloned().unwrap_or_default();
        let focused = w.id == active;
        if w.id > 0 {
            regular_by_id.push((
                w.id,
                WsItem {
                    label: format!("Workspace {}", w.id),
                    icon: icon_for_class(&class),
                    focused,
                    dispatch: format!("hl.dsp.focus({{workspace={}}})", w.id),
                },
            ));
        } else if special.is_none() {
            let icon = if class.is_empty() {
                "view-app-grid-symbolic".to_string()
            } else {
                icon_for_class(&class)
            };
            let name = w
                .name
                .strip_prefix("special:")
                .unwrap_or(&w.name)
                .to_string();
            special = Some(WsItem {
                label: name.clone(),
                icon,
                focused,
                dispatch: special_dispatch(&name),
            });
        }
    }
    regular_by_id.sort_by_key(|(id, _)| *id);
    let regular = regular_by_id.into_iter().map(|(_, item)| item).collect();
    Some(WsData { regular, special })
}

fn make_item_button(item: &WsItem, is_special: bool) -> Button {
    let btn = Button::new();
    btn.add_css_class("ws");
    btn.set_tooltip_text(Some(&item.label));
    if is_special {
        btn.add_css_class("special");
    }
    if item.focused {
        btn.add_css_class("focused");
    }
    let img = image_for_icon(&item.icon, 22);
    btn.set_child(Some(&img));
    let cmd = item.dispatch.clone();
    btn.connect_clicked(move |_| {
        let cmd = cmd.clone();
        gtk::glib::spawn_future_local(async move {
            let _ = command(&["hyprctl", "dispatch", &cmd]).await;
        });
    });
    btn
}

fn viewport(state: &Snapshot, output: &str, size: [f64; 2]) -> Option<Camera> {
    let local = state.views.get(output).filter(|_| !output.is_empty());
    let [Some(x), Some(y), Some(zoom)] = *local.or_else(|| state.views.get(""))? else {
        return None;
    };
    if zoom <= 0.0 {
        return None;
    }
    let viewport = [size[0] / zoom, size[1] / zoom];
    // Since DriftWM 0.16, per-output cameras also report the center with Y up.
    Some(Camera {
        center: [x, y],
        viewport,
    })
}

// A modern DriftWM focus request also reveals the window. A second camera
// command would cancel that animation. Use coordinates only on pre-ID builds.
fn pick_args(window: &MapWindow) -> Vec<String> {
    if let Some(id) = window.id {
        vec!["msg".into(), "focus".into(), "--id".into(), id.to_string()]
    } else {
        let [x, y] = window.position;
        vec!["msg".into(), "camera".into(), x.to_string(), y.to_string()]
    }
}

fn run_driftwm(args: &[impl AsRef<std::ffi::OsStr>]) -> bool {
    match std::process::Command::new("driftwm").args(args).output() {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            eprintln!("[driftwm] {}", String::from_utf8_lossy(&out.stderr).trim());
            false
        }
        Err(err) => {
            eprintln!("[driftwm] {err}");
            false
        }
    }
}

fn pick(window: &MapWindow, from_overview: bool) {
    let args = pick_args(window);
    let target = window.id;
    std::thread::spawn(move || {
        // Keep the selection and confirmation on one connection. A failed
        // focus (a closed window) must never zoom the previous selection.
        if let Some(id) = target
            && let Ok(mut client) = stream::Client::connect()
        {
            if let Err(error) = client.select(id, from_overview) {
                eprintln!("[driftwm] Could not select window {id}: {error}");
            }
        } else if run_driftwm(&args) && from_overview && target.is_some() {
            run_driftwm(&["msg", "action", "center-window"]);
        }
    });
}

// Hysteresis keeps both layer surfaces stable during small touchpad corrections.
fn use_large_map(zoom: f64, was_large: bool) -> bool {
    zoom < if was_large { 0.55 } else { PICK_LIMIT }
}

fn layout_text(code: &str) -> String {
    match code {
        "us" | "gb" => "EN".into(),
        _ => code.chars().take(3).collect::<String>().to_uppercase(),
    }
}

fn layout_switch() -> Button {
    let button = Button::new();
    button.add_css_class("layout-switch");
    button.set_visible(false);
    button.connect_clicked(|_| {
        gtk::glib::spawn_future_local(async {
            let _ = gtk::gio::spawn_blocking(|| {
                stream::Client::connect()?.action("switch-layout next")
            })
            .await;
        });
    });
    button
}

fn bind_overview(button: &Button, hints: bool) {
    let target = button.downgrade();
    crate::config::listen(move |cfg| {
        if let Some(b) = target.upgrade() {
            b.set_visible(
                cfg.overview.enabled
                    && (!hints || cfg.overview.letters)
                    && crate::cli::helper(false).is_some(),
            );
        }
    });
    button.connect_clicked(move |btn| {
        let Some(path) = crate::cli::helper(false) else {
            return;
        };
        let btn = btn.clone();
        btn.set_sensitive(false);
        gtk::glib::spawn_future_local(async move {
            if let Some(script) = path.to_str() {
                let side = crate::cli::rail_argument(&crate::config::current().bar);
                let mut args = vec!["python3", script, side.as_str()];
                if hints {
                    args.push("--hints");
                }
                if crate::monitor::command(&args).await.is_none() {
                    eprintln!("[driftwm] Could not toggle window overview");
                }
            }
            btn.set_sensitive(true);
        });
    });
}

// A homogeneous stack reserves the map's footprint. Entering overview must
// leave the zoom toggle and layout key exactly under the user's pointer.
fn map_slot(small: &gtk::DrawingArea) -> (gtk::Stack, gtk::Label) {
    let slot = gtk::Stack::new();
    slot.add_named(small, Some("map"));
    let detail = Box::new(Orientation::Vertical, 3);
    detail.set_valign(gtk::Align::Center);
    let hints = Button::with_label("H");
    hints.add_css_class("overview-hints");
    hints.set_tooltip_text(Some("Letter hints · Super+H"));
    bind_overview(&hints, true);
    detail.append(&hints);
    let percent = gtk::Label::new(None);
    percent.add_css_class("overview-zoom");
    detail.append(&percent);
    slot.add_named(&detail, Some("zoom"));
    (slot, percent)
}

fn intersects(window: &MapWindow, camera: &Camera) -> bool {
    (0..2).all(|i| {
        (window.position[i] as f64 - camera.center[i]).abs() * 2.
            <= f64::from(window.size[i]) + camera.viewport[i]
    })
}

fn center_outside(state: &Snapshot, display: &gtk::gdk::Display) -> bool {
    let Some(window) = state
        .windows
        .iter()
        .find(|w| w.app_id == "org.menyazaebalibari.Bar" && w.pid == Some(std::process::id()))
    else {
        return false;
    };
    // Pinned windows are in screen space. Missing or partial inventory on a
    // reconnect should never leave the center frozen.
    let monitors = display.monitors();
    if monitors.n_items() == 0 {
        return false;
    }
    for i in 0..monitors.n_items() {
        let Some(m) = monitors
            .item(i)
            .and_then(|m| m.downcast::<gtk::gdk::Monitor>().ok())
        else {
            return false;
        };
        let output = m.connector().unwrap_or_default();
        if monitors.n_items() > 1 && !state.views.contains_key(output.as_str()) {
            return false;
        }
        if let Some(fullscreen) = state.fullscreen.get(output.as_str()) {
            if *fullscreen == window.id {
                return false;
            }
            continue;
        }
        let area = m.geometry();
        let size = [f64::from(area.width()), f64::from(area.height())];
        if viewport(state, &output, size).is_none_or(|view| intersects(window, &view)) {
            return false;
        }
    }
    true
}

fn place_minimap(window: &gtk::ApplicationWindow, cfg: &crate::config::Config) {
    let m = &cfg.minimap;
    let (x, y) = (m.position.left(), m.position.top());
    let same_edge = x == (cfg.bar.position == crate::config::Side::Left);
    let dx = if same_edge && cfg.bar.enabled && !cfg.bar.autohide {
        cfg.bar.width
    } else {
        0
    };
    for (edge, anchor, margin) in [
        (Edge::Left, x, m.margin + dx),
        (Edge::Right, !x, m.margin + dx),
        (Edge::Top, y, m.margin),
        (Edge::Bottom, !y, m.margin),
    ] {
        window.set_anchor(edge, anchor);
        window.set_margin(edge, if anchor { margin } else { 0 });
    }
    window.set_default_size(m.width, m.height);
    window.set_size_request(m.width, m.height);
}

pub fn drift_maps(
    app: &gtk::Application,
    rail: &gtk::ApplicationWindow,
    center: crate::monitor::Activity,
) -> Box {
    let icons = map::Icons::new(&WidgetExt::display(rail));
    let bar = Box::new(Orientation::Vertical, 0);
    let (small, rail_map) = map::compact(icons.clone(), true, |w| pick(w, false));
    let (slot, percent) = map_slot(&small);
    bar.append(&slot);
    let overview = Button::from_icon_name("view-grid-symbolic");
    overview.add_css_class("overview-button");
    overview.set_tooltip_text(Some("Window overview · Super+S"));
    bind_overview(&overview, false);
    let layout = layout_switch();
    bar.append(&overview);
    bar.append(&layout);
    let desktop = gtk::ApplicationWindow::new(app);
    desktop.add_css_class("desktop-minimap");
    desktop.init_layer_shell();
    desktop.set_namespace(Some("menyazaebalibari-desktop-minimap"));
    desktop.set_layer(Layer::Bottom);
    desktop.set_keyboard_mode(KeyboardMode::None);
    desktop.set_exclusive_zone(-1);
    let settings_window = desktop.clone();
    let application = app.downgrade();
    let (large, desktop_map) = map::compact(icons.clone(), false, move |w| {
        // A minimap click bypasses the compositor's normal pick path. Give
        // the keyboard back before requesting focus on the canvas.
        if let Some(app) = application.upgrade() {
            app.activate_action("picker-command", Some(&"Close".to_variant()));
        }
        pick(w, true);
    });
    desktop.set_child(Some(&large));

    let overviews = map::Overviews::install(app, icons.clone(), desktop_map.clone());
    let mut projects = projects::Projects::default();
    let mut previous: Option<Snapshot> = None;
    let mut large_active = false;
    let rail = rail.downgrade();
    let slot = slot.downgrade();
    // A configuration preview must repaint even when the compositor is idle.
    let update = std::rc::Rc::new(std::cell::RefCell::new(
        move |incoming: Option<Snapshot>| {
            let force = incoming.is_none();
            let Some(mut state) = incoming.or_else(|| previous.take()) else {
                return;
            };
            let cfg = crate::config::current();
            let (Some(rail), Some(slot)) = (rail.upgrade(), slot.upgrade()) else {
                return;
            };
            let display = WidgetExt::display(&rail);
            let Some(monitor) = rail
                .surface()
                .and_then(|s| display.monitor_at_surface(&s))
                .or_else(|| display.monitors().item(0)?.downcast().ok())
            else {
                return;
            };
            let output = monitor.connector().unwrap_or_default();
            let g = monitor.geometry();
            let size = [g.width() as f64, g.height() as f64];
            let camera = viewport(&state, &output, size);
            let zoom = camera
                .as_ref()
                .map(|c| size[0] / c.viewport[0])
                .unwrap_or(1.);
            let hidden = state.fullscreen.contains_key(output.as_str());
            let show_large = !hidden && use_large_map(zoom, large_active);
            projects.annotate(&mut state.windows);
            if previous.as_ref() == Some(&state) && large_active == show_large {
                return;
            }
            center.set_outside(center_outside(&state, &display));
            let code = layout_text(&state.layout_short);
            if layout.label().as_deref() != Some(code.as_str()) {
                layout.set_label(&code);
                layout.set_visible(!code.is_empty());
                layout
                    .set_tooltip_text(Some(&format!("Keyboard layout · {code} · Click to switch")));
                crate::util::class(&layout, "alternate", !code.is_empty() && code != "EN");
            }
            icons.refresh(&display, &state.windows);
            let occupied = if !cfg.bar.enabled || cfg.bar.autohide {
                0
            } else {
                cfg.bar.width
            };
            overviews
                .borrow_mut()
                .update(&display, &state, &monitor, occupied);
            if force {
                slot.queue_draw();
                large.queue_draw();
            }
            let floating = show_large && cfg.minimap.enabled && cfg.minimap.floating;
            slot.set_visible(
                (cfg.minimap.enabled && cfg.minimap.compact)
                    || (show_large && cfg.overview.enabled),
            );
            if show_large {
                let value = format!("{:.0}%", zoom * 100.);
                if percent.text() != value {
                    percent.set_text(&value);
                }
                if desktop.monitor().as_ref() != Some(&monitor) {
                    desktop.set_monitor(Some(&monitor));
                }
                desktop_map.update(state.windows.clone(), camera);
            } else {
                rail_map.update(state.windows.clone(), camera);
            }
            if show_large != large_active {
                slot.set_visible_child_name(if show_large { "zoom" } else { "map" });
                crate::util::class(&overview, "active", show_large);
                overview.set_icon_name(if show_large {
                    "view-restore-symbolic"
                } else {
                    "view-grid-symbolic"
                });
                overview.set_tooltip_text(Some(if show_large {
                    "Zoom in on window · Super+S"
                } else {
                    "Window overview · Super+S"
                }));
                large_active = show_large;
            }
            if desktop.is_visible() != floating {
                // Reusing a frame clock with a pending hover frame trips a GDK
                // assertion. Wait until the next show so pointer leave has run.
                if floating && desktop.is_realized() {
                    WidgetExt::unrealize(&desktop);
                }
                desktop.set_visible(floating);
            }
            previous = Some(state);
        },
    ));
    let snapshots = update.clone();
    stream::subscribe(move |state| snapshots.borrow_mut()(Some(state)));
    crate::config::listen(move |cfg| {
        place_minimap(&settings_window, cfg);
        update.borrow_mut()(None);
    });
    bar
}

// Hyprland's event socket avoids starting three hyprctl processes every
// 100 ms on an idle desktop. The periodic refresh covers reconnects.
fn watch_hyprland(data: &Monitor<Option<WsData>>) {
    use gtk::{gio, glib};
    let Some(id) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|s| !s.is_empty()) else {
        return;
    };
    let path = glib::user_runtime_dir()
        .join("hypr")
        .join(id)
        .join(".socket2.sock");
    let weak = data.weak();
    glib::spawn_future_local(async move {
        let client = gio::SocketClient::new();
        client.set_enable_proxy(false);
        let address = gio::UnixSocketAddress::new(&path);
        while weak().is_some() {
            if let Ok(connection) = client.connect_future(&address).await {
                let reader = gio::DataInputStream::new(&connection.input_stream());
                while let Ok(Some(line)) = reader.read_line_future(glib::Priority::DEFAULT).await {
                    let Some(data) = weak() else { return };
                    let event = line.split(|&c| c == b'>').next().unwrap_or_default();
                    if matches!(
                        event,
                        b"workspace"
                            | b"workspacev2"
                            | b"createworkspace"
                            | b"destroyworkspace"
                            | b"focusedmon"
                            | b"activewindowv2"
                            | b"activespecial"
                            | b"movewindow"
                            | b"openwindow"
                            | b"closewindow"
                            | b"renameworkspace"
                    ) {
                        data.soon();
                    }
                }
            }
            glib::timeout_future(std::time::Duration::from_secs(2)).await;
        }
    });
}

pub fn create() -> Box {
    let container = Box::new(Orientation::Vertical, 4);
    container.add_css_class("workspaces");

    let list = Box::new(Orientation::Vertical, 4);
    container.append(&list);
    let footer = Box::new(Orientation::Vertical, 4);
    container.append(&footer);
    let state = Monitor::new(fetch_hyprland_workspaces);
    state.while_mapped(&container, 4);
    watch_hyprland(&state);
    state.listen(move |data| {
        let Some(data) = data else { return };
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        while let Some(child) = footer.first_child() {
            footer.remove(&child);
        }
        for item in &data.regular {
            list.append(&make_item_button(item, false));
        }
        if let Some(sp) = &data.special {
            if !data.regular.is_empty() {
                let sep = Box::new(Orientation::Vertical, 0);
                sep.add_css_class("ws-sep");
                footer.append(&sep);
            }
            footer.append(&make_item_button(sp, true));
        }
    });

    container
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_keeps_refreshing_when_partly_visible_or_zoomed_out() {
        let mut state = parse_driftwm_state(
            r#"windows=[{"id":2,"app_id":"org.menyazaebalibari.Bar","position":[0,0],"size":[776,544]}]"#,
        );
        let window = state.windows.pop().unwrap();
        let mut camera = Camera {
            center: [1347., 0.],
            viewport: [1920., 1080.],
        };
        assert!(intersects(&window, &camera));
        camera.center[0] = -1349.;
        assert!(!intersects(&window, &camera));
        camera.viewport = [4800., 2700.];
        assert!(intersects(&window, &camera));
        camera.center[1] = -1700.;
        assert!(!intersects(&window, &camera));
    }

    #[test]
    fn special_workspace_is_a_single_quoted_lua_value() {
        assert_eq!(
            special_dispatch(r#"mail "2" \ $HOME"#),
            r#"hl.dsp.workspace.toggle_special("mail \"2\" \\ $HOME")"#
        );
        assert!(!special_dispatch("line\nend").contains('\n'));
    }

    #[test]
    fn layout_uses_driftwm_codes_and_is_bounded() {
        assert_eq!(layout_text("us"), "EN");
        assert_eq!(layout_text("de"), "DE");
        assert_eq!(layout_text(""), "");
        assert_eq!(layout_text("latam"), "LAT");
        assert_eq!(parse_driftwm_state("layout_short=de").layout_short, "de");
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn map_is_visible_without_opening_a_popover() {
        gtk::init().unwrap();
        crate::theme::install(&gtk::Application::default());
        let win = gtk::Window::new();
        win.add_css_class("Bar");
        let bar = Box::new(Orientation::Vertical, 0);
        let (area, _update) = map::compact(map::Icons::new(&WidgetExt::display(&win)), true, |w| {
            pick(w, false)
        });
        let (slot, percent) = map_slot(&area);
        bar.append(&slot);
        win.set_child(Some(&bar));
        win.present();
        assert!(area.is_mapped());
        let width = slot.measure(Orientation::Horizontal, -1).0;
        let size = slot.measure(Orientation::Vertical, width);
        percent.set_text("40%");
        slot.set_visible_child_name("zoom");
        assert!(!area.is_mapped());
        assert!(percent.is_mapped());
        assert_eq!(slot.measure(Orientation::Vertical, width), size);
        assert_eq!(slot.measure(Orientation::Horizontal, -1).0, width);
        slot.set_visible_child_name("map");
        assert!(area.is_mapped());
        win.close();
    }

    #[test]
    fn test_parse_driftwm_state_empty() {
        let data = parse_driftwm_state("x=0\ny=0\nzoom=1.000\n");
        assert!(data.windows.is_empty());
        assert!(data.fullscreen.is_empty());
        assert_eq!(
            viewport(&data, "Virtual-1", [1920., 1080.]).unwrap().center,
            [0., 0.]
        );
    }

    #[test]
    fn test_parse_driftwm_state_windows_and_widgets() {
        let state = concat!(
            "x=0\ny=0\nzoom=1.000\n",
            "windows=[",
            "{\"app_id\":\"zen\",\"title\":\"Zen\",\"position\":[500,0],\"size\":[1200,800],\"is_focused\":true,\"is_widget\":false},",
            "{\"app_id\":\"kitty\",\"title\":\"~\",\"position\":[-200,100],\"size\":[800,500],\"is_focused\":false,\"is_widget\":false},",
            "{\"app_id\":\"drift-clock\",\"title\":\"clock\",\"position\":[0,0],\"size\":[200,100],\"is_focused\":false,\"is_widget\":true}",
            "]\n",
            "outputs.Virtual-1.fullscreen={\"app_id\":\"mpv\",\"title\":\"video\"}\n"
        );
        let data = parse_driftwm_state(state);
        assert_eq!(data.windows.len(), 2);
        assert_eq!(data.windows[0].size, [1200, 800]);
        assert!(data.windows[0].focused);
        assert_eq!(data.fullscreen["Virtual-1"], None);
    }

    #[test]
    fn pick_uses_exact_window_id_for_duplicate_apps() {
        let state = parse_driftwm_state(
            r#"windows=[{"id":1,"app_id":"kitty"},{"id":83,"app_id":"kitty"},{"app_id":"legacy","position":[40,-25]}]"#,
        );
        assert_eq!(pick_args(&state.windows[1]), ["msg", "focus", "--id", "83"]);
        assert_eq!(pick_args(&state.windows[2]), ["msg", "camera", "40", "-25"]);
    }

    #[test]
    fn missing_app_identity_does_not_make_a_window_unreachable() {
        let state = parse_driftwm_state(
            r#"windows=[{"id":0,"position":[200,0],"size":[200,100]},{"id":2,"is_widget":true}]"#,
        );
        assert_eq!(state.windows.len(), 1);
        assert_eq!(state.windows[0].title, "Window 0");
        assert_eq!(state.windows[0].id, Some(0));
    }

    #[test]
    fn switch_maps_without_flapping() {
        assert!(use_large_map(0.10, false));
        assert!(!use_large_map(1., true));
        assert!(use_large_map(0.5, true));
        assert!(use_large_map(0.5, false));
        assert!(use_large_map(0.52, true));
        assert!(!use_large_map(0.52, false));
    }

    #[test]
    fn uses_output_camera_as_canvas_center_at_any_zoom() {
        let s = parse_driftwm_state(
            "x=10\ny=20\nzoom=1\noutputs.DP-1.camera_x=-1727\noutputs.DP-1.camera_y=1432\noutputs.DP-1.zoom=2",
        );
        let c = viewport(&s, "DP-1", [1920., 1080.]).unwrap();
        assert_eq!(c.viewport, [960., 540.]);
        assert_eq!(c.center, [-1727., 1432.]);
    }
}
