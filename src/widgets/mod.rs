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

use crate::monitor::Monitor;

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
    pub fn new() -> Self {
        let levels = levels::Levels::new();
        Self {
            clock: clock::monitor(),
            metrics: sysinfo::monitor(),
            battery: battery::monitor(),
            wifi: wifi::monitor(),
            bluetooth: bluetooth::monitor(),
            panel: panel::Sources::new(&levels),
            levels,
        }
    }
}
