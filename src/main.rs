mod cli;
mod config;
mod editor;
mod monitor;
mod rail;
mod theme;
mod util;
mod widgets;

use gtk4::{
    self as gtk, Align, Application, ApplicationWindow, Box as GtkBox, Button, Orientation, gdk,
    glib, prelude::*,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::process::ExitCode;
use widgets::{Model, panel, workspaces};

fn center_action(app: &Application, rail: &ApplicationWindow, model: Model) -> Button {
    let center = ApplicationWindow::builder()
        .application(app)
        .title("Control center")
        .decorated(false)
        .hide_on_close(true)
        .default_width(config::current().center.width)
        .default_height(config::current().center.height)
        .build();
    center.add_css_class("control-window");
    let toggle = Button::from_icon_name("preferences-system-symbolic");
    toggle.add_css_class("expand-toggle");
    toggle.set_tooltip_text(Some(
        "Control center · Super+Shift+C\nRight-click to open here\nMiddle-click for settings",
    ));
    toggle.set_action_name(Some("app.open-center"));
    let middle = gtk::GestureClick::new();
    middle.set_button(gdk::BUTTON_MIDDLE);
    middle.connect_pressed(|g, _, _, _| {
        if let Some(app) = gtk::gio::Application::default() {
            app.activate_action("settings", None)
        }
        g.set_state(gtk::EventSequenceState::Claimed);
    });
    toggle.add_controller(middle);
    let canvas = &model.panel.activity;
    canvas.attach(&center);
    let popup = local_center(app, rail, &toggle, model.clone());
    widgets::osd::install(app, rail, &center, &popup, canvas, &model.levels);
    let control = toggle.clone();
    let first = center.clone();
    let second = popup.clone();
    config::listen(move |c| {
        control.set_visible(c.center.enabled);
        first.set_default_size(c.center.width, c.center.height);
        if !c.center.enabled {
            first.set_visible(false);
            second.set_visible(false);
        }
    });
    let indicator = toggle.downgrade();
    canvas.listen(move |active| {
        if let Some(btn) = indicator.upgrade() {
            util::class(&btn, "active", *active);
        }
    });
    close_on_escape(&center);

    let action = gtk::gio::SimpleAction::new("open-center", None);
    action.connect_activate(move |_, _| {
        if !config::current().center.enabled {
            return;
        }
        popup.set_visible(false);
        if center.child().is_none() {
            let window = center.downgrade();
            center.set_child(Some(&panel::create(
                &model,
                config::current().center.width,
                move || {
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                },
            )));
        }
        if center.is_visible() && workspaces::is_driftwm() {
            // A regular canvas window can be far outside the current viewport.
            glib::spawn_future_local(async {
                let _ = monitor::command(&["driftwm", "msg", "focus", "org.menyazaebalibari.Bar"])
                    .await;
            });
        }
        // A hidden window can still have a hover frame in flight on Wayland.
        // Start the next presentation with a fresh surface and frame clock.
        if !center.is_visible() && center.is_realized() {
            WidgetExt::unrealize(&center);
        }
        center.present();
    });
    app.add_action(&action);
    toggle
}

fn close_on_escape(center: &ApplicationWindow) {
    let keys = gtk::EventControllerKey::new();
    // Let any open popover handle Escape before closing the entire center.
    let weak = center.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape
            && let Some(center) = weak.upgrade()
        {
            center.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    center.add_controller(keys);
}

// A transient layer stays put at any zoom. The backdrop consumes outside
// clicks so dismissing the panel cannot also click an application below it.
fn local_center(
    app: &Application,
    rail: &ApplicationWindow,
    button: &Button,
    model: Model,
) -> ApplicationWindow {
    let popup = ApplicationWindow::builder()
        .application(app)
        .title("Control center")
        .decorated(false)
        .hide_on_close(true)
        .build();
    popup.add_css_class("local-center");
    popup.init_layer_shell();
    popup.set_namespace(Some("menyazaebalibari-control-popup"));
    popup.set_layer(Layer::Overlay);
    popup.set_exclusive_zone(-1);
    for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        popup.set_anchor(edge, true);
    }
    close_on_escape(&popup);
    let activity = model.panel.activity.clone();
    popup.connect_visible_notify(move |popup| activity.set_local(popup.is_visible()));
    let weak = popup.downgrade();
    let rail = rail.downgrade();
    let contents = std::cell::OnceCell::new();
    let action = gtk::gio::SimpleAction::new("open-here", None);
    action.connect_activate(move |_, _| {
        let (Some(popup), Some(rail)) = (weak.upgrade(), rail.upgrade()) else {
            return;
        };
        if !config::current().center.enabled {
            return;
        }
        if popup.is_visible() {
            popup.close();
            return;
        }
        let display = WidgetExt::display(&rail);
        let Some(monitor) = rail
            .surface()
            .and_then(|s| display.monitor_at_surface(&s))
            .or_else(|| display.monitors().item(0)?.downcast().ok())
        else {
            return;
        };
        if popup.is_realized() {
            WidgetExt::unrealize(&popup);
        }
        popup.set_monitor(Some(&monitor));
        let area = monitor.geometry();
        let cfg = config::current();
        let inset = if cfg.bar.inset() > 0 {
            rail.width().max(cfg.bar.width)
        } else {
            0
        };
        let width = cfg.center.width.min((area.width() - inset - 24).max(362));
        let height = cfg.center.height.min((area.height() - 40).max(180));
        let child = contents.get_or_init(|| {
            let overlay = gtk::Overlay::new();
            let backdrop = GtkBox::new(Orientation::Vertical, 0);
            let click = gtk::GestureClick::new();
            click.set_button(0);
            let win = popup.downgrade();
            click.connect_released(move |_, _, _, _| {
                if let Some(win) = win.upgrade() {
                    win.close();
                }
            });
            backdrop.add_controller(click);
            overlay.set_child(Some(&backdrop));
            let win = popup.downgrade();
            let child = panel::create(&model, width, move || {
                if let Some(win) = win.upgrade() {
                    win.close();
                }
            });
            child.set_halign(Align::End);
            child.set_valign(Align::End);
            child.set_margin_bottom(20);
            overlay.add_overlay(&child);
            popup.set_child(Some(&overlay));
            child
        });
        let left = cfg.bar.position == config::Side::Left;
        child.set_halign(if left { Align::Start } else { Align::End });
        child.set_margin_start(if left { inset + 10 } else { 0 });
        child.set_margin_end(if left { 0 } else { inset + 10 });
        child.set_size_request(width, height);
        popup.set_keyboard_mode(KeyboardMode::Exclusive);
        popup.present();
    });
    app.add_action(&action);
    let right = gtk::GestureClick::new();
    right.set_button(gdk::BUTTON_SECONDARY);
    right.connect_pressed(|g, _, _, _| {
        if let Some(app) = gtk::gio::Application::default() {
            app.activate_action("open-here", None);
        }
        g.set_state(gtk::EventSequenceState::Claimed);
    });
    button.add_controller(right);
    popup
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match cli::standalone(&args[1..]) {
        Ok(Some(status)) => return status,
        Ok(None) => {}
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(err) = glib::setenv("GSK_RENDERER", "cairo", false) {
        eprintln!("[bar] {err}");
    }
    let app = Application::builder()
        .application_id("org.menyazaebalibari.Bar")
        .flags(gtk::gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        editor::install(app);
        theme::install(app);
        rail::build(app);
    });
    app.connect_command_line(|app, cmd| {
        let args = cmd.arguments();
        match args.get(1).and_then(|x| x.to_str()) {
            Some("--reload") => app.activate_action("reload", None),
            Some("--settings") => app.activate_action("settings", None),
            Some("--open-here") if config::current().center.enabled => {
                app.activate_action("open-here", None)
            }
            Some("--open-center") if config::current().center.enabled => {
                app.activate_action("open-center", None)
            }
            Some("--toggle-minimap") => {
                let cfg = config::current();
                if !app.has_action("toggle-minimap")
                    || !cfg.minimap.enabled
                    || !cfg.minimap.floating
                {
                    if !cmd.is_remote() {
                        app.quit();
                    }
                    return glib::ExitCode::FAILURE;
                }
                app.activate_action("toggle-minimap", None);
            }
            None if cmd.is_remote() && config::current().center.enabled => {
                app.activate_action("open-center", None)
            }
            _ => {}
        }
        glib::ExitCode::SUCCESS
    });
    let result = app.run_with_args(&args);
    if result != glib::ExitCode::SUCCESS && args.get(1).is_some_and(|s| s == "--toggle-minimap") {
        eprintln!("The floating minimap must be enabled in a DriftWM session.");
    }
    ExitCode::from(result.get())
}
