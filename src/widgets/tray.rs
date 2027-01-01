//! SNI lives on Tokio. GTK receives only changed icon snapshots, and requests
//! the current menu on demand instead of cloning every menu for every event.
use gtk4::{
    self as gtk, Align, Box as GtkBox, Button, CheckButton, GestureClick, Image, Label, MenuButton,
    Orientation, Popover, PositionType, Separator, gdk, glib, prelude::*,
};
use std::{collections::HashMap, time::Duration};
use system_tray::{
    client::{ActivateRequest, Client, Event, UpdateEvent},
    item::{IconPixmap, Status},
    menu::{MenuItem, MenuType, ToggleState, ToggleType, TrayMenu},
};
use tokio::sync::{
    broadcast::error::RecvError,
    mpsc::{self, UnboundedSender},
    oneshot, watch,
};

use super::wifi::WifiSlot;

#[derive(Clone, PartialEq)]
enum TrayIcon {
    Named(String, Option<String>),
    Pixmap { w: i32, h: i32, argb: Vec<u8> },
}

#[derive(Clone, PartialEq)]
struct TrayItem {
    address: String,
    icon: TrayIcon,
    wifi_signal: bool,
    attention: bool,
    tooltip: String,
    menu_path: Option<String>,
    menu_only: bool,
}

enum Cmd {
    Activate(ActivateRequest),
    MenuClick {
        address: String,
        menu_path: String,
        submenu_id: i32,
    },
    Open {
        address: String,
        menu_path: String,
        reply: oneshot::Sender<Option<TrayMenu>>,
    },
}

fn spawn_backend(updates: watch::Sender<Vec<TrayItem>>) -> UnboundedSender<Cmd> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("[tray] Tokio: {e}");
                return;
            }
        };
        rt.block_on(async move {
            let client = match Client::new().await {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[tray] SNI: {e}");
                    return;
                }
            };
            let mut events = client.subscribe();
            let publish = || {
                let items = snapshot(&client);
                updates.send_if_modified(|current| {
                    if *current == items {
                        return false;
                    }
                    *current = items;
                    true
                });
            };
            publish();
            loop {
                tokio::select! {
                    _ = updates.closed() => break,
                    ev = events.recv() => match ev {
                        Ok(Event::Update(_, UpdateEvent::Menu(_) | UpdateEvent::MenuDiff(_))) => {},
                        Ok(_) | Err(RecvError::Lagged(_)) => publish(),
                        Err(RecvError::Closed) => break,
                    },
                    cmd = rx.recv() => match cmd {
                        Some(cmd) => handle_cmd(&client, cmd).await,
                        None => break,
                    },
                }
            }
        });
    });
    tx
}

async fn handle_cmd(client: &Client, cmd: Cmd) {
    let request = match cmd {
        Cmd::Activate(request) => request,
        Cmd::MenuClick {
            address,
            menu_path,
            submenu_id,
        } => ActivateRequest::MenuItem {
            address,
            menu_path,
            submenu_id,
        },
        Cmd::Open {
            address,
            menu_path,
            reply,
        } => {
            let notify = client.about_to_show_menuitem(address.clone(), menu_path, 0);
            // Some applications do not implement AboutToShow. Their cached
            // DBusMenu is still usable if the request fails or times out.
            let _ = tokio::time::timeout(Duration::from_millis(220), notify).await;
            let map = client.items();
            let menu = map
                .lock()
                .ok()
                .and_then(|items| items.get(&address)?.1.clone());
            let _ = reply.send(menu);
            return;
        }
    };
    if let Err(e) = client.activate(request).await {
        eprintln!("[tray] {e}");
    }
}
// nm-applet reuses one tray entry. Only Wi-Fi moves into the dedicated
// indicator, so VPN and Ethernet icons remain visible in the tray.
fn is_wifi_signal(id: &str, icon: Option<&str>) -> bool {
    if !matches!(id, "nm-applet" | "nm_applet" | "org.freedesktop.nm-applet") {
        return false;
    }
    let Some(name) = icon else { return false };
    let name = name.strip_suffix("-symbolic").unwrap_or(name);
    matches!(
        name.strip_suffix("-secure").unwrap_or(name),
        "nm-signal-00"
            | "nm-signal-0"
            | "nm-signal-25"
            | "nm-signal-50"
            | "nm-signal-75"
            | "nm-signal-100"
            | "nm-device-wireless"
            | "network-wireless-signal-none"
            | "network-wireless-signal-weak"
            | "network-wireless-signal-ok"
            | "network-wireless-signal-good"
            | "network-wireless-signal-excellent"
    )
}

