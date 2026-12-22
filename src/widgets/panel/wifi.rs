use super::{
    label,
    quick::{NetworkMenu, item},
};
use crate::{
    monitor::{Monitor, command_timeout},
    widgets::wifi::{Wifi, signal_icon},
};
use gtk4::{MenuButton, prelude::*};

pub fn create(data: &Monitor<Option<Wifi>>) -> MenuButton {
    let menu = NetworkMenu::new("Wi-Fi");
    let button = menu.button.clone();
    let state = data.weak();
    let feedback = menu.feedback.clone();
    menu.power.connect_clicked(move |_| {
        let Some(data) = state() else { return };
        let Some(wifi) = data.current().flatten() else {
            return;
        };
        feedback.run("Switching Wi-Fi…", "Could not toggle Wi-Fi", async move {
            let mode = if wifi.enabled { "off" } else { "on" };
            let ok = command_timeout(&["nmcli", "radio", "wifi", mode], 8)
                .await
                .is_some();
            data.refresh();
            ok
        });
    });
    let refresh = data.refresher();
    let feedback = menu.feedback.clone();
    menu.refresh.connect_clicked(move |_| {
        let refresh = refresh.clone();
        feedback.run(
            "Scanning for networks…",
            "Could not refresh networks",
            async move {
                let ok = command_timeout(&["nmcli", "device", "wifi", "rescan"], 10)
                    .await
                    .is_some();
                if ok {
                    gtk4::glib::timeout_future(std::time::Duration::from_millis(1200)).await;
                }
                refresh();
                ok
            },
        );
    });
    let refresh = data.refresher();
    button.popover().unwrap().connect_map(move |_| refresh());
    let refresh = data.refresher();
    data.listen(move |state| {
        let Some(wifi) = state else {
            menu.update(
                "network-wireless-offline-symbolic",
                "Unavailable",
                None,
                false,
            );
            return;
        };
        menu.update(
            wifi.icon(),
            wifi.status(),
            Some(wifi.enabled),
            wifi.connected().is_some(),
        );
        if wifi.networks.is_empty() {
            menu.list.append(&label(
                if wifi.enabled {
                    "No networks found"
                } else {
                    "Wi-Fi is off"
                },
                "detail",
            ));
        }
        for n in &wifi.networks {
            let row = item(
                &n.ssid,
                signal_icon(n.signal),
                &format!("{}%", n.signal),
                n.in_use,
            );
            let security = if matches!(n.security.as_str(), "" | "--") {
                "Open network"
            } else {
                &n.security
            };
            row.set_tooltip_text(Some(&format!("{} · {security}", n.ssid)));
            if !n.in_use {
                let name = n.ssid.clone();
                let refresh = refresh.clone();
                let feedback = menu.feedback.clone();
                row.connect_clicked(move |_| {
                    let name = name.clone();
                    let refresh = refresh.clone();
                    feedback.run(
                        "Connecting…",
                        "Connection failed. Check your password or network profile in NetworkManager.",
                        async move {
                            let ok = command_timeout(
                                &["nmcli", "--wait", "16", "device", "wifi", "connect", &name],
                                18,
                            )
                            .await
                            .is_some();
                            refresh();
                            ok
                        },
                    );
                });
            } else {
                row.set_can_target(false);
                row.set_focusable(false);
            }
            menu.list.append(&row);
        }
    });
    button
}
