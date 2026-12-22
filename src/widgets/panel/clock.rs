use crate::{monitor::Monitor, widgets::clock::Minute};
use gtk4::{Box as GtkBox, Orientation, prelude::*};

pub fn create(data: &Monitor<Minute>) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    let date = super::label("", "panel-date");
    let time = super::label("", "panel-time");
    row.set_valign(gtk4::Align::Center);
    row.append(&date);
    row.append(&time);
    data.listen(move |now| {
        date.set_text(&now.long_date());
        time.set_text(&now.time);
    });
    row
}
