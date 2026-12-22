//! One sysfs snapshot for the icon, health and remaining time.
use crate::{monitor::Monitor, util::class};
use gtk4::{self as gtk, Box as GtkBox, Orientation, gio, prelude::*};
use std::{fs, path::Path};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Charging,
    Discharging,
    Full,
    Plugged,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    pub capacity: u8,
    pub state: State,
    pub health: Option<u8>,
    pub minutes: Option<u32>,
    pub cycles: Option<u32>,
}

impl Battery {
    fn parse(text: &str) -> Option<Self> {
        let get = |key| {
            text.lines().find_map(|line| {
                let (k, v) = line.strip_prefix("POWER_SUPPLY_")?.split_once('=')?;
                (k == key).then_some(v)
            })
        };
        if get("TYPE") != Some("Battery")
            || get("PRESENT") == Some("0")
            || get("SCOPE") == Some("Device")
        {
            return None;
        }
        let capacity = get("CAPACITY")?.parse::<u8>().ok().filter(|c| *c <= 100)?;
        let state = match get("STATUS") {
            Some("Charging") => State::Charging,
            Some("Discharging") => State::Discharging,
            Some("Full") => State::Full,
            Some("Not charging") => State::Plugged,
            _ => State::Unknown,
        };
        let number = |key| get(key)?.parse::<u64>().ok().map(|n| n as f64);
        // Only divide compatible units (µWh/µW or µAh/µA).
        let (now, full, design, rate) = if get("ENERGY_FULL").is_some() {
            (
                "ENERGY_NOW",
                "ENERGY_FULL",
                "ENERGY_FULL_DESIGN",
                "POWER_NOW",
            )
        } else {
            (
                "CHARGE_NOW",
                "CHARGE_FULL",
                "CHARGE_FULL_DESIGN",
                "CURRENT_NOW",
            )
        };
        let health = number(full)
            .zip(number(design))
            .filter(|&(f, d)| f > 0. && d > 0.)
            .map(|(f, d)| (100. * f / d).round().min(100.) as u8);
        let remaining = match state {
            State::Discharging => number(now),
            State::Charging => number(full).zip(number(now)).map(|(f, n)| f - n),
            _ => None,
        };
        let minutes = remaining
            .zip(number(rate))
            .filter(|&(n, r)| n > 0. && r > 0.)
            .map(|(n, r)| (60. * n / r).round() as u32)
            .filter(|m| (1..=2880).contains(m));
        Some(Self {
            capacity,
            state,
            health,
            minutes,
            cycles: get("CYCLE_COUNT").and_then(|c| c.parse().ok()),
        })
    }

    pub fn status(self) -> String {
        let state = match self.state {
            State::Charging => "Charging",
            State::Discharging => "On battery",
            State::Full => "Fully charged",
            State::Plugged => "Plugged in",
            State::Unknown => "Battery",
        };
        if let Some(m) = self.minutes {
            let time = if m >= 60 {
                format!("{} h {:02} min", m / 60, m % 60)
            } else {
                format!("{m} min")
            };
            let target = if self.state == State::Charging {
                "Until full"
            } else {
                "Remaining"
            };
            format!("{target} · {time}")
        } else {
            state.into()
        }
    }

    pub fn description(self) -> String {
        let mut text = format!("{}% · {}", self.capacity, self.status());
        if let Some(health) = self.health {
            text.push_str(&format!("\nBattery health: {health}%"));
        }
        if let Some(cycles) = self.cycles {
            text.push_str(&format!("\nCharge cycles: {cycles}"));
        }
        text
    }

    pub fn low(self) -> bool {
        self.capacity < 20 && matches!(self.state, State::Discharging | State::Unknown)
    }

    pub fn icon(self) -> String {
        let level = if self.capacity == 100 {
            100
        } else {
            (self.capacity / 10 * 10).max(10)
        };
        let suffix = match self.state {
            State::Plugged | State::Full | State::Charging if level == 100 => "-charged",
            State::Charging => "-charging",
            State::Plugged => "-plugged-in",
            _ => "",
        };
        format!("battery-level-{level}{suffix}-symbolic")
    }
}

fn read() -> Option<Battery> {
    let entries = fs::read_dir(Path::new("/sys/class/power_supply")).ok()?;
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort_by_key(|p| {
        !p.file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"BAT"))
    });
    paths
        .iter()
        .find_map(|p| Battery::parse(&fs::read_to_string(p.join("uevent")).ok()?))
}

pub fn monitor() -> Monitor<Option<Battery>> {
    let monitor = Monitor::new(|| async { gio::spawn_blocking(read).await.ok().flatten() });
    monitor.every(10);
    monitor
}

pub fn create(data: &Monitor<Option<Battery>>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("battery");
    button.set_action_name(Some("app.open-center"));
    button.set_visible(false);
    let body = GtkBox::new(Orientation::Vertical, 2);
    let icon = gtk::Image::new();
    icon.set_pixel_size(17);
    icon.add_css_class("icon");
    let value = gtk::Label::new(None);
    value.add_css_class("val");
    body.append(&icon);
    body.append(&value);
    button.set_child(Some(&body));
    let btn = button.clone();
    data.listen(move |battery| {
        btn.set_visible(battery.is_some());
        let Some(b) = battery else { return };
        class(&btn, "charging", b.state == State::Charging);
        class(&btn, "low", b.low());
        value.set_text(&format!("{}%", b.capacity));
        crate::util::status_icon(&icon, &b.icon());
        btn.set_tooltip_text(Some(&b.description()));
    });
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(status: &str, other: &str) -> Battery {
        Battery::parse(&format!("POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_CAPACITY=19\nPOWER_SUPPLY_STATUS={status}\n{other}")).unwrap()
    }

    #[test]
    fn charging_uses_remaining_energy_and_discharge_uses_stored_energy() {
        let text = "POWER_SUPPLY_ENERGY_FULL_DESIGN=500\nPOWER_SUPPLY_ENERGY_FULL=450\nPOWER_SUPPLY_ENERGY_NOW=90\nPOWER_SUPPLY_POWER_NOW=180";
        let b = sample("Charging", text);
        assert_eq!(b.health, Some(90));
        assert_eq!(b.minutes, Some(120));
        assert!(!b.low());
        let b = sample("Discharging", text);
        assert_eq!(b.minutes, Some(30));
        assert!(b.low());
    }

    #[test]
    fn only_matching_charge_units_and_positive_rates() {
        assert_eq!(
            sample(
                "Discharging",
                "POWER_SUPPLY_CHARGE_NOW=100\nPOWER_SUPPLY_CURRENT_NOW=200"
            )
            .minutes,
            Some(30)
        );
        assert!(
            sample(
                "Discharging",
                "POWER_SUPPLY_CHARGE_NOW=100\nPOWER_SUPPLY_POWER_NOW=200"
            )
            .minutes
            .is_none()
        );
        assert_eq!(sample("Charging", "POWER_SUPPLY_POWER_NOW=0").minutes, None);
        assert_eq!(sample("Not charging", "").status(), "Plugged in");
        assert_eq!(
            Battery::parse("POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_CAPACITY=120"),
            None
        );
    }

    #[test]
    fn charging_at_one_hundred_uses_the_full_battery_icon() {
        let mut b = sample("Charging", "");
        b.capacity = 100;
        assert_eq!(b.icon(), "battery-level-100-charged-symbolic");
        b.capacity = 99;
        assert_eq!(b.icon(), "battery-level-90-charging-symbolic");
    }
}
