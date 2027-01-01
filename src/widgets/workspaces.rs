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

mod floating;
mod map;
mod presentation;
mod projects;
mod stream;
use map::{Camera, MapWindow};
use presentation::{Presentation, Slot};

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
struct Layers {
    rail: bool,
    minimap: bool,
    overview: bool,
    picker: bool,
    search: bool,
    controls: bool,
}

impl<'a> FromIterator<&'a str> for Layers {
    fn from_iter<T: IntoIterator<Item = &'a str>>(names: T) -> Self {
        let mut layers = Self::default();
        for name in names {
            match name {
                "menyazaebalibari-bar" => layers.rail = true,
                "menyazaebalibari-desktop-minimap" => layers.minimap = true,
                "menyazaebalibari-overview" => layers.overview = true,
                "menyazaebalibari-window-picker" => layers.picker = true,
                "menyazaebalibari-window-search" => layers.search = true,
                "menyazaebalibari-bar-settings" | "menyazaebalibari-control-popup" => {
                    layers.controls = true
                }
                _ => {}
            }
        }
        layers
    }
}

#[derive(Default, PartialEq)]
struct Snapshot {
    layout_short: String,
    windows: Vec<MapWindow>,
    active_output: Option<String>,
    layers: Layers,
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
        .map(|s| {
            s.split(':')
                .any(|name| name.eq_ignore_ascii_case("driftwm"))
        })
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
    // A standalone install need not have our example's [env] section.
    // The IPC socket can appear before DriftWM writes its first state file.
    stream::socket_path().is_some_and(|p| p.exists())
        || driftwm_state_path().is_some_and(|p| p.exists())
}

