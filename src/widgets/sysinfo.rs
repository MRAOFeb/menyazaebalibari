//! One CPU/RAM sample for both surfaces. Keep one minute of real readings.
use gtk4::{self as gtk, Box as GtkBox, DrawingArea, Label, Orientation, cairo, gio, prelude::*};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc, time::Instant};

use crate::{monitor::Monitor, util::class};

const INTERVAL: u32 = 2;
const POINTS: usize = 60 / INTERVAL as usize + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}

impl Memory {
    pub fn percent(self) -> u8 {
        (100. * self.used as f64 / self.total as f64).round() as u8
    }
    pub fn description(self) -> String {
        let gib = 1024. * 1024.;
        format!(
            "{:.1} of {:.1} GiB",
            self.used as f64 / gib,
            self.total as f64 / gib
        )
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Metrics {
    pub cpu: Option<u8>,
    pub memory: Option<Memory>,
    pub degrees: Option<i32>,
    cpu_history: Vec<u8>,
    ram_history: Vec<u8>,
}

fn cpu_sample(stat: &str) -> Option<(u64, u64)> {
    // guest and guest_nice are already included in user and nice.
    let mut fields = stat.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let values: Vec<u64> = fields
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let idle = values
        .get(3)?
        .checked_add(values.get(4).copied().unwrap_or(0))?;
    Some((values.into_iter().try_fold(0u64, u64::checked_add)?, idle))
}

fn cpu_usage(prev: (u64, u64), cur: (u64, u64)) -> Option<u8> {
    let delta = cur.0.checked_sub(prev.0)?;
    let idle = cur.1.saturating_sub(prev.1);
    (delta != 0).then(|| (delta.saturating_sub(idle) as f64 * 100. / delta as f64).round() as u8)
}

fn memory_sample(info: &str) -> Option<Memory> {
    let read = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    let total = read("MemTotal:")?;
    let used = total.checked_sub(read("MemAvailable:")?)?;
    (total != 0).then_some(Memory { used, total })
}

fn thermal_sensor() -> Option<PathBuf> {
    for entry in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let dir = entry.path();
        let name = fs::read_to_string(dir.join("name")).unwrap_or_default();
        if matches!(name.trim(), "coretemp" | "k10temp" | "zenpower") {
            let file = dir.join("temp1_input");
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

fn push(line: &mut Vec<u8>, value: Option<u8>) {
    if let Some(v) = value {
        if line.len() == POINTS {
            line.remove(0);
        }
        line.push(v);
    } else {
        line.clear();
    }
}

pub fn monitor() -> Monitor<Metrics> {
    let sensor = thermal_sensor();
    let initial = fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| cpu_sample(&s));
    let history = Rc::new(RefCell::new((initial, Instant::now(), Metrics::default())));
    let data = Monitor::new(move || {
        let sensor = sensor.clone();
        let history = history.clone();
        async move {
            let (cpu, memory, degrees) = gio::spawn_blocking(move || {
                let cpu = fs::read_to_string("/proc/stat")
                    .ok()
                    .and_then(|s| cpu_sample(&s));
                let ram = fs::read_to_string("/proc/meminfo")
                    .ok()
                    .and_then(|s| memory_sample(&s));
                let degrees = sensor
                    .and_then(|path| fs::read_to_string(path).ok())
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .filter(|v| (0..=150_000).contains(v))
                    .map(|v| (v + 500) / 1000);
                (cpu, ram, degrees)
            })
            .await
            .unwrap_or_default();
            let mut history = history.borrow_mut();
            let (prev, when, data) = &mut *history;
            if when.elapsed().as_secs() > u64::from(INTERVAL) * 3 {
                data.cpu_history.clear();
                data.ram_history.clear();
                *prev = None;
            }
            data.cpu = prev.zip(cpu).and_then(|(p, c)| cpu_usage(p, c));
            data.memory = memory;
            data.degrees = degrees;
            push(&mut data.cpu_history, data.cpu);
            push(&mut data.ram_history, memory.map(Memory::percent));
            *prev = cpu;
            *when = Instant::now();
            data.clone()
        }
    });
    // A short first interval gives a useful delta on startup, not a fake 0%.
    let first = data.clone();
    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(180), move || {
        first.every(INTERVAL)
    });
    data
}

#[derive(Clone, Copy, PartialEq)]
pub enum Meter {
    Cpu,
    Ram,
}

impl Meter {
    pub fn name(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
        }
    }

    pub fn value(self, m: &Metrics) -> Option<u8> {
        match self {
            Self::Cpu => m.cpu,
            Self::Ram => m.memory.map(Memory::percent),
        }
    }

    pub fn detail(self, m: &Metrics) -> Option<String> {
        match self {
            Self::Cpu => m.degrees.map(|d| format!("{d} °C")),
            Self::Ram => m.memory.map(Memory::description),
        }
    }

    pub fn chart(self, data: &Monitor<Metrics>, height: i32) -> DrawingArea {
        let area = DrawingArea::builder()
            .content_height(height)
            .hexpand(true)
            .build();
        let line = Rc::new(RefCell::new(Vec::new()));
        let values = line.clone();
        let weak = area.downgrade();
        data.listen(move |sample| {
            let Some(area) = weak.upgrade() else { return };
            values.replace(match self {
                Self::Cpu => sample.cpu_history.clone(),
                Self::Ram => sample.ram_history.clone(),
            });
            area.queue_draw();
        });
        area.set_draw_func(move |_, cr, w, h| {
            let (w, h) = (f64::from(w), f64::from(h));
            let line = line.borrow();
            if line.is_empty() || w < 4. || h < 4. {
                return;
            }
            let (r, g, b) = if self == Self::Cpu {
                (0.96, 0.76, 0.32)
            } else {
                (0.55, 0.8, 0.70)
            };
            let [r, g, b] = crate::theme::tint(r, g, b);
            let large = h >= 24.;
            let pad = if large { 3. } else { 1. };
            let step = (w - 2. * pad) / (POINTS - 1) as f64;
            let start = w - pad - (line.len() - 1) as f64 * step;
            let y = |v: u8| pad + (h - 2. * pad) * (1. - f64::from(v) / 100.);
            if large {
                cr.set_source_rgba(r, g, b, 0.10);
                cr.set_line_width(1.);
                for value in [25, 50, 75] {
                    let gy = y(value).floor() + 0.5;
                    cr.move_to(0., gy);
                    cr.line_to(w, gy);
                }
                let _ = cr.stroke();
            }
            cr.move_to(start, y(line[0]));
            for (i, &v) in line.iter().enumerate().skip(1) {
                cr.line_to(start + i as f64 * step, y(v));
            }
            let path = cr.copy_path();
            cr.line_to(w - pad, h);
            cr.line_to(start, h);
            cr.close_path();
            let gradient = cairo::LinearGradient::new(0., 0., 0., h);
            gradient.add_color_stop_rgba(0., r, g, b, 0.34);
            gradient.add_color_stop_rgba(1., r, g, b, 0.02);
            let _ = cr.set_source(&gradient);
            let _ = cr.fill();
            cr.set_source_rgb(r, g, b);
            cr.set_line_join(cairo::LineJoin::Round);
            cr.set_line_width(if large { 1.7 } else { 1.1 });
            if let Ok(path) = path {
                cr.append_path(&path);
            }
            let _ = cr.stroke();
            cr.arc(
                w - pad,
                y(*line.last().unwrap()),
                pad * 0.85,
                0.,
                std::f64::consts::TAU,
            );
            let _ = cr.fill();
        });
        area
    }
}

pub fn create(data: &Monitor<Metrics>) -> gtk::Button {
    let container = GtkBox::new(Orientation::Vertical, 9);
    let button = gtk::Button::new();
    button.add_css_class("sysinfo");
    button.set_action_name(Some("app.open-center"));
    button.set_child(Some(&container));
    for meter in [Meter::Cpu, Meter::Ram] {
        let group = GtkBox::new(Orientation::Vertical, 1);
        group.add_css_class("meter");
        let label = Label::new(Some(meter.name()));
        label.add_css_class("meter-name");
        let value = Label::new(Some("—"));
        value.add_css_class("val");
        group.append(&label);
        group.append(&value);
        group.append(&meter.chart(data, 11));
        container.append(&group);
        data.listen(move |sample| {
            let percent = meter.value(sample);
            value.set_text(&format_percent(percent));
            class(&value, "high", percent.is_some_and(|v| v >= 90));
        });
    }
    let weak = button.downgrade();
    data.listen(move |sample| {
        if let Some(button) = weak.upgrade() {
            let row = |meter: Meter| {
                let extra = meter
                    .detail(sample)
                    .map(|d| format!(" · {d}"))
                    .unwrap_or_default();
                format!(
                    "{}  {}{extra}",
                    meter.name(),
                    format_percent(meter.value(sample))
                )
            };
            button.set_tooltip_text(Some(&format!(
                "{}\n{}\nLast minute · Control center",
                row(Meter::Cpu),
                row(Meter::Ram)
            )));
        }
    });
    button
}

pub fn format_percent(value: Option<u8>) -> String {
    value.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_cpu_is_one_hundred_and_guest_time_is_not_counted_twice() {
        assert_eq!(
            cpu_sample("cpu  4 1 6 7 3 2 1 4 4 1\ncpu0 0"),
            Some((28, 10))
        );
        assert_eq!(cpu_usage((50, 20), (100, 20)), Some(100));
        assert_eq!(cpu_usage((50, 20), (100, 70)), Some(0));
        assert_eq!(format_percent(Some(100)), "100%");
    }

    #[test]
    fn counter_reset_and_bad_readings_are_safe() {
        assert_eq!(cpu_sample("cpu 0 nope 0 0"), None);
        assert_eq!(cpu_usage((10, 3), (11, 5)), Some(0));
        assert_eq!(cpu_usage((10, 3), (0, 0)), None);
        assert_eq!(cpu_usage((10, 3), (10, 3)), None);
        assert_eq!(format_percent(None), "—");
    }

    #[test]
    fn ram_needs_both_fields_from_the_same_sample() {
        let info = "MemTotal: 4194304 kB\nMemFree: 99 kB\nMemAvailable: 1048576 kB\n";
        let mem = memory_sample(info).unwrap();
        assert_eq!(mem.percent(), 75);
        assert_eq!(mem.description(), "3.0 of 4.0 GiB");
        assert_eq!(memory_sample("MemTotal: 32 kB"), None);
        assert_eq!(memory_sample("MemTotal: 0\nMemAvailable: 0"), None);
    }

    #[test]
    fn history_has_a_fixed_horizon_and_no_fictional_samples() {
        let mut history = vec![];
        for i in 0..100 {
            push(&mut history, Some(i));
        }
        assert_eq!(history.len(), POINTS);
        assert_eq!(history[0], 69);
        push(&mut history, None);
        assert!(history.is_empty());
    }
}
