use gtk4::{Box as GtkBox, Label, Orientation, gio, glib, prelude::*};
use std::time::Duration;

const SYSTEMD: &str = "org.freedesktop.systemd1";
// driftwm-screen-record.service, started by DriftWM's screen-record.sh.
const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/driftwm_2dscreen_2drecord_2eservice";

async fn property(bus: &gio::DBusConnection, name: &str) -> Option<glib::Variant> {
    let (value,) = bus
        .call_future(
            Some(SYSTEMD),
            UNIT_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.freedesktop.systemd1.Unit", name).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            750,
        )
        .await
        .ok()?
        .get::<(glib::Variant,)>()?;
    Some(value)
}

async fn started_at(bus: &gio::DBusConnection) -> Option<u64> {
    let state = property(bus, "ActiveState").await?;
    if state.str()? != "active" {
        return None;
    }
    property(bus, "ActiveEnterTimestampMonotonic")
        .await?
        .get::<u64>()
        .filter(|&start| start != 0)
}

fn elapsed_label(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

pub fn create() -> GtkBox {
    let badge = GtkBox::new(Orientation::Vertical, 0);
    badge.add_css_class("recording");
    badge.set_tooltip_text(Some("Screen recording · elapsed time"));
    badge.set_visible(false);
    let dot = Label::new(Some("●"));
    dot.add_css_class("recording-dot");
    let timer = Label::new(None);
    badge.append(&dot);
    badge.append(&timer);

    let weak = badge.downgrade();
    super::run_while(
        |cfg| cfg.bar.enabled && cfg.bar.contains(crate::config::Module::Clock),
        move || {
            let weak = weak.clone();
            let timer = timer.clone();
            async move {
                let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
                    return;
                };
                loop {
                    let start = started_at(&bus).await;
                    let Some(badge) = weak.upgrade() else { break };
                    if let Some(start) = start {
                        let elapsed = (glib::monotonic_time() as u64).saturating_sub(start);
                        timer.set_text(&elapsed_label(elapsed / 1_000_000));
                    }
                    badge.set_visible(start.is_some());
                    drop(badge);
                    glib::timeout_future(Duration::from_secs(1)).await;
                }
            }
        },
    );
    badge
}

#[cfg(test)]
mod tests {
    use super::elapsed_label;

    #[test]
    fn elapsed_time_keeps_counting_past_one_hour() {
        assert_eq!(elapsed_label(0), "00:00");
        assert_eq!(elapsed_label(65), "01:05");
        assert_eq!(elapsed_label(3_605), "60:05");
    }
}
