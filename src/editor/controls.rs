use super::Editor;
use crate::config::Config;
use gtk4::{self as gtk, Box, prelude::*};

pub(super) fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.);
    l.add_css_class(class);
    l
}

pub(super) fn line(spacing: i32) -> Box {
    Box::new(gtk::Orientation::Horizontal, spacing)
}

pub(super) fn stack(spacing: i32, class: &str) -> Box {
    let b = Box::new(gtk::Orientation::Vertical, spacing);
    b.add_css_class(class);
    b
}

pub(super) fn note(parent: &Box, text: &str) {
    let l = label(text, "editor-note");
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_max_width_chars(52);
    parent.append(&l)
}

pub(super) fn card(parent: &Box) -> Box {
    let b = stack(0, "editor-card");
    parent.append(&b);
    b
}

pub(super) fn row(parent: &Box, text: &str, child: &impl IsA<gtk::Widget>) {
    let b = line(12);
    b.add_css_class("editor-row");
    let title = label(text, "editor-name");
    title.set_hexpand(true);
    title.set_mnemonic_widget(Some(child));
    b.append(&title);
    child.set_valign(gtk::Align::Center);
    b.append(child);
    parent.append(&b);
}

pub(super) fn toggle(
    s: &Editor,
    parent: &Box,
    text: &str,
    value: bool,
    f: impl Fn(&mut Config, bool) + 'static,
) -> gtk::Switch {
    let control = gtk::Switch::new();
    control.set_active(value);
    let s = s.clone();
    control.connect_active_notify(move |w| s.edit(|c| f(c, w.is_active())));
    row(parent, text, &control);
    control
}

pub(super) fn step(
    s: &Editor,
    parent: &Box,
    text: &str,
    value: i32,
    range: (i32, i32),
    f: impl Fn(&mut Config, i32) + 'static,
) {
    let control = gtk::SpinButton::with_range(range.0 as f64, range.1 as f64, 1.);
    control.set_value(value as f64);
    control.set_numeric(true);
    control.set_width_chars(4);
    control.set_update_policy(gtk::SpinButtonUpdatePolicy::IfValid);
    let s = s.clone();
    control.connect_value_changed(move |w| s.edit(|c| f(c, w.value_as_int())));
    row(parent, text, &control);
}

pub(super) fn choices(
    s: &Editor,
    parent: &Box,
    text: &str,
    items: &[&str],
    selected: usize,
    f: impl Fn(&mut Config, usize) + 'static,
) {
    let choice = gtk::DropDown::from_strings(items);
    choice.set_selected(selected as u32);
    let s = s.clone();
    choice.connect_selected_notify(move |w| {
        if w.selected() != gtk::INVALID_LIST_POSITION {
            s.edit(|c| f(c, w.selected() as usize));
        }
    });
    row(parent, text, &choice);
}
