//! PipeWire-Pulse output and input selectors. Never offer a monitor as a mic.
use super::{
    caption, icon, label,
    quick::{Feedback, item, scroll_list},
};
use crate::{
    monitor::{Monitor, command},
    widgets::levels::{Kind, Level},
};
use gtk4::{self as gtk, Box as GtkBox, Orientation, prelude::*};

#[derive(Clone, Copy, PartialEq)]
enum Port {
    Output,
    Input,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Devices {
    selected: String,
    devices: Vec<(String, String)>,
}

fn parse(port: Port, selected: String, raw: &str) -> Option<Devices> {
    let data: serde_json::Value = serde_json::from_str(raw).ok()?;
    let devices = data
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let id = entry.get("name")?.as_str()?;
            if port == Port::Input
                && (id.ends_with(".monitor")
                    || entry["device.class"] == "monitor"
                    || entry["properties"]["device.class"] == "monitor")
            {
                return None;
            }
            let title = entry["description"]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or(id);
            Some((id.to_owned(), title.to_owned()))
        })
        .collect();
    Some(Devices { selected, devices })
}

fn short_name(description: &str) -> &str {
    let text = description
        .split_once(" cAVS ")
        .map_or(description, |(_, tail)| tail);
    match text {
        "Speaker" => "Built-in speakers",
        "Stereo Microphone" => "Stereo microphone",
        "Digital Microphone" => "Digital microphone",
        _ => text.strip_suffix(" Output (Stereo)").unwrap_or(text),
    }
}

impl Port {
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Output => ("get-default-sink", "set-default-sink", "sinks"),
            Self::Input => ("get-default-source", "set-default-source", "sources"),
        }
    }
    async fn read(self) -> Option<Devices> {
        let (get, _, list) = self.info();
        let selected = command(&["pactl", get]).await?;
        let raw = command(&["pactl", "-f", "json", "list", list]).await?;
        parse(self, selected, &raw)
    }
}

pub(super) fn monitor(
    level: &Level,
    activity: &crate::monitor::Activity,
) -> Monitor<Option<Devices>> {
    let port = match level.kind {
        Kind::Speaker => Port::Output,
        Kind::Microphone => Port::Input,
        Kind::Brightness => unreachable!(),
    };
    let data = Monitor::new(move || port.read());
    data.while_active(activity, 30);
    // The existing PulseAudio subscription also sees hotplug and default
    // device changes. Do not enumerate ports on every volume key press.
    let visible = activity.check();
    let devices = data.weak();
    level.on_routes_changed(move || {
        if visible()
            && let Some(devices) = devices()
        {
            devices.soon();
        }
    });
    data
}

pub(super) fn create(level: &Level, data: &Monitor<Option<Devices>>) -> gtk::MenuButton {
    let (port, title, image) = match level.kind {
        Kind::Speaker => (Port::Output, "Output", "audio-speakers-symbolic"),
        Kind::Microphone => (Port::Input, "Input", "audio-input-microphone-symbolic"),
        Kind::Brightness => unreachable!(),
    };
    let menu = gtk::MenuButton::new();
    menu.add_css_class("port");
    let header = GtkBox::new(Orientation::Horizontal, 8);
    let name = label(title, "detail");
    name.set_width_chars(6);
    let selected = caption("…", "port-value");
    header.append(&name);
    header.append(&selected);
    header.append(&icon("pan-down-symbolic", 12));
    menu.set_child(Some(&header));
    menu.set_sensitive(false);
    let pop = gtk::Popover::new();
    pop.set_has_arrow(false);
    pop.add_css_class("bar-popover");
    let body = GtkBox::new(Orientation::Vertical, 6);
    body.set_width_request(298);
    let list = GtkBox::new(Orientation::Vertical, 3);
    let feedback = Feedback::new(&list);
    body.append(&scroll_list(&list));
    body.append(feedback.note());
    pop.set_child(Some(&body));
    menu.set_popover(Some(&pop));
    let refresh = data.refresher();
    pop.connect_map(move |_| refresh());
    let refresh = data.refresher();
    let weak = menu.downgrade();
    let pop = pop.downgrade();
    let level = level.clone();
    data.listen(move |state| {
        let Some(menu) = weak.upgrade() else { return };
        let current = state
            .as_ref()
            .and_then(|s| s.devices.iter().find(|(id, _)| id == &s.selected))
            .map(|(_, name)| name.as_str())
            .unwrap_or("Unavailable");
        selected.set_text(short_name(current));
        menu.set_tooltip_text(Some(current));
        menu.set_sensitive(state.as_ref().is_some_and(|s| !s.devices.is_empty()));
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let Some(devices) = state else { return };
        for (id, name) in &devices.devices {
            let active = id == &devices.selected;
            let btn = item(short_name(name), image, "", active);
            btn.set_tooltip_text(Some(name));
            let id = id.clone();
            let pop = pop.clone();
            let refresh = refresh.clone();
            let level = level.clone();
            let feedback = feedback.clone();
            btn.connect_clicked(move |_| {
                let Some(pop) = pop.upgrade() else { return };
                if active {
                    pop.popdown();
                    return;
                }
                let id = id.clone();
                let level = level.clone();
                let refresh = refresh.clone();
                feedback.run("Switching…", "Could not select the device", async move {
                    let ok = command(&["pactl", port.info().1, &id]).await.is_some();
                    if ok {
                        pop.popdown();
                    }
                    level.refresh();
                    refresh();
                    ok
                });
            });
            list.append(&btn);
        }
    });
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_sources_and_invalid_rows_are_not_microphones() {
        let raw = r#"[{"name":"a.monitor"},{"name":"b","properties":{"device.class":"monitor"}},{"name":"mic","description":"Digital Microphone"},{}]"#;
        let devices = parse(Port::Input, "mic".into(), raw).unwrap();
        assert_eq!(
            devices.devices,
            [("mic".to_string(), "Digital Microphone".to_string())]
        );
        assert_eq!(
            parse(Port::Output, "a".into(), raw).unwrap().devices.len(),
            3
        );
        assert!(parse(Port::Input, "mic".into(), "{}").is_none());
    }

    #[test]
    fn retain_distinct_output_names() {
        assert_eq!(short_name("Example cAVS Speaker"), "Built-in speakers");
        assert_eq!(
            short_name("Example cAVS HDMI / DisplayPort 3 Output (Stereo)"),
            "HDMI / DisplayPort 3"
        );
        assert_eq!(short_name("USB DAC"), "USB DAC");
    }
}
