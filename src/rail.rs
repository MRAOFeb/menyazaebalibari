//! Lay out existing widget instances so we never register another tray or monitor.
use crate::{
    config::{self, Bar, Module, Side},
    widgets::{self, Model, workspaces},
};
use gtk4::{
    self as gtk, ApplicationWindow, Box as GtkBox, CenterBox, Orientation, Widget, glib, prelude::*,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

fn section(id: Module) -> u8 {
    use Module::*;
    match id {
        Workspace => 0,
        Clock | Tray => 1,
        System => 2,
        Center => 3,
        _ => 4,
    }
}

// Preserve the application-controlled visibility of e.g. tray and battery.
fn arrange(groups: &[GtkBox; 3], modules: &HashMap<Module, Widget>, bar: &Bar) {
    for child in modules.values() {
        if let Some(parent) = child.parent().and_downcast::<GtkBox>() {
            parent.remove(child)
        }
    }
    for (group, ids) in groups.iter().zip(bar.groups()) {
        while let Some(w) = group.first_child() {
            group.remove(&w)
        }
        group.set_spacing(bar.spacing);
        let mut previous = None;
        let mut card = GtkBox::new(Orientation::Vertical, 2);
        for &id in ids {
            let Some(widget) = modules.get(&id) else {
                continue;
            };
            let kind = section(id);
            if kind == 3 {
                group.append(widget)
            } else {
                if previous != Some(kind) {
                    card = GtkBox::new(Orientation::Vertical, if kind == 1 { 6 } else { 2 });
                    card.add_css_class("rail-group");
                    group.append(&card);
                }
                card.append(widget);
                if id == Module::Workspace {
                    // This card has only one child. Hide its padding too when
                    // the compact map and both workspace controls are off.
                    widget
                        .bind_property("visible", &card, "visible")
                        .sync_create()
                        .build();
                }
            }
            previous = Some(kind);
        }
    }
}

pub fn build(app: &gtk::Application) {
    let window = ApplicationWindow::new(app);
    window.add_css_class("Bar");
    window.set_decorated(false);
    window.init_layer_shell();
    window.set_layer(Layer::Top);
    window.set_namespace(Some("menyazaebalibari-bar"));
    window.set_default_size(2, -1);
    window.set_keyboard_mode(KeyboardMode::None);
    for edge in [Edge::Top, Edge::Bottom] {
        window.set_anchor(edge, true)
    }
    let activity = crate::monitor::Activity::default();
    let workspace = if workspaces::is_driftwm() {
        Some(workspaces::drift_maps(app, &window, activity.clone()))
    } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty()) {
        Some(workspaces::create())
    } else {
        None
    };

    // A map-only session should not claim the tray, start device polling or
    // launch pactl. A live preview can still enable the other surfaces later.
    let app = app.clone();
    let controls = OnceCell::new();
    let built = Cell::new(false);
    config::listen(move |cfg| {
        if !cfg.bar.enabled && !cfg.center.enabled && !cfg.center.osd {
            return;
        }
        let (model, gear) = controls.get_or_init(|| {
            let model = Model::new(activity.clone());
            let gear = crate::center_action(&app, &window, model.clone());
            (model, gear)
        });
        if cfg.bar.enabled && !built.replace(true) {
            populate(window.clone(), model, gear, workspace.clone());
        }
    });
}

