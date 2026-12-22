use super::{bluetooth, caption, icon, label, section_title, wifi};
use crate::{
    monitor::{Monitor, command},
    util::class,
    widgets::{Model, levels::Level},
};
use gtk4::{self as gtk, Box as GtkBox, Button, Orientation, glib, prelude::*};
use std::future::Future;

struct Tile {
    body: GtkBox,
    icon: gtk::Image,
    value: gtk::Label,
}

impl Tile {
    fn new(title: &str, menu: bool) -> Self {
        let body = GtkBox::new(Orientation::Horizontal, 9);
        body.add_css_class("quick-tile");
        let image = gtk::Image::new();
        image.set_pixel_size(17);
        image.add_css_class("tile-icon");
        let text = GtkBox::new(Orientation::Vertical, 1);
        text.set_valign(gtk::Align::Center);
        let value = caption("…", "tile-value");
        text.append(&label(title, "tile-title"));
        text.append(&value);
        body.append(&image);
        body.append(&text);
        if menu {
            let arrow = icon("pan-down-symbolic", 12);
            arrow.add_css_class("tile-arrow");
            body.append(&arrow);
        }
        Self {
            body,
            icon: image,
            value,
        }
    }

    fn update(&self, image: &str, message: &str, active: bool) {
        crate::util::status_icon(&self.icon, image);
        self.value.set_text(message);
        class(&self.body, "enabled", active);
    }
}

fn audio(level: &Level) -> Button {
    let tile = Tile::new(level.kind.label(), false);
    let button = Button::new();
    button.add_css_class("tile-button");
    button.set_child(Some(&tile.body));
    button.set_sensitive(false);
    let control = level.clone();
    button.connect_clicked(move |_| control.toggle());
    let weak = button.downgrade();
    let kind = level.kind;
    level.listen(move |reading| {
        let Some(btn) = weak.upgrade() else { return };
        let active = reading.is_some_and(|r| !r.muted);
        let status = match reading {
            None => "Unavailable",
            Some(r) if r.muted => "Muted",
            Some(_) => "On",
        };
        btn.set_sensitive(reading.is_some());
        let verb = if active { "Turn off" } else { "Turn on" };
        btn.set_tooltip_text(Some(&format!("{} {}", verb, kind.label().to_lowercase())));
        tile.update(kind.icon(reading), status, active);
    });
    button
}

pub fn create(model: &Model) -> GtkBox {
    let grid = GtkBox::new(Orientation::Horizontal, 10);
    grid.set_homogeneous(true);
    let levels = GtkBox::new(Orientation::Horizontal, 10);
    levels.set_homogeneous(true);
    levels.append(&audio(&model.levels.speaker));
    levels.append(&audio(&model.levels.mic));
    let networks = GtkBox::new(Orientation::Horizontal, 10);
    networks.set_homogeneous(true);
    networks.append(&wifi::create(&model.wifi));
    networks.append(&bluetooth::create(&model.bluetooth));
    grid.append(&levels);
    grid.append(&networks);
    grid
}

fn parse_dnd(text: &str) -> Option<bool> {
    let mut modes = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .peekable();
    modes.peek()?;
    Some(modes.any(|mode| mode == "do-not-disturb"))
}

pub(super) fn dnd_source(activity: &crate::monitor::Activity) -> Option<Monitor<Option<bool>>> {
    glib::find_program_in_path("makoctl")?;
    let mode = Monitor::new(|| async { parse_dnd(&command(&["makoctl", "mode"]).await?) });
    mode.while_active(activity, 5);
    Some(mode)
}

pub fn do_not_disturb(mode: &Option<Monitor<Option<bool>>>) -> Button {
    let button = Button::new();
    button.add_css_class("dnd");
    button.set_visible(false);
    let Some(mode) = mode.clone() else {
        return button;
    };
    let btn = button.downgrade();
    mode.listen(move |state| {
        let Some(btn) = btn.upgrade() else { return };
        btn.set_visible(state.is_some());
        let on = *state == Some(true);
        class(&btn, "active", on);
        btn.set_icon_name(if on {
            "notifications-disabled-symbolic"
        } else {
            "preferences-system-notifications-symbolic"
        });
        btn.set_tooltip_text(Some(if on {
            "Allow notifications"
        } else {
            "Do not disturb"
        }));
    });
    button.connect_clicked(move |button| {
        let Some(active) = mode.current().flatten() else {
            return;
        };
        button.set_sensitive(false);
        let button = button.clone();
        let mode = mode.clone();
        glib::spawn_future_local(async move {
            let _ = command(&[
                "makoctl",
                "mode",
                if active { "-r" } else { "-a" },
                "do-not-disturb",
            ])
            .await;
            mode.refresh();
            button.set_sensitive(true);
        });
    });
    button
}