fn valid_pixels(icon: &IconPixmap) -> bool {
    (1..=1024).contains(&icon.width)
        && (1..=1024).contains(&icon.height)
        && icon.pixels.len() == icon.width as usize * icon.height as usize * 4
}

fn snapshot(client: &Client) -> Vec<TrayItem> {
    let map = client.items();
    let Ok(guard) = map.lock() else {
        return Vec::new();
    };
    let mut out: Vec<_> = guard
        .iter()
        .map(|(address, (sni, _))| {
            let attention = sni.status == Status::NeedsAttention;
            let name = sni
                .attention_icon_name
                .as_deref()
                .filter(|s| attention && !s.is_empty())
                .or_else(|| sni.icon_name.as_deref().filter(|s| !s.is_empty()));
            let icon = if let Some(name) = name {
                TrayIcon::Named(name.to_owned(), sni.icon_theme_path.clone())
            } else if let Some(px) = sni
                .icon_pixmap
                .iter()
                .flatten()
                .filter(|p| valid_pixels(p))
                .max_by_key(|p| p.width)
            {
                TrayIcon::Pixmap {
                    w: px.width,
                    h: px.height,
                    argb: px.pixels.clone(),
                }
            } else {
                TrayIcon::Named("application-x-executable".into(), None)
            };
            let tooltip = sni
                .tool_tip
                .as_ref()
                .map(|t| t.title.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| sni.title.as_deref().filter(|s| !s.is_empty()))
                .unwrap_or(&sni.id)
                .to_owned();
            TrayItem {
                address: address.clone(),
                icon,
                attention,
                tooltip,
                wifi_signal: is_wifi_signal(&sni.id, sni.icon_name.as_deref()),
                menu_path: sni
                    .menu
                    .clone()
                    .filter(|path| !path.is_empty() && path != "/NO_DBUSMENU"),
                menu_only: sni.item_is_menu,
            }
        })
        .collect();
    out.sort_by(|a, b| a.address.cmp(&b.address));
    out
}

pub fn create(wifi_slot: WifiSlot) -> gtk::ScrolledWindow {
    let container = GtkBox::new(Orientation::Vertical, 5);
    container.add_css_class("tray");
    container.set_halign(Align::Center);
    // The system controls stay reachable even with a large tray.
    let scroll = gtk::ScrolledWindow::builder()
        .child(&container)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .propagate_natural_height(true)
        .max_content_height(150)
        .visible(false)
        .build();
    scroll.add_css_class("tray-scroll");
    let window = scroll.clone();
    super::run_while(
        |cfg| {
            cfg.bar.enabled
                && (cfg.bar.contains(crate::config::Module::Tray)
                    || cfg.bar.contains(crate::config::Module::Wifi))
        },
        move || {
            Tray {
                container: container.clone(),
                scroll: window.clone(),
                wifi_slot: wifi_slot.clone(),
            }
            .listen()
        },
    );
    scroll
}

struct Tray {
    container: GtkBox,
    scroll: gtk::ScrolledWindow,
    wifi_slot: WifiSlot,
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.scroll.set_visible(false);
        self.wifi_slot.set_button(None);
        while let Some(button) = self.container.first_child() {
            self.container.remove(&button);
        }
    }
}