fn parse_driftwm_state(content: &str) -> Option<Snapshot> {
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
            "layers" => state.layers = value.split(',').map(str::trim).collect(),
            "windows" => {
                let wins: Vec<DriftWindow> = serde_json::from_str(value).ok()?;
                state.windows = wins.into_iter().filter_map(DriftWindow::into_map).collect();
            }
            "fullscreen" if value.starts_with('{') => {
                let id = serde_json::from_str::<serde_json::Value>(value).ok()?["id"].as_u64();
                state.fullscreen.insert(output.to_owned(), id);
            }
            "pinned" => {
                let items: Vec<Pinned> = serde_json::from_str(value).ok()?;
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
    Some(state)
}

fn fetch_driftwm_workspaces() -> Option<Snapshot> {
    let content = fs::read_to_string(driftwm_state_path()?).ok()?;
    let state = parse_driftwm_state(&content)?;
    // A failed or partial read during IPC recovery must not clear the live map.
    state
        .views
        .values()
        .any(|v| matches!(v, [Some(_), Some(_), Some(z)] if *z > 0.))
        .then_some(state)
}

/// Keep support reports free of window titles, project names and app IDs.
pub fn diagnose() -> Result<String, String> {
    let (source, state) = match stream::current() {
        Ok(state) => ("IPC", state),
        Err(_) => (
            "state file (IPC unavailable)",
            fetch_driftwm_workspaces()
                .ok_or("No DriftWM IPC or readable state file. The minimap requires DriftWM.")?,
        ),
    };
    Ok(state.summary(source))
}

impl Snapshot {
    fn summary(&self, source: &str) -> String {
        let zoom = self
            .views
            .get("")
            .and_then(|v| v[2])
            .map_or_else(|| "unknown".to_string(), |z| format!("{:.1}%", 100. * z));
        format!(
            "DriftWM via {source} · zoom {zoom} · canvas windows={} fullscreen={}\n\
             Reported layers · panel={} floating={} overview={} picker={} controls={}",
            self.windows.len(),
            self.fullscreen.len(),
            self.layers.rail,
            self.layers.minimap,
            self.layers.overview,
            self.layers.picker,
            self.layers.controls,
        )
    }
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

fn pick(window: &MapWindow, confirm: bool) {
    let args = pick_args(window);
    let target = window.id;
    std::thread::spawn(move || {
        // Keep the selection and confirmation on one connection. A failed
        // focus (a closed window) must never zoom the previous selection.
        if let Some(id) = target
            && let Ok(mut client) = stream::Client::connect()
        {
            if let Err(error) = client.select(id, confirm) {
                eprintln!("[driftwm] Could not select window {id}: {error}");
            }
        } else if run_driftwm(&args) && confirm && target.is_some() {
            run_driftwm(&["msg", "action", "center-window"]);
        }
    });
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
                    && cfg.bar.show_overview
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

enum MapEvent {
    Snapshot(Snapshot),
    Refresh,
    Toggle,
}

// An output can change size or scale in place without any new windows,
// layout changes or monitor hotplug. Re-project after GDK updates its geometry.
fn watch_outputs(display: &gtk::gdk::Display, changed: impl Fn() + Clone + 'static) {
    let monitors = display.monitors();
    let hotplug = changed.clone();
    let observe = move |list: &gtk::gio::ListModel, start: u32, count: u32| {
        for i in start..start + count {
            if let Some(m) = list.item(i).and_downcast::<gtk::gdk::Monitor>() {
                let refresh = changed.clone();
                m.connect_geometry_notify(move |_| refresh());
            }
        }
    };
    observe(&monitors, 0, monitors.n_items());
    monitors.connect_items_changed(move |list, start, _, count| {
        observe(list, start, count);
        hotplug();
    });
}

pub fn drift_maps(
    app: &gtk::Application,
    rail: &gtk::ApplicationWindow,
    center: crate::monitor::Activity,
) -> Box {
    let icons = map::Icons::new(&WidgetExt::display(rail));
    let bar = Box::new(Orientation::Vertical, 0);
    let confirm_pick = std::rc::Rc::new(std::cell::Cell::new(false));
    let confirm = confirm_pick.clone();
    let application = app.downgrade();
    let select = move |w: &MapWindow| {
        // Release the picker's keyboard before requesting canvas focus.
        if let Some(app) = application.upgrade() {
            app.activate_action("picker-command", Some(&"Close".to_variant()));
        }
        pick(w, confirm.get());
    };
    let (small, rail_map) = map::compact(icons.clone(), true, select.clone());
    let (slot, percent) = map_slot(&small);
    bar.append(&slot);
    let overview = Button::from_icon_name("view-grid-symbolic");
    overview.add_css_class("overview-button");
    overview.set_tooltip_text(Some("Window overview · Super+S"));
    bind_overview(&overview, false);
    let layout = layout_switch();
    bar.append(&overview);
    bar.append(&layout);
    let (large, desktop_map) = map::compact(icons.clone(), false, select);
    let desktop = std::rc::Rc::new(floating::Floating::new(app, &large));
    let settings_window = desktop.clone();
    let overviews =
        map::Overviews::install(app, icons.clone(), [rail_map.clone(), desktop_map.clone()]);
    let mut projects = projects::Projects::default();
    let mut previous: Option<Snapshot> = None;
    let mut fullscreen_frames = map::FullscreenFrames::default();
    let mut presentation = Presentation::default();
    let mut in_overview = false;
    let parent = rail.downgrade();
    let workspace = bar.downgrade();
    let slot = slot.downgrade();
    // Previews and shortcuts must also work when an idle compositor sends no frames.
    let update = std::rc::Rc::new(std::cell::RefCell::new(move |event: MapEvent| {
        match event {
            MapEvent::Snapshot(mut state) => {
                projects.annotate(&mut state.windows);
                if let Some(old) = &previous {
                    if old == &state {
                        return;
                    }
                    fullscreen_frames.track(old, &state);
                }
                previous = Some(state);
            }
            MapEvent::Toggle => presentation.toggle(),
            MapEvent::Refresh => {}
        }
        let (Some(state), Some(rail), Some(slot)) =
            (previous.as_ref(), parent.upgrade(), slot.upgrade())
        else {
            return;
        };
        let cfg = crate::config::current();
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
        let camera = viewport(state, &output, size);
        let zoom = camera
            .as_ref()
            .map(|c| size[0] / c.viewport[0])
            .unwrap_or(1.);
        let fullscreen = state.fullscreen.contains_key(output.as_str());
        let view = presentation.update(
            &cfg,
            zoom,
            fullscreen,
            state.windows.is_empty() && !fullscreen,
        );

        center.set_outside(center_outside(state, &display));
        let code = layout_text(&state.layout_short);
        layout.set_visible(cfg.bar.show_layout && !code.is_empty());
        if layout.label().as_deref() != Some(code.as_str()) {
            layout.set_label(&code);
            layout.set_tooltip_text(Some(&format!("Keyboard layout · {code} · Click to switch")));
            crate::util::class(&layout, "alternate", !code.is_empty() && code != "EN");
        }
        let floating_windows = view.floating.map(|_| {
            fullscreen_frames.project(
                state.windows.clone(),
                state.fullscreen.get(output.as_str()).copied().flatten(),
            )
        });
        if cfg.overview.enabled || (floating_windows.is_some() && cfg.minimap.show_icons) {
            icons.refresh(
                &display,
                floating_windows.as_deref().unwrap_or(&state.windows),
            );
        }
        overviews
            .borrow_mut()
            .update(&display, state, &monitor, view.floating.is_some());
        slot.set_visible(view.slot != Slot::Hidden);
        if let Some(workspace) = workspace.upgrade() {
            workspace
                .set_visible(slot.get_visible() || overview.get_visible() || layout.get_visible());
        }
        match view.slot {
            Slot::Compact => {
                slot.set_visible_child_name("map");
                rail_map.update(state.windows.clone(), camera.clone());
            }
            Slot::Zoom => {
                let value = format!("{:.0}%", zoom * 100.);
                if percent.text() != value {
                    percent.set_text(&value);
                }
                slot.set_visible_child_name("zoom");
            }
            Slot::Hidden => {}
        }
        if let Some(windows) = floating_windows {
            desktop_map.update(windows, camera);
        }
        // Focusing a canvas window alone leaves a fullscreen client covering it.
        // At normal zoom, respect DriftWM's reset_on_activation setting.
        confirm_pick.set(view.overview || fullscreen);
        if in_overview != view.overview {
            in_overview = view.overview;
            crate::util::class(&overview, "active", view.overview);
            overview.set_icon_name(if view.overview {
                "view-restore-symbolic"
            } else {
                "view-grid-symbolic"
            });
            overview.set_tooltip_text(Some(if view.overview {
                "Zoom in on window · Super+S"
            } else {
                "Window overview · Super+S"
            }));
        }
        desktop.update(&monitor, view.floating, state.layers.controls);
    }));
    let snapshots = update.clone();
    let request_snapshot =
        stream::subscribe(move |state| snapshots.borrow_mut()(MapEvent::Snapshot(state)));
    let toggle = gtk::gio::SimpleAction::new("toggle-minimap", None);
    let shortcut = update.clone();
    toggle.connect_activate(move |_, _| shortcut.borrow_mut()(MapEvent::Toggle));
    app.add_action(&toggle);
    let monitors = update.clone();
    let panel = rail.downgrade();
    watch_outputs(&WidgetExt::display(rail), move || {
        request_snapshot();
        let refresh = monitors.clone();
        let panel = panel.clone();
        gtk::glib::idle_add_local_once(move || {
            if let Some(rail) = panel.upgrade() {
                rail.queue_draw();
            }
            refresh.borrow_mut()(MapEvent::Refresh);
        });
    });
    crate::config::listen(move |cfg| {
        settings_window.configure(cfg);
        update.borrow_mut()(MapEvent::Refresh);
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
    fn state_file_fallback_knows_about_modal_layers_and_omits_personal_data() {
        let snapshot = parse_driftwm_state(concat!(
            "x=0\ny=0\nzoom=0.4\n",
            "layers=menyazaebalibari-bar-settings,menyazaebalibari-desktop-minimap,private-service\n",
            r#"windows=[{"id":20,"title":"private-title","app_id":"private-app"}]"#
        )).unwrap();
        assert!(snapshot.layers.controls && snapshot.layers.minimap);
        assert!(!snapshot.layers.rail);
        let output = snapshot.summary("test");
        assert!(output.contains("zoom 40.0%") && output.contains("floating=true"));
        assert!(!output.contains("private"));
        assert!(parse_driftwm_state("x=0\ny=0\nzoom=1\nwindows=[{").is_none());
    }

    #[test]
    fn center_keeps_refreshing_when_partly_visible_or_zoomed_out() {
        let mut state = parse_driftwm_state(
            r#"windows=[{"id":2,"app_id":"org.menyazaebalibari.Bar","position":[0,0],"size":[776,544]}]"#,
        ).unwrap();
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
        assert_eq!(
            parse_driftwm_state("layout_short=de").unwrap().layout_short,
            "de"
        );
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
        let data = parse_driftwm_state("x=0\ny=0\nzoom=1.000\n").unwrap();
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
        let data = parse_driftwm_state(state).unwrap();
        assert_eq!(data.windows.len(), 2);
        assert_eq!(data.windows[0].size, [1200, 800]);
        assert!(data.windows[0].focused);
        assert_eq!(data.fullscreen["Virtual-1"], None);
    }

    #[test]
    fn pick_uses_exact_window_id_for_duplicate_apps() {
        let state = parse_driftwm_state(
            r#"windows=[{"id":1,"app_id":"kitty"},{"id":83,"app_id":"kitty"},{"app_id":"legacy","position":[40,-25]}]"#,
        ).unwrap();
        assert_eq!(pick_args(&state.windows[1]), ["msg", "focus", "--id", "83"]);
        assert_eq!(pick_args(&state.windows[2]), ["msg", "camera", "40", "-25"]);
    }

    #[test]
    fn missing_app_identity_does_not_make_a_window_unreachable() {
        let state = parse_driftwm_state(
            r#"windows=[{"id":0,"position":[200,0],"size":[200,100]},{"id":2,"is_widget":true}]"#,
        )
        .unwrap();
        assert_eq!(state.windows.len(), 1);
        assert_eq!(state.windows[0].title, "Window 0");
        assert_eq!(state.windows[0].id, Some(0));
    }

    #[test]
    fn uses_output_camera_as_canvas_center_at_any_zoom() {
        let s = parse_driftwm_state(
            "x=10\ny=20\nzoom=1\noutputs.DP-1.camera_x=-1727\noutputs.DP-1.camera_y=1432\noutputs.DP-1.zoom=2",
        ).unwrap();
        let c = viewport(&s, "DP-1", [1920., 1080.]).unwrap();
        assert_eq!(c.viewport, [960., 540.]);
        assert_eq!(c.center, [-1727., 1432.]);
    }
}
