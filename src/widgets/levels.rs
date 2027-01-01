//! Shared levels, serialized writes and external volume updates.
use crate::{
    monitor::{Monitor, command, spawn},
    util::class,
};
use gtk4::{self as gtk, gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reading {
    pub percent: u32,
    pub minimum: u32,
    pub muted: bool,
}

fn volume(text: &str) -> Option<Reading> {
    let mut parts = text.strip_prefix("Volume:")?.split_whitespace();
    let gain = parts.next()?.parse::<f64>().ok()?;
    if !gain.is_finite() || !(0.0..=10.0).contains(&gain) {
        return None;
    }
    Some(Reading {
        percent: (gain * 100.).round() as u32,
        minimum: 0,
        muted: parts.any(|word| word == "[MUTED]"),
    })
}

fn brightness(text: &str) -> Option<Reading> {
    let mut fields = text.lines().next()?.split(',');
    let percent = fields.nth(3)?.strip_suffix('%')?.parse::<u32>().ok()?;
    let max = fields.next()?.parse::<u32>().ok()?;
    if percent > 100 || max == 0 {
        return None;
    }
    // -n2 is a raw hardware minimum, not 2% on the -e4 curve.
    // Preserve a lower reading set externally until the user touches the slider.
    let floor = (100. * (2. / f64::from(max)).powf(0.25)).round() as u32;
    Some(Reading {
        percent,
        minimum: floor.min(percent).min(99),
        muted: false,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Speaker,
    Microphone,
    Brightness,
}

impl Kind {
    fn target(self) -> &'static str {
        match self {
            Self::Speaker => "@DEFAULT_AUDIO_SINK@",
            Self::Microphone => "@DEFAULT_AUDIO_SOURCE@",
            Self::Brightness => unreachable!(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Speaker => "Sound",
            Self::Microphone => "Microphone",
            Self::Brightness => "Brightness",
        }
    }

    pub fn icon(self, reading: Option<Reading>) -> &'static str {
        let silent = reading.is_none_or(|r| r.muted);
        match self {
            Self::Brightness => "display-brightness-symbolic",
            Self::Microphone if silent => "microphone-disabled-symbolic",
            Self::Microphone => "audio-input-microphone-symbolic",
            Self::Speaker if silent => "audio-volume-muted-symbolic",
            Self::Speaker => match reading.unwrap().percent {
                0..=32 => "audio-volume-low-symbolic",
                33..=66 => "audio-volume-medium-symbolic",
                _ => "audio-volume-high-symbolic",
            },
        }
    }

    async fn read(self) -> Option<Reading> {
        if self == Self::Brightness {
            brightness(&command(&["brightnessctl", "-c", "backlight", "-e4", "-m"]).await?)
        } else {
            volume(&command(&["wpctl", "get-volume", self.target()]).await?)
        }
    }

    async fn set(self, value: u32) -> bool {
        let number = format!("{value}%");
        let result = if self == Self::Brightness {
            // Same perceptual scale and minimum as the laptop's XF86 keys.
            command(&[
                "brightnessctl",
                "-c",
                "backlight",
                "-e4",
                "-n2",
                "set",
                &number,
            ])
            .await
        } else {
            command(&["wpctl", "set-volume", "-l", "1", self.target(), &number]).await
        };
        result.is_some()
    }
}

#[derive(Default)]
struct Control {
    busy: Cell<bool>,
    volume: Cell<Option<u32>>,
    mute: Cell<Option<bool>>,
    failure: RefCell<Option<Box<dyn Fn()>>>,
    routes: RefCell<Vec<Box<dyn Fn()>>>,
}

#[derive(Clone)]
pub struct Level {
    pub kind: Kind,
    data: Monitor<Option<Reading>>,
    control: Rc<Control>,
}

impl Level {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            data: Monitor::new(move || kind.read()),
            control: Rc::default(),
        }
    }

    pub fn listen(&self, apply: impl Fn(Option<Reading>) + 'static) {
        self.data.listen(move |value| apply(*value));
    }

    pub fn refresh(&self) {
        self.data.refresh();
    }

    pub fn on_failure(&self, show: impl Fn() + 'static) {
        self.control.failure.replace(Some(Box::new(show)));
    }

    pub fn on_routes_changed(&self, refresh: impl Fn() + 'static) {
        self.control.routes.borrow_mut().push(Box::new(refresh));
    }

    fn sound_changed(&self, routes: bool) {
        self.data.soon();
        if routes {
            for refresh in self.control.routes.borrow().iter() {
                refresh();
            }
        }
    }

    pub fn set(&self, percent: u32) {
        let Some(mut now) = self.data.current().flatten() else {
            return;
        };
        let value = percent.clamp(now.minimum, 100);
        if now.percent == value {
            return;
        }
        now.percent = value;
        self.control.volume.set(Some(value));
        self.write(now);
    }

    pub fn toggle(&self) {
        let Some(mut now) = self.data.current().flatten() else {
            return;
        };
        if self.kind == Kind::Brightness {
            return;
        }
        now.muted = !now.muted;
        // Always send the state the user requested, even if a hardware mute
        // key raced with the click or the previous write failed.
        self.control.mute.set(Some(now.muted));
        self.write(now);
    }

    fn write(&self, now: Reading) {
        self.data.pause();
        self.data.publish(Some(now));
        if self.control.busy.replace(true) {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            let writer = &this.control;
            let mut failed = false;
            while writer.mute.get().is_some() || writer.volume.get().is_some() {
                if let Some(mute) = writer.mute.take() {
                    let state = if mute { "1" } else { "0" };
                    failed |= command(&["wpctl", "set-mute", this.kind.target(), state])
                        .await
                        .is_none();
                }
                if writer.volume.get().is_some() {
                    // Coalesce slider motion, but keep applying during a long drag.
                    glib::timeout_future(Duration::from_millis(42)).await;
                    if let Some(value) = writer.volume.take() {
                        failed |= !this.kind.set(value).await;
                    }
                }
            }
            writer.busy.set(false);
            if failed {
                // Clear optimistic state before re-reading. The rollback must
                // not replace the error with a misleading success popup.
                this.data.publish(None);
                if let Some(show) = &*writer.failure.borrow() {
                    show();
                }
            }
            this.data.resume();
        });
    }

    pub fn rail(&self) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("level");
        let image = gtk::Image::from_icon_name(self.kind.icon(None));
        image.set_pixel_size(17);
        button.set_child(Some(&image));
        button.set_sensitive(false);
        let level = self.clone();
        button.connect_clicked(move |_| level.toggle());
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let level = self.clone();
        scroll.connect_scroll(move |_, _, dy| {
            if let Some(now) = level.data.current().flatten() {
                let delta = (-dy * 5.).round() as i32;
                level.set(now.percent.saturating_add_signed(delta));
            }
            glib::Propagation::Stop
        });
        button.add_controller(scroll);
        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_SECONDARY);
        click.connect_pressed(|gesture, _, _, _| {
            if let Some(app) = gio::Application::default() {
                app.activate_action("open-center", None);
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
        button.add_controller(click);
        let btn = button.downgrade();
        let kind = self.kind;
        self.listen(move |now| {
            let Some(button) = btn.upgrade() else { return };
            crate::util::status_icon(&image, kind.icon(now));
            button.set_sensitive(now.is_some());
            class(&button, "muted", now.is_some_and(|r| r.muted));
            let hint = match now {
                Some(r) => format!(
                    "{} · {}%{}\nClick to {} · Scroll to adjust\nRight-click for the control center",
                    kind.label(),
                    r.percent,
                    if r.muted { " · muted" } else { "" },
                    if r.muted {
                        "unmute"
                    } else {
                        "mute"
                    }
                ),
                None => format!("{} unavailable", kind.label()),
            };
            button.set_tooltip_text(Some(&hint));
        });
        button
    }
}

#[derive(Clone)]
pub struct Levels {
    pub speaker: Level,
    pub mic: Level,
    pub brightness: Level,
}

#[derive(Debug, Default, PartialEq)]
struct SoundEvent {
    sink: bool,
    source: bool,
    routes: bool,
}

fn sound_event(line: &str) -> SoundEvent {
    let Some((action, tail)) = line.split_once(" on ") else {
        return SoundEvent::default();
    };
    let object = tail.split_whitespace().next();
    let sink = matches!(object, Some("sink" | "server"));
    let source = matches!(object, Some("source" | "server"));
    let routes = object == Some("server")
        || ((sink || source) && matches!(action, "Event 'new'" | "Event 'remove'"));
    SoundEvent {
        sink,
        source,
        routes,
    }
}

// Dropping a GSubprocess handle alone leaves a long-running pactl alive.
struct Subscription(gio::Subprocess);

impl Drop for Subscription {
    fn drop(&mut self) {
        if self.0.identifier().is_some() {
            self.0.force_exit();
        }
    }
}

impl Levels {
    pub fn new() -> Self {
        let levels = Self {
            speaker: Level::new(Kind::Speaker),
            mic: Level::new(Kind::Microphone),
            brightness: Level::new(Kind::Brightness),
        };
        let watch = levels.clone();
        super::run_while(
            |cfg| cfg.bar.enabled || cfg.center.enabled || cfg.center.osd,
            move || watch.clone().subscribe(),
        );
        levels
    }

    async fn subscribe(self) {
        self.brightness.refresh();
        let _backlights = self.watch_backlights();
        loop {
            // Terminate the subscription even when bar-watch restarts us with SIGTERM.
            let child = spawn(&["setpriv", "--pdeathsig", "TERM", "pactl", "subscribe"]);
            self.speaker.refresh();
            self.mic.refresh();
            if let Some(child) = child
                && let Some(pipe) = child.stdout_pipe()
            {
                let subscription = Subscription(child);
                let lines = gio::DataInputStream::new(&pipe);
                while let Ok(Some(line)) = lines.read_line_future(glib::Priority::DEFAULT).await {
                    let event = sound_event(&String::from_utf8_lossy(&line));
                    if event.sink {
                        self.speaker.sound_changed(event.routes);
                    }
                    if event.source {
                        self.mic.sound_changed(event.routes);
                    }
                }
                let _ = subscription.0.wait_future().await;
            }
            // PipeWire/PulseAudio may briefly go away during a restart.
            glib::timeout_future(Duration::from_secs(5)).await;
        }
    }

    fn watch_backlights(&self) -> Vec<gio::FileMonitor> {
        std::fs::read_dir("/sys/class/backlight")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path().join("brightness").canonicalize().ok()?;
                let monitor = gio::File::for_path(path)
                    .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()?;
                monitor.set_rate_limit(80);
                let data = self.brightness.data.clone();
                monitor.connect_changed(move |_, _, _, event| {
                    if matches!(
                        event,
                        gio::FileMonitorEvent::Changed | gio::FileMonitorEvent::ChangesDoneHint
                    ) {
                        data.soon();
                    }
                });
                Some(monitor)
            })
            .collect()
    }

    pub fn watch_panel(&self, activity: &crate::monitor::Activity) {
        let this = self.clone();
        activity.listen(move |active| {
            if *active {
                this.speaker.refresh();
                this.mic.refresh();
            }
        });
        self.brightness.data.while_active(activity, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_reject_invalid_data_but_respect_external_boost() {
        assert_eq!(
            volume("Volume: 0.50 [MUTED]\n"),
            Some(Reading {
                percent: 50,
                minimum: 0,
                muted: true
            })
        );
        assert_eq!(volume("Volume: 1.13").unwrap().percent, 113);
        for value in ["Volume: NaN", "Volume: -0.5", "error", "Volume: inf"] {
            assert_eq!(volume(value), None);
        }
        assert_eq!(
            brightness("intel_backlight,backlight,228,87%,400")
                .unwrap()
                .percent,
            87
        );
        assert_eq!(brightness("k,led,2,150%,3"), None);
    }

    #[test]
    fn backlight_minimum_matches_brightnessctl_e4_n2() {
        let value = |raw| brightness(&format!("intel,backlight,{raw}"));
        assert_eq!(value("228,87%,400").unwrap().minimum, 27);
        assert_eq!(value("1,22%,400").unwrap().minimum, 22);
        assert_eq!(value("2000,67%,10000").unwrap().minimum, 12);
        assert_eq!(value("0,30%,0"), None);
        assert_eq!(value("0,30%"), None);
    }

    #[test]
    fn playback_streams_do_not_trigger_default_device_reads() {
        assert_eq!(
            sound_event("Event 'change' on sink-input #25"),
            SoundEvent::default()
        );
        assert_eq!(
            sound_event("Event 'change' on source-output #17"),
            SoundEvent::default()
        );
        assert_eq!(
            sound_event("Event 'new' on client #3"),
            SoundEvent::default()
        );
        assert_eq!(
            sound_event("Event 'change' on sink #321"),
            SoundEvent {
                sink: true,
                ..Default::default()
            }
        );
        assert_eq!(
            sound_event("Event 'change' on source #322"),
            SoundEvent {
                source: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn hotplug_and_default_changes_refresh_selectors_but_volume_does_not() {
        assert_eq!(
            sound_event("Event 'change' on server #4294967295"),
            SoundEvent {
                sink: true,
                source: true,
                routes: true
            }
        );
        assert_eq!(
            sound_event("Event 'new' on sink #6"),
            SoundEvent {
                sink: true,
                source: false,
                routes: true
            }
        );
        assert_eq!(
            sound_event("Event 'remove' on source #7"),
            SoundEvent {
                sink: false,
                source: true,
                routes: true
            }
        );
        assert!(!sound_event("Event 'change' on sink #6").routes);
    }
}
