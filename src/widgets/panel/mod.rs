//! Shared layout for the resizable canvas window and the local popup.
use super::{Model, levels::Levels};
use crate::monitor::{Activity, Monitor};
use gtk4::{
    self as gtk, Box as GtkBox, Button, Label, Orientation, PolicyType, ScrolledWindow, glib,
    pango::EllipsizeMode, prelude::*,
};

mod bluetooth;
mod clock;
mod media;
mod meters;
mod outputs;
mod overview;
mod quick;
mod sliders;
mod wifi;

/// Both presentations read the same selections and share each poll timer.
#[derive(Clone)]
pub struct Sources {
    pub activity: Activity,
    playback: media::Source,
    sinks: Monitor<Option<outputs::Devices>>,
    inputs: Monitor<Option<outputs::Devices>>,
    system: Monitor<overview::Info>,
    dnd: Option<Monitor<Option<bool>>>,
}

impl Sources {
    pub fn new(levels: &Levels) -> Self {
        let activity = Activity::default();
        levels.watch_panel(&activity);
        Self {
            playback: media::Source::new(&activity),
            sinks: outputs::monitor(&levels.speaker, &activity),
            inputs: outputs::monitor(&levels.mic, &activity),
            system: overview::monitor(&activity),
            dnd: quick::dnd_source(&activity),
            activity,
        }
    }
}

fn label(text: &str, style: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.);
    label.add_css_class(style);
    label
}

fn caption(text: &str, style: &str) -> Label {
    let widget = label(text, style);
    widget.set_ellipsize(EllipsizeMode::End);
    widget.set_single_line_mode(true);
    widget.set_hexpand(true);
    widget
}

fn icon(name: &str, size: i32) -> gtk::Image {
    let icon = gtk::Image::from_icon_name(name);
    icon.set_pixel_size(size);
    icon
}

fn card() -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("panel-card");
    card
}

fn section_title(text: &str) -> Label {
    label(text, "section-title")
}

fn divider() -> gtk::Separator {
    gtk::Separator::new(Orientation::Horizontal)
}

pub fn create(model: &Model, width: i32, close_panel: impl Fn() + 'static) -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("panel");
    let head = GtkBox::new(Orientation::Horizontal, 12);
    head.add_css_class("panel-header");
    let title = caption("Control center", "panel-title");
    head.append(&title);
    let date = clock::create(&model.clock);
    head.append(&date);
    head.append(&quick::do_not_disturb(&model.panel.dnd));
    let settings = Button::from_icon_name("preferences-other-symbolic");
    settings.add_css_class("close-button");
    settings.set_tooltip_text(Some("Panel settings"));
    let close_panel = std::rc::Rc::new(close_panel);
    let dismiss = close_panel.clone();
    settings.connect_clicked(move |_| {
        dismiss();
        if let Some(app) = gtk::gio::Application::default() {
            app.activate_action("settings", None)
        }
    });
    head.append(&settings);
    let close = Button::from_icon_name("window-close-symbolic");
    close.add_css_class("close-button");
    close.set_tooltip_text(Some("Close · Esc"));
    close.connect_clicked(move |_| close_panel());
    head.append(&close);
    root.append(&head);

    let body = GtkBox::new(Orientation::Vertical, 12);
    body.add_css_class("panel-body");
    let quick = quick::create(model);
    body.append(&quick);
    let columns = GtkBox::new(Orientation::Horizontal, 12);
    let left = GtkBox::new(Orientation::Vertical, 12);
    let sliders = sliders::create(&model.levels, &model.panel);
    let player = media::create(&model.panel.playback);
    let metrics = overview::create(model);
    left.append(&sliders);
    left.append(&player);
    columns.append(&left);
    columns.append(&metrics);
    let pair = columns.clone();
    let controls = quick.clone();
    crate::config::listen(move |cfg| {
        let c = &cfg.center;
        controls.set_visible(c.quick);
        sliders.set_visible(c.sliders);
        player.set_visible(c.media);
        metrics.set_visible(c.system);
        left.set_visible(c.sliders || c.media);
        pair.set_visible(c.sliders || c.media || c.system);
        pair.reorder_child_after(&metrics, if c.system_left { None } else { Some(&left) });
    });
    body.append(&columns);

    let scroll = ScrolledWindow::new();
    // External permits the viewport to shrink below the two-column minimum
    // during a compositor resize. It does not add a horizontal scrollbar.
    scroll.set_policy(PolicyType::External, PolicyType::Automatic);
    scroll.set_min_content_width(360);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&body));
    root.append(&scroll);

    // DriftWM configures the surface directly. GTK's default-width property
    // alone does not report those allocations. Measure the full header width.
    let measure = gtk::DrawingArea::builder()
        .content_height(1)
        .hexpand(true)
        .can_target(false)
        .build();
    root.insert_child_after(&measure, Some(&head));
    let resize = std::rc::Rc::new(move |width| {
        let compact = width < 696;
        let orientation = if compact {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        };
        columns.set_orientation(orientation);
        columns.set_homogeneous(!compact);
        quick.set_orientation(orientation);
        date.set_visible(width >= 505);
    });
    resize(width);
    let last = std::cell::Cell::new(None);
    measure.connect_resize(move |_, width, _| {
        let layout = Some((width < 696, width < 505));
        if last.replace(layout) != layout {
            let resize = resize.clone();
            glib::idle_add_local_once(move || resize(width));
        }
    });
    root
}