impl Tray {
    async fn listen(mut self) {
        let container = &self.container;
        let wifi_slot = &mut self.wifi_slot;
        let (updates, mut snapshots) = watch::channel(Vec::new());
        let tx = spawn_backend(updates);
        let mut views: HashMap<String, TrayButton> = HashMap::new();
        while snapshots.changed().await.is_ok() {
            let items = snapshots.borrow_and_update().clone();
            let wifi = items
                .iter()
                .find(|i| i.wifi_signal)
                .map(|i| i.address.as_str());
            // Reparent only if the role really changes (e.g. Wi-Fi -> VPN).
            views.retain(|key, view| {
                if items.iter().any(|i| {
                    i.address == *key
                        && i.menu_path == view.item.menu_path
                        && i.menu_only == view.item.menu_only
                        && (wifi == Some(key.as_str())) == view.in_wifi
                }) {
                    return true;
                }
                if view.in_wifi {
                    wifi_slot.set_button(None)
                } else {
                    container.remove(&view.button)
                }
                false
            });
            let mut previous: Option<Button> = None;
            for item in items {
                if let Some(view) = views.get_mut(&item.address) {
                    view.update(item);
                    if !view.in_wifi {
                        previous = Some(view.button.clone());
                    }
                    continue;
                }
                let in_wifi = item.wifi_signal && !views.values().any(|v| v.in_wifi);
                let view = TrayButton::new(item, in_wifi, &tx);
                if in_wifi {
                    wifi_slot.set_button(Some(view.button.clone()));
                } else {
                    container.insert_child_after(&view.button, previous.as_ref());
                    previous = Some(view.button.clone());
                }
                views.insert(view.item.address.clone(), view);
            }
            self.scroll.set_visible(previous.is_some());
        }
    }
}

struct TrayButton {
    button: Button,
    item: TrayItem,
    pop: Popover,
    in_wifi: bool,
}

impl Drop for TrayButton {
    fn drop(&mut self) {
        self.pop.popdown();
        self.pop.unparent();
    }
}

impl TrayButton {
    fn new(item: TrayItem, in_wifi: bool, tx: &UnboundedSender<Cmd>) -> Self {
        let button = Button::new();
        button.add_css_class("tray-item");
        let pop = Popover::new();
        pop.add_css_class("tray-menu");
        pop.set_has_arrow(false);
        pop.set_position(PositionType::Left);
        pop.set_parent(&button);
        pop.connect_closed(|p| p.set_child(None::<&gtk::Widget>));

        let tx = tx.clone();
        let address = item.address.clone();
        let menu_only = item.menu_only && item.menu_path.is_some();
        let commands = tx.clone();
        let primary = address.clone();
        let popup = pop.downgrade();
        let path = item.menu_path.clone();
        button.connect_clicked(move |_| {
            if let Some(path) = path.as_ref().filter(|_| menu_only) {
                open_menu(&popup, &commands, &primary, path);
            } else {
                let _ = commands.send(Cmd::Activate(ActivateRequest::Default {
                    address: primary.clone(),
                    x: 0,
                    y: 0,
                }));
            }
        });
        let middle = GestureClick::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        let commands = tx.clone();
        let secondary = address.clone();
        middle.connect_released(move |g, _, _, _| {
            let _ = commands.send(Cmd::Activate(ActivateRequest::Secondary {
                address: secondary.clone(),
                x: 0,
                y: 0,
            }));
            g.set_state(gtk::EventSequenceState::Claimed);
        });
        button.add_controller(middle);
        if let Some(path) = item.menu_path.clone() {
            let right = GestureClick::new();
            right.set_button(gdk::BUTTON_SECONDARY);
            let popup = pop.downgrade();
            right.connect_pressed(move |g, _, _, _| {
                open_menu(&popup, &tx, &address, &path);
                g.set_state(gtk::EventSequenceState::Claimed);
            });
            button.add_controller(right);
        }
        let mut view = Self {
            button,
            item: item.clone(),
            pop,
            in_wifi,
        };
        view.update(item);
        view
    }

