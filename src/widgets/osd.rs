//! A single, non-interactive layer for hardware keys and rail scrolling.
//! No initial popup, keyboard grab, exclusive zone or change to canvas focus.
use super::levels::{Kind, Levels, Reading};
use crate::util::{class, status_icon};
use gtk4::{self as gtk, ApplicationWindow, Box as GtkBox, Orientation, cairo, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

fn changed(before: Option<Reading>, after: Option<Reading>) -> bool {
    matches!((before,after),(Some(old),Some(new)) if old != new)
}

struct Indicator {
    window: ApplicationWindow,
    icon: gtk::Image,
    label: gtk::Label,
    meter: gtk::ProgressBar,
    value: gtk::Label,
    timer: RefCell<Option<glib::SourceId>>,
}

impl Indicator {
    fn show(self: &Rc<Self>, rail: &ApplicationWindow, kind: Kind, reading: Option<Reading>) {
        let cfg = crate::config::current();
        if !cfg.center.osd {
            return;
        }
        if let Some(id) = self.timer.take() {
            id.remove();
        }
        if !self.window.is_visible() {
            if self.window.is_realized() {
                gtk::prelude::WidgetExt::unrealize(&self.window);
            }
            let left = cfg.bar.position == crate::config::Side::Left;
            self.window.set_anchor(Edge::Left, left);
            self.window.set_anchor(Edge::Right, !left);
            let inset = if cfg.bar.enabled {
                rail.width() + 12
            } else {
                12
            };
            self.window
                .set_margin(Edge::Left, if left { inset } else { 0 });
            self.window
                .set_margin(Edge::Right, if left { 0 } else { inset });
            if let Some(output) = rail
                .surface()
                .and_then(|s| s.display().monitor_at_surface(&s))
            {
                self.window.set_monitor(Some(&output));
            }
        }
        self.value.set_visible(reading.is_some());
        self.meter.set_visible(reading.is_some());
        if let Some(reading) = reading {
            status_icon(&self.icon, kind.icon(Some(reading)));
            self.label.set_text(kind.label());
            self.value.set_text(&format!("{}%", reading.percent));
            self.meter
                .set_fraction(f64::from(reading.percent.min(100)) / 100.);
        } else {
            status_icon(&self.icon, "dialog-warning-symbolic");
            self.label
                .set_text(&format!("Could not adjust {}", kind.label().to_lowercase()));
        }
        class(&self.window, "muted", reading.is_none_or(|r| r.muted));
        self.window.set_visible(true);
        let weak = Rc::downgrade(self);
        let delay = if reading.is_some() { 1200 } else { 2400 };
        self.timer.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(delay),
            move || {
                if let Some(indicator) = weak.upgrade() {
                    indicator.timer.take();
                    indicator.window.set_visible(false);
                }
            },
        )));
    }
}

pub fn install(
    app: &gtk::Application,
    rail: &ApplicationWindow,
    center: &ApplicationWindow,
    popup: &ApplicationWindow,
    canvas: &crate::monitor::Activity,
    levels: &Levels,
) {
    let window = ApplicationWindow::new(app);
    window.set_decorated(false);
    window.set_focusable(false);
    window.set_can_target(false);
    window.add_css_class("level-osd");
    window.init_layer_shell();
    window.set_namespace(Some("menyazaebalibari-level"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(-1);
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Right, true);
    window.set_margin(Edge::Bottom, 105);
    window.connect_realize(|win| {
        if let Some(surface) = win.surface() {
            surface.set_input_region(&cairo::Region::create());
        }
    });
    let row = GtkBox::new(Orientation::Horizontal, 11);
    let icon = gtk::Image::new();
    icon.set_pixel_size(19);
    let stack = GtkBox::new(Orientation::Vertical, 6);
    stack.set_width_request(142);
    let head = GtkBox::new(Orientation::Horizontal, 10);
    let label = gtk::Label::new(None);
    label.set_xalign(0.);
    label.set_hexpand(true);
    let value = gtk::Label::new(None);
    value.add_css_class("osd-value");
    let meter = gtk::ProgressBar::new();
    head.append(&label);
    head.append(&value);
    stack.append(&head);
    stack.append(&meter);
    row.append(&icon);
    row.append(&stack);
    window.set_child(Some(&row));

    let indicator = Rc::new(Indicator {
        window,
        icon,
        label,
        meter,
        value,
        timer: RefCell::default(),
    });
    for level in [&levels.speaker, &levels.mic, &levels.brightness] {
        let error = indicator.clone();
        let parent = rail.downgrade();
        let kind = level.kind;
        level.on_failure(move || {
            if let Some(rail) = parent.upgrade() {
                error.show(&rail, kind, None);
            }
        });
        let before = Cell::new(None);
        let indicator = indicator.clone();
        let rail = rail.downgrade();
        let center = center.downgrade();
        let popup = popup.downgrade();
        let in_view = canvas.check();
        level.listen(move |after| {
            if !changed(before.replace(after), after)
                || popup.upgrade().is_some_and(|p| p.is_visible())
                || center
                    .upgrade()
                    .is_some_and(|win| in_view() && win.is_active())
            {
                return;
            }
            if let (Some(rail), Some(reading)) = (rail.upgrade(), after) {
                indicator.show(&rail, kind, Some(reading));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_and_unavailable_devices_do_not_show_feedback() {
        let a = Some(Reading {
            percent: 60,
            minimum: 0,
            muted: false,
        });
        assert!(!changed(None, a));
        assert!(!changed(a, None));
        assert!(!changed(a, a));
        assert!(changed(
            a,
            Some(Reading {
                percent: 60,
                minimum: 0,
                muted: true
            })
        ));
    }
}
