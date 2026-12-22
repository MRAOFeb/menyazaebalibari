//! Address one MPRIS instance directly. Position is read only while mapped.
use super::{caption, card, label};
use crate::{monitor::Monitor, util::class};
use glib::{Variant, variant::ObjectPath};
use gtk4::{self as gtk, Box as GtkBox, Button, Orientation, gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
type Dict = HashMap<String, Variant>;

#[derive(Clone, Default, PartialEq, Debug)]
struct Player {
    name: String,
    title: String,
    artist: String,
    identity: String,
    track: Option<ObjectPath>,
    position: Option<i64>,
    duration: Option<i64>,
    playing: bool,
    toggle: bool,
    previous: bool,
    next: bool,
    seek: bool,
}

#[derive(Clone, PartialEq)]
struct Playback {
    player: Player,
    alternate: Option<(String, String)>,
}

fn choose_player(players: &[Player], chosen: Option<&str>) -> Option<Playback> {
    if players.is_empty() {
        return None;
    }
    let index = players
        .iter()
        .position(|p| Some(p.name.as_str()) == chosen)
        .or_else(|| players.iter().position(|p| p.playing))
        .unwrap_or(0);
    let alternate = (players.len() > 1).then(|| {
        let next = &players[(index + 1) % players.len()];
        (next.name.clone(), next.identity.clone())
    });
    Some(Playback {
        player: players[index].clone(),
        alternate,
    })
}
fn progress(position: Option<i64>, duration: Option<i64>) -> Option<(f64, String)> {
    let (position, duration) = (position?, duration?);
    if position < 0 || duration <= 0 {
        return None;
    }
    let position = position.min(duration);
    fn format_time(micros: i64) -> String {
        let seconds = micros / 1_000_000;
        if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }
    Some((
        position as f64 / duration as f64,
        format!("{} / {}", format_time(position), format_time(duration)),
    ))
}

async fn call(
    conn: &gio::DBusConnection,
    name: &str,
    interface: &str,
    method: &str,
    args: Option<&Variant>,
) -> Option<Variant> {
    conn.call_future(
        Some(name),
        PATH,
        interface,
        method,
        args,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        850,
    )
    .await
    .ok()
}

fn from_properties(name: String, identity: String, properties: Dict) -> Player {
    let metadata = properties
        .get("Metadata")
        .and_then(Variant::get::<Dict>)
        .unwrap_or_default();
    let title = metadata
        .get("xesam:title")
        .and_then(Variant::str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Untitled")
        .to_owned();
    let artist = metadata
        .get("xesam:artist")
        .and_then(Variant::get::<Vec<String>>)
        .unwrap_or_default()
        .join(", ");
    let playing = properties.get("PlaybackStatus").and_then(Variant::str) == Some("Playing");
    let can = |name| {
        properties
            .get(name)
            .and_then(Variant::get::<bool>)
            .unwrap_or(false)
    };
    let control = can("CanControl");
    let track = metadata
        .get("mpris:trackid")
        .and_then(Variant::get::<ObjectPath>)
        .filter(|path| path.as_str() != "/org/mpris/MediaPlayer2/TrackList/NoTrack");
    Player {
        name,
        identity,
        title,
        artist,
        playing,
        position: properties.get("Position").and_then(Variant::get::<i64>),
        duration: metadata.get("mpris:length").and_then(Variant::get::<i64>),
        toggle: control && can(if playing { "CanPause" } else { "CanPlay" }),
        previous: control && can("CanGoPrevious"),
        next: control && can("CanGoNext"),
        seek: control && can("CanSeek") && track.is_some(),
        track,
    }
}

async fn fetch(chosen: Option<String>) -> Option<Playback> {
    let conn = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let service = "org.freedesktop.DBus";
    let (names,): (Vec<String>,) = conn
        .call_future(
            Some(service),
            "/org/freedesktop/DBus",
            service,
            "ListNames",
            None,
            None,
            gio::DBusCallFlags::NONE,
            900,
        )
        .await
        .ok()?
        .get()?;
    let mut players = vec![];
    for name in names.into_iter().filter(|n| n.starts_with(PREFIX)) {
        let Some((properties,)) = call(
            &conn,
            &name,
            PROPERTIES,
            "GetAll",
            Some(&(PLAYER,).to_variant()),
        )
        .await
        .and_then(|v| v.get::<(Dict,)>()) else {
            continue;
        };
        if !properties.contains_key("PlaybackStatus") {
            continue;
        }
        let identity = call(
            &conn,
            &name,
            PROPERTIES,
            "Get",
            Some(&("org.mpris.MediaPlayer2", "Identity").to_variant()),
        )
        .await
        .and_then(|v| v.get::<(Variant,)>()?.0.get::<String>())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| name.trim_start_matches(PREFIX).to_owned());
        players.push(from_properties(name, identity, properties));
    }
    players.sort_by(|a, b| a.name.cmp(&b.name));
    choose_player(&players, chosen.as_deref())
}

async fn send(name: &str, method: &str, args: Option<&Variant>) -> bool {
    let Ok(conn) = gio::bus_get_future(gio::BusType::Session).await else {
        return false;
    };
    call(&conn, name, PLAYER, method, args).await.is_some()
}

// Local vector artwork also works for streams that do not expose an album cover.
fn record() -> gtk::DrawingArea {
    let art = gtk::DrawingArea::builder()
        .content_height(50)
        .content_width(50)
        .valign(gtk::Align::Center)
        .build();
    art.set_draw_func(|_, cr, w, h| {
        let (x, y) = (f64::from(w) / 2., f64::from(h) / 2.);
        let tau = std::f64::consts::TAU;
        let grad = gtk::cairo::LinearGradient::new(0., 0., 2. * x, 2. * y);
        for (pos, r, g, b) in [
            (0., 0.52, 0.39, 0.20),
            (0.31, 0.24, 0.19, 0.12),
            (0.55, 0.13, 0.11, 0.09),
            (0.85, 0.39, 0.30, 0.17),
            (1., 0.20, 0.15, 0.09),
        ] {
            let [r, g, b] = crate::theme::tint(r, g, b);
            grad.add_color_stop_rgb(pos, r, g, b);
        }
        let _ = cr.set_source(&grad);
        cr.arc(x, y, 24., 0., tau);
        let _ = cr.fill();
        cr.set_line_width(0.7);
        for r in [12., 15., 18., 21., 24.] {
            crate::theme::rgba(cr, 1., 0.84, 0.51, if r == 24. { 0.42 } else { 0.21 });
            cr.arc(x, y, r, 0., tau);
            let _ = cr.stroke();
        }
        crate::theme::rgb(cr, 0.96, 0.76, 0.32);
        cr.arc(x, y, 9., 0., tau);
        let _ = cr.fill();
        crate::theme::rgb(cr, 0.17, 0.12, 0.08);
        cr.arc(x, y, 2., 0., tau);
        let _ = cr.fill();
    });
    art
}

#[derive(Clone)]
pub(super) struct Source {
    chosen: Rc<RefCell<Option<String>>>,
    data: Monitor<Option<Playback>>,
}

impl Source {
    pub fn new(activity: &crate::monitor::Activity) -> Self {
        let chosen = Rc::new(RefCell::new(None::<String>));
        let preferred = chosen.clone();
        let data = Monitor::new(move || fetch(preferred.borrow().clone()));
        data.while_active(activity, 1);
        Self { chosen, data }
    }
}

pub(super) fn create(source: &Source) -> GtkBox {
    let root = card();
    root.add_css_class("media");
    root.set_vexpand(true);
    let content = GtkBox::new(Orientation::Vertical, 8);
    content.set_valign(gtk::Align::Center);
    content.set_vexpand(true);
    root.append(&content);
    let row = GtkBox::new(Orientation::Horizontal, 10);
    row.append(&record());
    let names = GtkBox::new(Orientation::Vertical, 3);
    names.set_valign(gtk::Align::Center);
    let title = caption("Media player", "track-title");
    let artist = caption("Looking for players…", "detail");
    names.append(&title);
    names.append(&artist);
    row.append(&names);
    let switch = Button::from_icon_name("view-more-horizontal-symbolic");
    switch.set_visible(false);
    row.append(&switch);
    content.append(&row);

    let controls = GtkBox::new(Orientation::Horizontal, 4);
    controls.set_visible(false);
    let previous = Button::from_icon_name("media-skip-backward-symbolic");
    let toggle = Button::from_icon_name("media-playback-start-symbolic");
    toggle.add_css_class("play");
    let next = Button::from_icon_name("media-skip-forward-symbolic");
    previous.set_tooltip_text(Some("Previous track"));
    next.set_tooltip_text(Some("Next track"));
    let timeline = gtk::Scale::with_range(Orientation::Horizontal, 0., 1., 0.001);
    timeline.set_hexpand(true);
    timeline.set_draw_value(false);
    timeline.add_css_class("panel-scale");
    timeline.add_css_class("timeline");
    timeline.update_property(&[gtk::accessible::Property::Label("Playback position")]);
    let time = label("", "track-time");
    content.append(&controls);

    let data = &source.data;
    let chosen = source.chosen.clone();
    for (button, method) in [
        (&previous, "Previous"),
        (&toggle, "PlayPause"),
        (&next, "Next"),
    ] {
        controls.append(button);
        let player = data.weak();
        button.connect_clicked(move |button| {
            let Some(data) = player() else { return };
            let Some(now) = data.current().flatten() else {
                return;
            };
            let btn = button.clone();
            btn.set_sensitive(false);
            glib::spawn_future_local(async move {
                let _ = send(&now.player.name, method, None).await;
                btn.set_sensitive(true);
                data.soon();
            });
        });
    }
    controls.append(&timeline);
    controls.append(&time);
    let players = data.weak();
    switch.connect_clicked(move |_| {
        let Some(players) = players() else { return };
        if let Some((name, _)) = players.current().flatten().and_then(|p| p.alternate) {
            chosen.replace(Some(name));
            players.refresh();
        }
    });

    let syncing = Rc::new(Cell::new(false));
    let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
    let seek = data.weak();
    let updating = syncing.clone();
    let timer = pending.clone();
    timeline.connect_value_changed(move |slider| {
        if updating.get() {
            return;
        }
        let Some(current) = seek() else { return };
        let Some(now) = current.current().flatten() else {
            return;
        };
        let p = now.player;
        let (true, Some(track), Some(duration)) = (p.seek, p.track, p.duration) else {
            return;
        };
        if let Some(id) = timer.take() {
            id.remove();
        }
        let position = (slider.value() * duration as f64).round() as i64;
        let slot = timer.clone();
        timer.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(120),
            move || {
                slot.take();
                // MPRIS SetPosition carries the original track ID so a delayed
                // release cannot seek in the next track.
                glib::spawn_future_local(async move {
                    let _ = send(
                        &p.name,
                        "SetPosition",
                        Some(&(track, position).to_variant()),
                    )
                    .await;
                    current.soon();
                });
            },
        )));
    });
    data.listen(move |state| {
        controls.set_visible(state.is_some());
        let alternate = state.as_ref().and_then(|p| p.alternate.as_ref());
        switch.set_visible(alternate.is_some());
        switch.set_tooltip_text(
            alternate
                .map(|(_, name)| format!("Switch player · {name}"))
                .as_deref(),
        );
        let Some(state) = state else {
            title.set_text("Media player");
            artist.set_text("Nothing playing");
            title.set_tooltip_text(None);
            artist.set_tooltip_text(None);
            return;
        };
        let p = &state.player;
        title.set_text(&p.title);
        title.set_tooltip_text(Some(&p.title));
        let by = if p.artist.is_empty() {
            p.identity.clone()
        } else {
            format!("{} · {}", p.artist, p.identity)
        };
        artist.set_text(&by);
        artist.set_tooltip_text(Some(&by));
        previous.set_sensitive(p.previous);
        next.set_sensitive(p.next);
        toggle.set_sensitive(p.toggle);
        toggle.set_icon_name(if p.playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        toggle.set_tooltip_text(Some(if p.playing { "Pause" } else { "Play" }));
        let timing = progress(p.position, p.duration);
        timeline.set_visible(timing.is_some());
        timeline.set_sensitive(p.seek);
        time.set_visible(timing.is_some());
        class(&timeline, "locked", !p.seek);
        if let Some((fraction, text)) = timing {
            if pending.borrow().is_none() {
                syncing.set(true);
                timeline.set_value(fraction);
                syncing.set(false);
            }
            time.set_text(&text);
        }
    });
    root
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_playing_player_over_paused() {
        let players = vec![
            Player {
                name: "paused".into(),
                playing: false,
                ..Default::default()
            },
            Player {
                name: "playing".into(),
                playing: true,
                ..Default::default()
            },
        ];
        assert_eq!(
            choose_player(&players, None).unwrap().player.name,
            "playing"
        );
    }

    #[test]
    fn user_selection_survives_pause_and_falls_back_after_disconnect() {
        let players = vec![
            Player {
                name: "one".into(),
                playing: true,
                ..Default::default()
            },
            Player {
                name: "two".into(),
                ..Default::default()
            },
        ];
        let paused = choose_player(&players, Some("two")).unwrap();
        assert_eq!(paused.player.name, "two");
        assert_eq!(paused.alternate.unwrap().0, "one");
        assert_eq!(
            choose_player(&players[..1], Some("two"))
                .unwrap()
                .player
                .name,
            "one"
        );
    }

    #[test]
    fn empty_player_list_has_no_selection() {
        assert!(choose_player(&[], None).is_none());
    }

    #[test]
    fn progress_requires_valid_position_and_duration() {
        assert_eq!(
            progress(Some(90_000_000), Some(180_000_000)),
            Some((0.5, "1:30 / 3:00".into()))
        );
        assert_eq!(
            progress(Some(200_000_000), Some(180_000_000)),
            Some((1.0, "3:00 / 3:00".into()))
        );
        assert_eq!(progress(None, Some(100)), None);
        assert_eq!(progress(Some(-1), Some(100)), None);
        assert_eq!(progress(Some(0), Some(0)), None);
        assert_eq!(
            progress(Some(3_600_000_000), Some(7_200_000_000)),
            Some((0.5, "1:00:00 / 2:00:00".into()))
        );
    }
}