fn populate(
    window: ApplicationWindow,
    model: &Model,
    gear: &gtk::Button,
    workspace: Option<GtkBox>,
) {
    let rail = CenterBox::builder()
        .orientation(Orientation::Vertical)
        .vexpand(true)
        .build();
    rail.add_css_class("rail");
    let groups = [gtk::Align::Start, gtk::Align::Center, gtk::Align::End].map(|align| {
        let group = GtkBox::new(Orientation::Vertical, 5);
        group.set_valign(align);
        group
    });
    groups[1].set_margin_bottom(7);
    groups[1].set_margin_top(7);
    rail.set_start_widget(Some(&groups[0]));
    rail.set_center_widget(Some(&groups[1]));
    rail.set_end_widget(Some(&groups[2]));
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .child(&rail)
        .build();
    let surface = GtkBox::new(Orientation::Horizontal, 0);
    surface.set_width_request(2);
    // A transparent, empty snapshot may leave the last buffer on screen on
    // Wayland. Keep a thin, painted edge mapped while waiting for a hover.
    let hint = GtkBox::new(Orientation::Vertical, 0);
    hint.add_css_class("rail-edge");
    hint.set_width_request(2);
    scroll
        .bind_property("visible", &hint, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    surface.append(&hint);
    surface.append(&scroll);
    window.set_child(Some(&surface));

    let (wifi, wifi_slot) = widgets::wifi::create(&model.wifi);
    let tray = widgets::tray::create(wifi_slot);
    let clock = widgets::clock::create(&model.clock);
    let clock_block = GtkBox::new(Orientation::Vertical, 2);
    if workspaces::is_driftwm() {
        clock_block.append(&widgets::recording::create());
    }
    clock_block.append(&clock);
    let mut modules = HashMap::from([
        (Module::Clock, clock_block.upcast::<Widget>()),
        (Module::Tray, tray.upcast()),
        (
            Module::System,
            widgets::sysinfo::create(&model.metrics).upcast(),
        ),
        (Module::Wifi, wifi.upcast()),
        (
            Module::Bluetooth,
            widgets::bluetooth::create(&model.bluetooth).upcast(),
        ),
        (Module::Speaker, model.levels.speaker.rail().upcast()),
        (Module::Mic, model.levels.mic.rail().upcast()),
        (
            Module::Battery,
            widgets::battery::create(&model.battery).upcast(),
        ),
        (Module::Center, gear.clone().upcast()),
    ]);
    if let Some(workspace) = workspace {
        modules.insert(Module::Workspace, workspace.upcast());
    }
    let hovered = Rc::new(Cell::new(false));
    let motion = gtk::EventControllerMotion::new();
    motion.set_propagation_phase(gtk::PropagationPhase::Capture);
    let enter = hovered.clone();
    let body = scroll.clone();
    motion.connect_enter(move |_, _, _| {
        enter.set(true);
        if config::current().bar.autohide {
            body.set_visible(true)
        }
    });
    let leave = hovered.clone();
    let body = scroll.clone();
    motion.connect_leave(move |_| {
        leave.set(false);
        let inside = leave.clone();
        let body = body.clone();
        glib::timeout_add_local_once(Duration::from_millis(380), move || {
            if !inside.get() && config::current().bar.autohide {
                body.set_visible(false)
            }
        });
    });
    window.add_controller(motion);
    let last = RefCell::new(None::<Bar>);
    config::listen(move |cfg| {
        let bar = &cfg.bar;
        let old = last.replace(Some(bar.clone()));
        if old.as_ref() == Some(bar) {
            return;
        }
        let left = bar.position == Side::Left;
        window.set_anchor(Edge::Left, left);
        window.set_anchor(Edge::Right, !left);
        window.set_margin(Edge::Top, bar.margin);
        window.set_margin(Edge::Bottom, bar.margin);
        if bar.autohide || !bar.reserve_space {
            window.set_exclusive_zone(0)
        } else {
            window.auto_exclusive_zone_enable()
        }
        scroll.set_width_request(bar.width);
        clock.set_direction(if left {
            gtk::ArrowType::Right
        } else {
            gtk::ArrowType::Left
        });
        if old.is_none_or(|old| old.groups() != bar.groups() || old.spacing != bar.spacing) {
            arrange(&groups, &modules, bar);
        }
        scroll.set_visible(!bar.autohide || hovered.get());
        window.set_visible(bar.enabled);
    });
}