    fn update(&mut self, item: TrayItem) {
        if self.button.child().is_none() || self.item.icon != item.icon {
            let image = make_image(&item.icon);
            image.set_pixel_size(18);
            self.button.set_child(Some(&image));
        }
        if self.button.tooltip_text().as_deref() != Some(item.tooltip.as_str()) {
            self.button.set_tooltip_text(Some(&item.tooltip));
        }
        crate::util::class(&self.button, "attention", item.attention);
        self.item = item;
    }
}

fn menu_side() -> PositionType {
    if crate::config::current().bar.position == crate::config::Side::Left {
        PositionType::Right
    } else {
        PositionType::Left
    }
}

fn open_menu(
    pop: &glib::WeakRef<Popover>,
    tx: &UnboundedSender<Cmd>,
    address: &str,
    menu_path: &str,
) {
    let (reply, result) = oneshot::channel();
    let _ = tx.send(Cmd::Open {
        address: address.to_owned(),
        menu_path: menu_path.to_owned(),
        reply,
    });
    let (addr, path, tx, pop) = (
        address.to_owned(),
        menu_path.to_owned(),
        tx.clone(),
        pop.clone(),
    );
    glib::spawn_future_local(async move {
        let Ok(Some(menu)) = result.await else { return };
        let Some(pop) = pop.upgrade() else { return };
        if pop.parent().is_none_or(|p| !p.is_mapped()) {
            return;
        }
        let list = build_menu_box(&menu.submenus, &addr, &path, &tx, &pop);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .max_content_height(460)
            .propagate_natural_height(true)
            .build();
        pop.set_position(menu_side());
        pop.set_child(Some(&scroll));
        pop.popup();
    });
}
fn make_image(icon: &TrayIcon) -> Image {
    match icon {
        TrayIcon::Named(name, theme_path) => {
            if let (Some(path), Some(display)) = (theme_path, gdk::Display::default()) {
                // Include icons from the application’s own theme.
                let theme = gtk::IconTheme::for_display(&display);
                let path = std::path::Path::new(path);
                if path.is_absolute() && !theme.search_path().iter().any(|p| p == path) {
                    theme.add_search_path(path);
                }
            }
            crate::util::image_for_icon(name, 18)
        }
        TrayIcon::Pixmap { w, h, argb } => {
            // SNI sends ARGB32 in network byte order, matching GDK's A8r8g8b8.
            let bytes = glib::Bytes::from(argb);
            let texture = gdk::MemoryTexture::new(
                *w,
                *h,
                gdk::MemoryFormat::A8r8g8b8,
                &bytes,
                (*w as usize) * 4,
            );
            Image::from_paintable(Some(&texture))
        }
    }
}

// Build a popover from the MenuItem tree.
fn menu_label(label: &str) -> String {
    let mut chars = label.chars().peekable();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        if c != '_' {
            text.push(c);
        } else if chars.next_if_eq(&'_').is_some() {
            text.push('_');
        }
    }
    text
}

