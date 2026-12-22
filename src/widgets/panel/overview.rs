//! System details are only sampled while the center is mapped.
use super::{caption, card, divider, icon, label, meters, section_title};
use crate::{
    monitor::Monitor,
    util::class,
    widgets::{Model, battery::State},
};
use gtk4::{self as gtk, Box as GtkBox, Label, Orientation, gio, prelude::*};
use std::fs;

fn format_uptime(text: &str) -> Option<String> {
    let seconds = text.split_whitespace().next()?.parse::<f64>().ok()?;
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let minutes = (seconds / 60.0) as u64;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    Some(if days > 0 {
        format!("{days} d {hours} h {minutes} min")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min")
    })
}

fn format_load(text: &str) -> Option<String> {
    let values: Vec<&str> = text.split_whitespace().take(3).collect();
    if values.len() != 3
        || values
            .iter()
            .any(|v| v.parse::<f64>().map_or(true, |n| !n.is_finite() || n < 0.0))
    {
        return None;
    }
    Some(values.join(" / "))
}

fn disk_usage() -> Option<(f64, String)> {
    let home = std::env::var_os("HOME")?;
    let file = gio::File::for_path(home);
    let info = file
        .query_filesystem_info(
            "filesystem::size,filesystem::free",
            None::<&gio::Cancellable>,
        )
        .ok()?;
    if !info.has_attribute("filesystem::size") || !info.has_attribute("filesystem::free") {
        return None;
    }
    let total = info.attribute_uint64("filesystem::size");
    let free = info.attribute_uint64("filesystem::free");
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(free);
    let gib = 1024.0_f64.powi(3);
    Some((
        used as f64 / total as f64,
        format!("{:.1} of {:.1} GiB", used as f64 / gib, total as f64 / gib),
    ))
}

fn text(path: &str) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Info {
    uptime: Option<String>,
    load: Option<String>,
    disk: Option<(f64, String)>,
}

fn row(name: &str) -> (GtkBox, Label) {
    let line = GtkBox::new(Orientation::Horizontal, 8);
    let name = label(name, "detail");
    name.set_hexpand(true);
    let value = label("—", "number");
    line.append(&name);
    line.append(&value);
    (line, value)
}

fn gauge(title: &str, name: &str) -> (GtkBox, Label, gtk::ProgressBar) {
    let body = GtkBox::new(Orientation::Vertical, 7);
    let head = GtkBox::new(Orientation::Horizontal, 8);
    let text = label(title, "gauge-title");
    text.set_hexpand(true);
    head.append(&text);
    let reading = label("—", "number");
    head.append(&reading);
    let progress = gtk::ProgressBar::new();
    progress.add_css_class("panel-bar");
    progress.add_css_class(name);
    body.append(&head);
    body.append(&progress);
    (body, reading, progress)
}

pub(super) fn monitor(activity: &crate::monitor::Activity) -> Monitor<Info> {
    let info = Monitor::new(|| async {
        gio::spawn_blocking(|| Info {
            uptime: format_uptime(&text("/proc/uptime")),
            load: format_load(&text("/proc/loadavg")),
            disk: disk_usage(),
        })
        .await
        .unwrap_or_default()
    });
    info.while_active(activity, 10);
    info
}

pub fn create(model: &Model) -> GtkBox {
    let body = card();
    body.add_css_class("system-card");
    body.set_spacing(13);
    let header = GtkBox::new(Orientation::Horizontal, 7);
    let name = section_title("System");
    name.set_hexpand(true);
    header.append(&name);
    let host = caption(&text("/proc/sys/kernel/hostname"), "hostname");
    host.set_hexpand(false);
    header.append(&icon("computer-symbolic", 14));
    header.append(&host);
    body.append(&header);
    body.append(&meters::create(&model.metrics));

    let (disk, disk_label, disk_bar) = gauge("Home disk", "disk");
    body.append(&disk);
    let (battery, battery_label, battery_bar) = gauge("Battery", "battery");
    let details = GtkBox::new(Orientation::Horizontal, 6);
    let status = caption("", "detail");
    let health = label("", "detail");
    details.append(&status);
    details.append(&health);
    battery.append(&details);
    body.append(&battery);
    battery.set_visible(false);
    model.battery.listen(move |reading| {
        battery.set_visible(reading.is_some());
        if let Some(b) = reading {
            battery_label.set_text(&format!("{}%", b.capacity));
            battery_bar.set_fraction(f64::from(b.capacity) / 100.);
            class(&battery_bar, "low", b.low());
            class(&battery_bar, "charging", b.state == State::Charging);
            status.set_text(&b.status());
            health.set_text(&b.health.map(|h| format!("Health {h}%")).unwrap_or_default());
            battery.set_tooltip_text(Some(&b.description()));
        }
    });
    body.append(&divider());
    let (uptime, uptime_label) = row("Uptime");
    let (load, load_label) = row("Load average");
    load.set_tooltip_text(Some("Average load over 1, 5 and 15 minutes"));
    body.append(&uptime);
    body.append(&load);

    let info = &model.panel.system;
    info.listen(move |info| {
        disk.set_visible(info.disk.is_some());
        if let Some((fraction, usage)) = &info.disk {
            disk_label.set_text(usage);
            disk_bar.set_fraction(*fraction);
            disk.set_tooltip_text(Some(&format!("{:.0}% used", fraction * 100.)));
            class(&disk_bar, "low", *fraction > 0.9);
        }
        uptime_label.set_text(info.uptime.as_deref().unwrap_or("—"));
        load_label.set_text(info.load.as_deref().unwrap_or("—"));
    });
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptime_is_readable_and_rejects_invalid_data() {
        assert_eq!(format_uptime("90061.00 0.00"), Some("1 d 1 h 1 min".into()));
        assert_eq!(format_uptime("bad"), None);
        assert_eq!(format_uptime("60.0"), Some("1 min".into()));
        assert_eq!(format_uptime("3660"), Some("1 h 1 min".into()));
        assert_eq!(format_uptime("-1.0"), None);
    }

    #[test]
    fn load_requires_three_numbers() {
        assert_eq!(
            format_load("0.12 1.23 4.56 1/2 3"),
            Some("0.12 / 1.23 / 4.56".into())
        );
        assert_eq!(format_load("0.12 bad"), None);
    }
}