/// A failed action stays visible inside its own popover, without a notification daemon.
#[derive(Clone)]
pub(super) struct Feedback {
    controls: glib::WeakRef<GtkBox>,
    note: gtk::Label,
}

impl Feedback {
    pub fn new(controls: &GtkBox) -> Self {
        let note = label("", "feedback");
        note.set_visible(false);
        note.set_wrap(true);
        note.set_max_width_chars(36);
        Self {
            controls: controls.downgrade(),
            note,
        }
    }
    pub fn note(&self) -> &gtk::Label {
        &self.note
    }
    pub fn run(
        &self,
        status: &str,
        failure: &'static str,
        task: impl Future<Output = bool> + 'static,
    ) {
        let Some(area) = self.controls.upgrade() else {
            return;
        };
        if !area.is_sensitive() {
            return;
        }
        area.set_sensitive(false);
        let note = self.note.clone();
        note.remove_css_class("error");
        note.set_text(status);
        note.set_visible(true);
        glib::spawn_future_local(async move {
            let ok = task.await;
            area.set_sensitive(true);
            note.set_visible(!ok);
            if !ok {
                note.add_css_class("error");
                note.set_text(failure);
            }
        });
    }
}

pub(super) struct NetworkMenu {
    pub button: gtk::MenuButton,
    pub power: Button,
    pub refresh: Button,
    pub list: GtkBox,
    pub feedback: Feedback,
    tile: Tile,
}

impl NetworkMenu {
    pub fn new(title: &str) -> Self {
        let tile = Tile::new(title, true);
        let button = gtk::MenuButton::new();
        button.add_css_class("tile-button");
        button.set_child(Some(&tile.body));
        button.set_sensitive(false);
        let pop = gtk::Popover::new();
        pop.add_css_class("bar-popover");
        pop.set_has_arrow(false);
        let body = GtkBox::new(Orientation::Vertical, 8);
        body.set_width_request(298);
        let controls = GtkBox::new(Orientation::Vertical, 8);
        let header = GtkBox::new(Orientation::Horizontal, 6);
        let title = section_title(title);
        title.set_hexpand(true);
        header.append(&title);
        let refresh = Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some("Refresh list"));
        header.append(&refresh);
        let power = Button::new();
        power.add_css_class("power");
        header.append(&power);
        controls.append(&header);
        let list = GtkBox::new(Orientation::Vertical, 3);
        controls.append(&scroll_list(&list));
        let feedback = Feedback::new(&controls);
        body.append(&controls);
        body.append(feedback.note());
        pop.set_child(Some(&body));
        button.set_popover(Some(&pop));
        Self {
            button,
            tile,
            list,
            feedback,
            power,
            refresh,
        }
    }

    pub fn update(&self, name: &str, message: &str, enabled: Option<bool>, connected: bool) {
        self.button.set_sensitive(enabled.is_some());
        self.button.set_tooltip_text(Some(message));
        self.tile.update(name, message, connected);
        self.refresh.set_sensitive(enabled == Some(true));
        self.power.set_label(if enabled == Some(true) {
            "Turn off"
        } else {
            "Turn on"
        });
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
    }
}

pub(super) fn scroll_list(list: &GtkBox) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .max_content_height(242)
        .propagate_natural_height(true)
        .child(list)
        .build()
}

pub(super) fn item(name: &str, image: &str, suffix: &str, active: bool) -> Button {
    let row = Button::new();
    row.add_css_class("device-row");
    class(&row, "selected", active);
    let line = GtkBox::new(Orientation::Horizontal, 9);
    line.append(&icon(image, 16));
    line.append(&caption(name, "device-name"));
    if !suffix.is_empty() {
        line.append(&label(suffix, "detail"));
    }
    if active {
        line.append(&icon("object-select-symbolic", 14));
    }
    row.set_child(Some(&line));
    row.set_tooltip_text(Some(name));
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_mako_mode_without_confusing_other_modes() {
        assert_eq!(parse_dnd("default\ndo-not-disturb\n"), Some(true));
        assert_eq!(parse_dnd("default\n"), Some(false));
        assert_eq!(parse_dnd(""), None);
    }
}