fn build_menu_box(
    items: &[MenuItem],
    address: &str,
    menu_path: &str,
    tx: &UnboundedSender<Cmd>,
    root: &Popover,
) -> GtkBox {
    let vbox = GtkBox::new(Orientation::Vertical, 2);
    vbox.add_css_class("tray-menu-box");

    for mi in items {
        if !mi.visible {
            continue;
        }

        if matches!(mi.menu_type, MenuType::Separator) {
            vbox.append(&Separator::new(Orientation::Horizontal));
            continue;
        }

        let label = menu_label(mi.label.as_deref().unwrap_or_default());

        if !mi.submenu.is_empty() {
            let mb = MenuButton::new();
            mb.set_label(&label);
            mb.set_sensitive(mi.enabled);
            let sub = Popover::new();
            sub.add_css_class("tray-menu");
            sub.set_has_arrow(false);
            let sub_box = build_menu_box(&mi.submenu, address, menu_path, tx, root);
            sub.set_child(Some(&sub_box));
            sub.set_position(menu_side());
            mb.set_popover(Some(&sub));
            vbox.append(&mb);
        } else if !matches!(mi.toggle_type, ToggleType::CannotBeToggled) {
            let cb = CheckButton::with_label(&label);
            cb.set_active(matches!(mi.toggle_state, ToggleState::On));
            cb.set_sensitive(mi.enabled);
            wire_click_toggle(&cb, address, menu_path, mi.id, tx, root);
            vbox.append(&cb);
        } else {
            let lbl = Label::new(Some(&label));
            lbl.set_xalign(0.0);
            lbl.set_halign(Align::Start);
            let b = Button::new();
            b.set_child(Some(&lbl));
            b.add_css_class("flat");
            b.set_sensitive(mi.enabled);
            wire_click_button(&b, address, menu_path, mi.id, tx, root);
            vbox.append(&b);
        }
    }

    vbox
}

fn wire_click_button(
    b: &Button,
    address: &str,
    menu_path: &str,
    id: i32,
    tx: &UnboundedSender<Cmd>,
    root: &Popover,
) {
    let tx = tx.clone();
    let address = address.to_string();
    let menu_path = menu_path.to_string();
    let root = root.downgrade();
    b.connect_clicked(move |_| {
        let _ = tx.send(Cmd::MenuClick {
            address: address.clone(),
            menu_path: menu_path.clone(),
            submenu_id: id,
        });
        if let Some(pop) = root.upgrade() {
            pop.popdown();
        }
    });
}

fn wire_click_toggle(
    cb: &CheckButton,
    address: &str,
    menu_path: &str,
    id: i32,
    tx: &UnboundedSender<Cmd>,
    root: &Popover,
) {
    let tx = tx.clone();
    let address = address.to_string();
    let menu_path = menu_path.to_string();
    let root = root.downgrade();
    cb.connect_toggled(move |_| {
        let _ = tx.send(Cmd::MenuClick {
            address: address.clone(),
            menu_path: menu_path.clone(),
            submenu_id: id,
        });
        if let Some(pop) = root.upgrade() {
            pop.popdown();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_mnemonics_are_preserved() {
        assert_eq!(menu_label("_Open my__file"), "Open my_file");
        assert_eq!(menu_label("___Online_"), "_Online");
    }

    #[test]
    fn pixmaps_must_have_exactly_four_bytes_per_pixel() {
        let mut sample = IconPixmap {
            width: 2,
            height: 3,
            pixels: vec![0; 24],
        };
        assert!(valid_pixels(&sample));
        sample.height = -3;
        assert!(!valid_pixels(&sample));
        sample.height = 4;
        assert!(!valid_pixels(&sample));
        sample.width = i32::MAX;
        assert!(!valid_pixels(&sample));
    }

    #[test]
    fn recognizes_wifi_signal_from_nm_applet() {
        for icon in [
            "nm-signal-00",
            "nm-signal-75",
            "nm-signal-100-secure",
            "network-wireless-signal-good-symbolic",
        ] {
            assert!(is_wifi_signal("nm-applet", Some(icon)), "{icon}");
        }
    }

    #[test]
    fn leaves_other_connections_and_apps_in_the_tray() {
        for icon in [
            "nm-vpn-active-lock",
            "nm-vpn-connecting01",
            "nm-device-wired",
            "nm-device-wwan",
            "nm-no-connection",
            "nm-signal-75-vpn",
        ] {
            assert!(!is_wifi_signal("nm-applet", Some(icon)), "{icon}");
        }
        assert!(!is_wifi_signal("nm-applet", None));
        assert!(!is_wifi_signal("other", Some("nm-signal-75")));
    }
}
