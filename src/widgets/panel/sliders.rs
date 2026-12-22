use super::{card, divider, icon, label, outputs, section_title};
use crate::{
    util::class,
    widgets::levels::{Kind, Level, Levels},
};
use gtk4::{self as gtk, Box as GtkBox, Orientation, prelude::*};
use std::{cell::Cell, rc::Rc};

fn slider(level: &Level) -> GtkBox {
    let kind = level.kind;
    let row = GtkBox::new(Orientation::Horizontal, 9);
    row.add_css_class("panel-slider");
    let symbol = icon(kind.icon(None), 16);
    let name = label(kind.label(), "slider-name");
    name.set_width_chars(9);
    let percent = label("—", "number");
    percent.set_xalign(1.);
    percent.set_width_chars(4);
    let scale = gtk::Scale::with_range(
        Orientation::Horizontal,
        if kind == Kind::Brightness { 1. } else { 0. },
        100.,
        1.,
    );
    scale.set_hexpand(true);
    scale.set_draw_value(false);
    scale.set_round_digits(0);
    scale.set_sensitive(false);
    scale.add_css_class("panel-scale");
    scale.update_property(&[gtk::accessible::Property::Label(kind.label())]);
    row.append(&symbol);
    row.append(&name);
    row.append(&scale);
    row.append(&percent);
    let syncing = Rc::new(Cell::new(false));
    let sync = syncing.clone();
    let control = level.clone();
    scale.connect_value_changed(move |bar| {
        if !sync.get() {
            control.set(bar.value().round() as u32);
        }
    });
    let weak = row.downgrade();
    let slider = scale.downgrade();
    level.listen(move |reading| {
        let Some(scale) = slider.upgrade() else {
            return;
        };
        if let Some(row) = weak.upgrade() {
            class(&row, "muted", reading.is_some_and(|r| r.muted));
        }
        scale.set_sensitive(reading.is_some());
        crate::util::status_icon(&symbol, kind.icon(reading));
        syncing.set(true);
        if let Some(v) = reading {
            if kind == Kind::Brightness {
                scale.set_range(f64::from(v.minimum), 100.);
                scale.set_tooltip_text(Some(&format!("Brightness · {}–100%", v.minimum)));
            }
            scale.set_value(f64::from(v.percent));
            percent.set_text(&format!("{}%", v.percent));
        } else {
            percent.set_text("—");
        }
        syncing.set(false);
    });
    row
}

pub fn create(levels: &Levels, sources: &super::Sources) -> GtkBox {
    let body = card();
    body.add_css_class("sliders");
    body.set_spacing(6);
    body.append(&section_title("Sound and brightness"));
    for level in [&levels.speaker, &levels.mic, &levels.brightness] {
        body.append(&slider(level));
    }
    body.append(&divider());
    let ports = GtkBox::new(Orientation::Vertical, 0);
    ports.append(&outputs::create(&levels.speaker, &sources.sinks));
    ports.append(&outputs::create(&levels.mic, &sources.inputs));
    body.append(&ports);
    body
}
