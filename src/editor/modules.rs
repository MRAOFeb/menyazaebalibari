//! The same placement operation backs keyboard controls and drag-and-drop.
use super::{Editor, controls::*};
use crate::config::{Config, Module};
use gtk4::{self as gtk, Box, gdk, glib, prelude::*};

const GROUPS: [&str; 4] = ["Top", "Middle", "Bottom", "Off"];

fn name(id: Module) -> &'static str {
    use Module::*;
    match id {
        Workspace => "Map and keyboard layout",
        Clock => "Clock",
        Tray => "System tray",
        System => "CPU and memory",
        Wifi => "Wi-Fi",
        Bluetooth => "Bluetooth",
        Speaker => "Sound",
        Mic => "Microphone",
        Battery => "Battery",
        Center => "Control center",
    }
}

fn place(s: &Editor, id: Module, group: usize, before: Option<Module>) {
    s.edit(|c| c.bar.place(id, group, before));
    // End the drag or finish closing the drop-down before replacing the rows.
    let weak = Rc::downgrade(s);
    glib::idle_add_local_once(move || {
        if let Some(s) = weak.upgrade()
            && s.page.get() == 2
        {
            s.show(2);
        }
    });
}

use std::rc::Rc;

fn drop_site(
    s: &Editor,
    target: &Box,
    group: usize,
    before: Option<Module>,
    after: Option<Module>,
) {
    let drop = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
    let s = s.clone();
    drop.connect_drop(move |t, value, _, y| {
        let Ok(index) = value.get::<u32>() else {
            return false;
        };
        let Some(&id) = Module::ALL.get(index as usize) else {
            return false;
        };
        let upper = t.widget().is_none_or(|w| y < f64::from(w.height()) / 2.);
        if Some(id) != before {
            place(&s, id, group, if upper { before } else { after });
        }
        true
    });
    target.add_controller(drop);
}

fn move_button(
    s: &Editor,
    icon: &str,
    tip: &str,
    id: Module,
    group: usize,
    before: Option<Module>,
    enabled: bool,
) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("editor-icon");
    b.set_sensitive(enabled);
    b.set_tooltip_text(Some(tip));
    let s = s.clone();
    b.connect_clicked(move |_| place(&s, id, group, before));
    b
}

fn module_row(s: &Editor, ids: &[Module], group: usize, index: usize) -> Box {
    let id = ids[index];
    let b = line(7);
    b.add_css_class("editor-module");
    let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
    grip.set_cursor_from_name(Some("grab"));
    b.append(&grip);
    let title = label(name(id), "editor-name");
    title.set_hexpand(true);
    b.append(&title);
    let drag = gtk::DragSource::new();
    drag.set_actions(gdk::DragAction::MOVE);
    let token = Module::ALL.iter().position(|&v| v == id).unwrap() as u32;
    drag.set_content(Some(&gdk::ContentProvider::for_value(&token.to_value())));
    drag.connect_drag_begin(|src, _| {
        if let Some(w) = src.widget() {
            src.set_icon(
                Some(&gtk::WidgetPaintable::new(Some(&w))),
                14,
                w.height() / 2,
            );
        }
    });
    b.add_controller(drag);
    drop_site(s, &b, group, Some(id), ids.get(index + 1).copied());
    if group < 3 {
        b.append(&move_button(
            s,
            "go-up-symbolic",
            "Move up",
            id,
            group,
            index.checked_sub(1).map(|i| ids[i]),
            index > 0,
        ));
        b.append(&move_button(
            s,
            "go-down-symbolic",
            "Move down",
            id,
            group,
            ids.get(index + 2).copied(),
            index + 1 < ids.len(),
        ));
    }
    let choice = gtk::DropDown::from_strings(&GROUPS);
    choice.set_selected(group as u32);
    choice.set_tooltip_text(Some("Move to another group"));
    let s = s.clone();
    choice.connect_selected_notify(move |w| {
        if w.selected() < 4 {
            place(&s, id, w.selected() as usize, None);
        }
    });
    b.append(&choice);
    b
}

pub(super) fn build(s: &Editor, page: &Box, c: &Config) {
    note(
        page,
        "Drag a module into place or choose a group from the list on the right.",
    );
    let disabled = c.bar.disabled();
    for (group, ids) in c
        .bar
        .groups()
        .into_iter()
        .chain([disabled.as_slice()])
        .enumerate()
    {
        let block = card(page);
        let header = line(10);
        header.add_css_class("editor-target");
        let title = label(GROUPS[group], "editor-heading");
        title.set_hexpand(true);
        header.append(&title);
        if ids.is_empty() {
            header.append(&label("Drop here", "editor-note"));
        }
        drop_site(s, &header, group, None, None);
        block.append(&header);
        for i in 0..ids.len() {
            block.append(&module_row(s, ids, group, i));
        }
    }
}
