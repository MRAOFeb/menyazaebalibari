//! Read connected devices in one request, regardless of paired device count.
use crate::{
    monitor::{Monitor, command, command_timeout},
    util::class,
};
use gtk4::{self as gtk, glib, prelude::*};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub addr: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bluetooth {
    pub powered: bool,
    pub devices: Vec<Device>,
}

impl Bluetooth {
    pub fn connected(&self) -> bool {
        self.devices.iter().any(|d| d.connected)
    }
    pub fn status(&self) -> String {
        if !self.powered {
            return "Off".into();
        }
        let names: Vec<_> = self
            .devices
            .iter()
            .filter(|d| d.connected)
            .map(|d| d.name.as_str())
            .collect();
        if names.is_empty() {
            "Not connected".into()
        } else {
            names.join(", ")
        }
    }
    pub fn icon(&self) -> &'static str {
        if !self.powered {
            "bluetooth-disabled-symbolic"
        } else if self.connected() {
            "bluetooth-active-symbolic"
        } else {
            "bluetooth-disconnected-symbolic"
        }
    }
}

fn devices(all: &str, connected: &str) -> Vec<Device> {
    let mut items = Vec::<Device>::new();
    for (text, active) in [(connected, true), (all, false)] {
        for line in text.lines() {
            let Some((addr, name)) = line.strip_prefix("Device ").and_then(|s| s.split_once(' '))
            else {
                continue;
            };
            if addr.len() != 17
                || !addr
                    .split(':')
                    .all(|v| v.len() == 2 && u8::from_str_radix(v, 16).is_ok())
                || items.iter().any(|item| item.addr == addr)
            {
                continue;
            }
            items.push(Device {
                addr: addr.into(),
                name: name.into(),
                connected: active,
            });
        }
    }
    items.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.cmp(&b.name)));
    items
}

async fn read() -> Option<Bluetooth> {
    let controller = command(&["bluetoothctl", "show"]).await?;
    let powered = match controller
        .lines()
        .find_map(|s| s.trim().strip_prefix("Powered: "))?
    {
        "yes" => true,
        "no" => false,
        _ => return None,
    };
    let devices = if powered {
        let connected = command(&["bluetoothctl", "devices", "Connected"]).await?;
        let all = command(&["bluetoothctl", "devices"])
            .await
            .unwrap_or_default();
        devices(&all, &connected)
    } else {
        vec![]
    };
    Some(Bluetooth { powered, devices })
}

pub fn monitor() -> Monitor<Option<Bluetooth>> {
    let data = Monitor::new(read);
    data.watch_properties("org.bluez", &["Connected", "Powered", "Paired", "Alias"]);
    data.every(45);
    data
}

pub async fn set_power(on: bool) -> bool {
    command_timeout(&["bluetoothctl", "power", if on { "on" } else { "off" }], 8)
        .await
        .is_some()
}

pub fn create(data: &Monitor<Option<Bluetooth>>) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_sensitive(false);
    button.add_css_class("bluetooth");
    let icon = gtk::Image::from_icon_name("bluetooth-disabled-symbolic");
    icon.set_pixel_size(17);
    icon.add_css_class("icon");
    button.set_child(Some(&icon));
    let btn = button.downgrade();
    data.listen(move |state| {
        let Some(btn) = btn.upgrade() else { return };
        btn.set_sensitive(state.is_some());
        let Some(bt) = state else {
            btn.set_tooltip_text(Some("Bluetooth unavailable"));
            class(&btn, "on", false);
            class(&btn, "connected", false);
            crate::util::status_icon(&icon, "bluetooth-disabled-symbolic");
            return;
        };
        class(&btn, "on", bt.powered);
        class(&btn, "connected", bt.connected());
        crate::util::status_icon(&icon, bt.icon());
        let action = if bt.powered { "Turn off" } else { "Turn on" };
        btn.set_tooltip_text(Some(&format!(
            "Bluetooth · {}\n{action} Bluetooth",
            bt.status()
        )));
    });
    let data = data.clone();
    button.connect_clicked(move |btn| {
        let Some(bt) = data.current().flatten() else {
            return;
        };
        btn.set_sensitive(false);
        let btn = btn.clone();
        let data = data.clone();
        glib::spawn_future_local(async move {
            if !set_power(!bt.powered).await {
                btn.set_tooltip_text(Some("Could not toggle Bluetooth"));
            }
            btn.set_sensitive(true);
            data.refresh();
        });
    });
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_devices_rank_first_without_duplicates_or_address_confusion() {
        let a = "Device 11:22:33:44:55:66 Music head set";
        let b = "Device 11:22:33:44:55:67 Mouse";
        let list = devices(&format!("{b}\n{a}\nDevice invalid Foo"), a);
        assert_eq!(list.len(), 2);
        assert!(list[0].connected);
        assert!(!list[1].connected);
        assert_eq!(list[0].name, "Music head set");
    }
}
