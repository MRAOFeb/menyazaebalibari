//! Share NetworkManager's cached scan. Only an explicit refresh requests a scan.
use crate::monitor::{Monitor, command};
use gtk4::{Align, Box as GtkBox, Button, Image, Label, Orientation, prelude::*};
use std::{cmp::Reverse, collections::HashMap};

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub in_use: bool,
    pub security: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wifi {
    pub enabled: bool,
    pub networks: Vec<Network>,
}

impl Wifi {
    pub fn connected(&self) -> Option<&Network> {
        self.networks.iter().find(|n| n.in_use)
    }
    pub fn status(&self) -> &str {
        if !self.enabled {
            "Off"
        } else {
            self.connected()
                .map(|n| n.ssid.as_str())
                .unwrap_or("Not connected")
        }
    }
    pub fn icon(&self) -> &'static str {
        if !self.enabled {
            "network-wireless-disabled-symbolic"
        } else {
            self.connected()
                .map(|n| signal_icon(n.signal))
                .unwrap_or("network-wireless-offline-symbolic")
        }
    }
}

pub fn signal_icon(s: u8) -> &'static str {
    match s {
        0..=24 => "network-wireless-signal-weak-symbolic",
        25..=49 => "network-wireless-signal-ok-symbolic",
        50..=74 => "network-wireless-signal-good-symbolic",
        _ => "network-wireless-signal-excellent-symbolic",
    }
}

fn parse_networks(text: &str) -> Vec<Network> {
    let mut seen: HashMap<&str, Network> = HashMap::new();
    for line in text.lines() {
        // SSID is the last field, with nmcli's escaping disabled. Preserve
        // colons, backslashes, spaces and quotes, including at both ends.
        let mut fields = line.splitn(4, ':');
        let in_use = fields.next() == Some("*");
        let Some(signal) = fields
            .next()
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| *v <= 100)
        else {
            continue;
        };
        let (Some(security), Some(ssid)) = (fields.next(), fields.next()) else {
            continue;
        };
        if ssid.is_empty() {
            continue;
        }
        // Use the connected BSSID's real signal, even if a different AP is closer.
        if seen
            .get(ssid)
            .is_some_and(|n| (n.in_use, n.signal) >= (in_use, signal))
        {
            continue;
        }
        seen.insert(
            ssid,
            Network {
                ssid: ssid.into(),
                signal,
                in_use,
                security: security.into(),
            },
        );
    }
    let mut networks: Vec<_> = seen.into_values().collect();
    networks.sort_by(|a, b| {
        (Reverse(a.in_use), Reverse(a.signal), &a.ssid).cmp(&(
            Reverse(b.in_use),
            Reverse(b.signal),
            &b.ssid,
        ))
    });
    networks
}

async fn read() -> Option<Wifi> {
    let enabled = match command(&["nmcli", "-t", "-f", "WIFI", "general"])
        .await?
        .trim()
    {
        "enabled" => true,
        "disabled" => false,
        _ => return None,
    };
    let networks = if enabled {
        parse_networks(
            &command(&[
                "nmcli",
                "-t",
                "-e",
                "no",
                "-f",
                "IN-USE,SIGNAL,SECURITY,SSID",
                "device",
                "wifi",
                "list",
                "--rescan",
                "no",
            ])
            .await?,
        )
    } else {
        vec![]
    };
    Some(Wifi { enabled, networks })
}

pub fn monitor() -> Monitor<Option<Wifi>> {
    let data = Monitor::new(read);
    data.watch_properties(
        "org.freedesktop.NetworkManager",
        &[
            "WirelessEnabled",
            "ActiveAccessPoint",
            "ActiveConnections",
            "State",
        ],
    );
    data.every(15);
    data
}

/// Keep nm-applet's own tray actions whenever it shows a Wi-Fi signal.
#[derive(Clone)]
pub struct WifiSlot {
    container: GtkBox,
    fallback: Button,
    button: Option<Button>,
}

impl WifiSlot {
    pub fn set_button(&mut self, button: Option<Button>) {
        if let Some(prev) = self.button.take() {
            self.container.remove(&prev);
        }
        self.fallback.set_visible(button.is_none());
        if let Some(btn) = &button {
            btn.set_halign(Align::Center);
            self.container.prepend(btn);
        }
        self.button = button;
    }
}

pub fn create(data: &Monitor<Option<Wifi>>) -> (GtkBox, WifiSlot) {
    let container = GtkBox::new(Orientation::Vertical, 1);
    container.add_css_class("wifi");
    let fallback = Button::new();
    fallback.set_action_name(Some("app.open-center"));
    fallback.set_tooltip_text(Some("Wi-Fi · Control center"));
    let icon = Image::from_icon_name("network-wireless-acquiring-symbolic");
    icon.set_pixel_size(17);
    icon.add_css_class("icon");
    fallback.set_child(Some(&icon));
    let value = Label::new(None);
    value.add_css_class("val");
    value.set_visible(false);
    container.append(&fallback);
    container.append(&value);
    let hint = fallback.clone();
    data.listen(move |wifi| {
        let current = wifi.as_ref().and_then(Wifi::connected);
        crate::util::status_icon(
            &icon,
            wifi.as_ref()
                .map_or("network-wireless-offline-symbolic", Wifi::icon),
        );
        value.set_visible(current.is_some());
        if let Some(n) = current {
            value.set_text(&format!("{}%", n.signal));
        }
        let status = wifi.as_ref().map_or("Unavailable", Wifi::status);
        hint.set_tooltip_text(Some(&format!("Wi-Fi · {status}\nControl center")));
    });
    let slot = WifiSlot {
        container: container.clone(),
        fallback,
        button: None,
    };
    (container, slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_ssids_and_the_actual_connected_signal() {
        let nets = parse_networks(
            " :99:WPA2:orbit\n :88:WPA2: cafe:lab\\' \n*:41:WPA2:orbit\n :90:WPA2:orbit\n :32::Guest",
        );
        assert_eq!(nets.len(), 3);
        assert_eq!(nets[0].ssid, "orbit");
        assert!(nets[0].in_use);
        assert_eq!(nets[0].signal, 41);
        assert_eq!(nets[1].ssid, " cafe:lab\\' ");
        assert_eq!(nets[2].security, "");
    }

    #[test]
    fn distinguish_radio_off_disconnected_and_empty_scans() {
        let mut state = Wifi {
            enabled: false,
            networks: parse_networks(" :91::\n :120::Bad\ngarbage"),
        };
        assert!(state.networks.is_empty());
        assert_eq!(state.status(), "Off");
        state.enabled = true;
        assert_eq!(state.status(), "Not connected");
        assert!(state.connected().is_none());
    }
}
