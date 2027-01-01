pub mod battery;
pub mod bluetooth;
pub mod clock;
pub mod levels;
pub mod osd;
pub mod panel;
pub mod recording;
pub mod sysinfo;
pub mod tray;
pub mod wifi;
pub mod workspaces;

use crate::{
    config::{self, Config},
    monitor::Monitor,
};
use gtk4::glib;
use std::{cell::RefCell, future::Future};

/// Keep one task across unrelated previews. Disabling a surface drops its
/// subscription immediately, including while waiting for an external event.
fn run_while<F: Future<Output = ()> + 'static>(
    enabled: fn(&Config) -> bool,
    start: impl Fn() -> F + 'static,
) {
    let task = RefCell::new(None::<glib::JoinHandle<()>>);
    config::listen(move |cfg| {
        if enabled(cfg) {
            if task.borrow().is_none() {
                task.replace(Some(glib::spawn_future_local(start())));
            }
        } else if let Some(handle) = task.take() {
            handle.abort();
        }
    });
}

#[derive(Clone)]
pub struct Model {
    pub clock: Monitor<clock::Minute>,
    pub metrics: Monitor<sysinfo::Metrics>,
    pub battery: Monitor<Option<battery::Battery>>,
    pub wifi: Monitor<Option<wifi::Wifi>>,
    pub bluetooth: Monitor<Option<bluetooth::Bluetooth>>,
    pub levels: levels::Levels,
    pub panel: panel::Sources,
}

impl Model {
    pub fn new(activity: crate::monitor::Activity) -> Self {
        let levels = levels::Levels::new();
        let model = Self {
            clock: clock::monitor(),
            metrics: sysinfo::monitor(),
            battery: battery::monitor(),
            wifi: wifi::monitor(),
            bluetooth: bluetooth::monitor(),
            panel: panel::Sources::new(&levels, activity),
            levels,
        };
        let monitors = model.clone();
        config::listen(move |cfg| {
            let active = cfg.bar.enabled || cfg.center.enabled;
            monitors.clock.set_enabled(active);
            monitors.metrics.set_enabled(active);
            monitors.battery.set_enabled(active);
            monitors.wifi.set_enabled(active);
            monitors.bluetooth.set_enabled(active);
        });
        model
    }
}
