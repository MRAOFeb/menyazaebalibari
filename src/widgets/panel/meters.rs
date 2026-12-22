use super::label;
use crate::{
    monitor::Monitor,
    util::class,
    widgets::sysinfo::{Meter, Metrics, format_percent},
};
use gtk4::{Box as GtkBox, Orientation, prelude::*};

pub fn create(metrics: &Monitor<Metrics>) -> GtkBox {
    let meters = GtkBox::new(Orientation::Horizontal, 10);
    meters.set_homogeneous(true);
    for meter in [Meter::Cpu, Meter::Ram] {
        let tile = GtkBox::new(Orientation::Vertical, 4);
        tile.set_vexpand(true);
        tile.add_css_class("meter-tile");
        tile.add_css_class(if meter == Meter::Cpu { "cpu" } else { "ram" });
        tile.set_tooltip_text(Some("Last minute · 2 s intervals · 0–100%"));
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let key = label(meter.name(), "metric-key");
        key.set_hexpand(true);
        let number = label("—", "metric-value");
        row.append(&key);
        row.append(&number);
        tile.append(&row);
        let graph = meter.chart(metrics, 46);
        graph.set_vexpand(true);
        tile.append(&graph);
        let detail = label("—", "metric-detail");
        tile.append(&detail);
        meters.append(&tile);
        metrics.listen(move |m| {
            let value = meter.value(m);
            number.set_text(&format_percent(value));
            class(&number, "high", value.is_some_and(|v| v >= 90));
            let text = meter.detail(m).unwrap_or_else(|| "Last minute".into());
            detail.set_text(&text);
        });
    }
    meters
}
