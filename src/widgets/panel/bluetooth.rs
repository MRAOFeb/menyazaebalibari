use super::{
    label,
    quick::{NetworkMenu, item},
};
use crate::{
    monitor::{Monitor, command_timeout},
    widgets::bluetooth::{Bluetooth, set_power},
};
use gtk4::{MenuButton, prelude::*};

pub fn create(data: &Monitor<Option<Bluetooth>>) -> MenuButton {
    let menu = NetworkMenu::new("Bluetooth");
    let button = menu.button.clone();
    let state = data.weak();
    let feedback = menu.feedback.clone();
    menu.power.connect_clicked(move |_| {
        let Some(data) = state() else { return };
        let Some(bt) = data.current().flatten() else {
            return;
        };
        feedback.run(
            "Switching Bluetooth…",
            "Could not toggle Bluetooth",
            async move {
                let ok = set_power(!bt.powered).await;
                data.refresh();
                ok
            },
        );
    });
    let refresh = data.refresher();
    menu.refresh.connect_clicked(move |_| refresh());
    let refresh = data.refresher();
    button.popover().unwrap().connect_map(move |_| refresh());
    let refresh = data.refresher();
    data.listen(move |state| {
        let Some(bt) = state else {
            menu.update("bluetooth-disabled-symbolic", "Unavailable", None, false);
            return;
        };
        menu.update(bt.icon(), &bt.status(), Some(bt.powered), bt.connected());
        if bt.devices.is_empty() {
            menu.list.append(&label(
                if bt.powered {
                    "No known devices"
                } else {
                    "Bluetooth is off"
                },
                "detail",
            ));
        }
        for device in &bt.devices {
            let row = item(
                &device.name,
                "bluetooth-active-symbolic",
                "",
                device.connected,
            );
            let (hint, action, status) = if device.connected {
                ("Disconnect", "disconnect", "Disconnecting…")
            } else {
                ("Connect", "connect", "Connecting…")
            };
            row.set_tooltip_text(Some(&format!("{hint} · {}\n{}", device.name, device.addr)));
            let addr = device.addr.clone();
            let refresh = refresh.clone();
            let feedback = menu.feedback.clone();
            row.connect_clicked(move |_| {
                let addr = addr.clone();
                let refresh = refresh.clone();
                feedback.run(
                    status,
                    "Could not change the connection. Check that the device is available.",
                    async move {
                        let ok = command_timeout(&["bluetoothctl", action, &addr], 18)
                            .await
                            .is_some();
                        refresh();
                        ok
                    },
                );
            });
            menu.list.append(&row);
        }
    });
    button
}
