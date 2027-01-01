//! The keyboard and overlay share the same target resolver. Only monitor
//! geometry and overview history cross threads. Focus comes from live IPC.
use super::super::{PICK_LIMIT, Snapshot, projects, stream::Client, viewport};
use super::{
    MapWindow, camera_rect,
    history::{History, Location},
    neighbors::{Arrows, DIRECTIONS},
    window_rect,
};
use gtk4::{gio, glib, prelude::*};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy)]
pub(super) struct View {
    pub size: [f64; 2],
    pub rail: f64,
    pub left: bool,
}

impl View {
    fn visible(self, state: &Snapshot, name: &str) -> Option<impl Fn(&MapWindow) -> bool> {
        if state.layers.picker
            || state.layers.search
            || state.active_output.as_deref() != Some(name)
            || state.fullscreen.contains_key(name)
        {
            return None;
        }
        let camera = viewport(state, name, self.size)?;
        let view = camera_rect(&camera)?;
        let zoom = self.size[0] / view.w;
        if !(0.0..PICK_LIMIT).contains(&zoom) {
            return None;
        }
        Some(move |w: &MapWindow| self.contains(w, camera.center, zoom))
    }

    pub(super) fn contains(self, window: &MapWindow, center: [f64; 2], zoom: f64) -> bool {
        let r = window_rect(window);
        let x = self.size[0] / 2. + (r.x - center[0]) * zoom;
        let y = self.size[1] / 2. + (r.y - center[1]) * zoom;
        let left = if self.left { self.rail } else { 0. };
        x >= left
            && x + r.w * zoom <= self.size[0] - self.rail + left
            && y >= 0.
            && y + r.h * zoom <= self.size[1]
    }

    pub(super) fn arrows(self, state: &Snapshot, name: &str) -> Arrows {
        self.visible(state, name)
            .map(|visible| Arrows::new(&state.windows, visible))
            .unwrap_or_default()
    }

    fn complete(self, state: &Snapshot, name: &str) -> bool {
        self.visible(state, name)
            .is_some_and(|visible| state.windows.iter().all(visible))
    }
}

#[derive(Default)]
struct Shared {
    views: HashMap<String, View>,
    history: History,
}

#[derive(Clone, Default)]
pub(super) struct Navigation(Arc<Mutex<Shared>>);

// Entering fullscreen saves the *live* view for a later exit. Wait for
// the return flight to land first. Never toggle a different window.
fn resume_fullscreen(mut client: Client, name: String, target: Location) {
    std::thread::spawn(move || {
        for _ in 0..32 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            let Ok(state) = client.state() else { return };
            let Some(at) = Location::read(&state, &name) else {
                return;
            };
            if at.id != target.id
                || at.fullscreen
                || state.layers.picker
                || state.active_output.as_deref() != Some(name.as_str())
            {
                return;
            }
            if target.landed(at) {
                let _ = client.action("toggle-fullscreen");
                return;
            }
        }
    });
}

impl Navigation {
    pub(super) fn update(&self, views: HashMap<String, View>, state: &Snapshot) {
        let mut shared = self.0.lock().unwrap();
        shared.views = views;
        shared
            .history
            .set_limit(crate::config::current().overview.history_limit);
        shared.history.observe(state);
    }

    fn perform(&self, method: &str, direction: Option<&str>) -> io::Result<()> {
        let mut client = Client::connect()?;
        let state = client.state()?;
        if state.layers.search {
            return Ok(());
        }
        if state.layers.picker {
            if matches!(method, "MoveFocus" | "Back" | "Confirm") {
                let command = direction.unwrap_or(method).to_owned();
                glib::idle_add_once(move || {
                    if let Some(app) = gio::Application::default() {
                        app.activate_action("picker-command", Some(&command.to_variant()));
                    }
                });
            }
            return Ok(());
        }
        let Some(name) = state.active_output.as_deref() else {
            return Ok(());
        };
        let Some(at) = Location::read(&state, name) else {
            return Ok(());
        };
        let in_overview = at.zoom < PICK_LIMIT && !at.fullscreen;
        // Never hold the mutex during an IPC call. GTK needs the same lock
        // to publish the monitor geometry at the start of a zoom.
        match method {
            "Confirm" => client.action("center-window")?,
            "Remember" if !in_overview => {
                self.0.lock().unwrap().history.begin(name, at);
            }
            "Back" if in_overview => {
                let step = self.0.lock().unwrap().history.back(name, at, &state);
                if let Some(step) = step {
                    let view = self.0.lock().unwrap().views.get(name).copied();
                    let whole = view.is_some_and(|v| v.complete(&state, name));
                    client.send(&step.restore(at, &state, whole, view))?;
                }
            }
            "Cancel" if in_overview => {
                let origin = self.0.lock().unwrap().history.cancel(name);
                if let Some(origin) = origin {
                    let view = self.0.lock().unwrap().views.get(name).copied();
                    client.send(&origin.restore(at, &state, false, view))?;
                    if origin.fullscreen && origin.id.is_some() {
                        resume_fullscreen(client, name.to_owned(), origin);
                    }
                } else {
                    // A pinch or a compositor-initiated zoom has no entry view.
                    client.action("center-window")?;
                }
            }
            "MoveFocus" => {
                let Some(direction) = direction else {
                    return Ok(());
                };
                let view = self.0.lock().unwrap().views.get(name).copied();
                let target = view.and_then(|view| view.arrows(&state, name).target(direction));
                let to = if let Some(id) = target {
                    client.focus(id)?;
                    Some(id)
                } else if at.id.is_some() && view.is_some_and(|v| v.complete(&state, name)) {
                    // An unmarked edge in a fitted overview is a stop. Native
                    // content geometry can put a diagonal just inside its cone
                    // even when no visual frame qualifies in that direction.
                    return Ok(());
                } else {
                    client.action(&format!("focus-nearest {direction}"))?;
                    if !in_overview {
                        return Ok(());
                    }
                    Location::read(&client.state()?, name).and_then(|pos| pos.id)
                };
                self.0.lock().unwrap().history.record(name, at, to);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn install(app: &gtk4::Application) -> Self {
        let navigation = Self::default();
        let Some(bus) = app.dbus_connection() else {
            return navigation;
        };
        let worker = navigation.clone();
        // A method registered on the GTK thread can wait behind a full
        // overview redraw. This context handles steps serially even then.
        let context = glib::MainContext::new();
        let main_loop = glib::MainLoop::new(Some(&context), false);
        let quit = main_loop.clone();
        app.connect_shutdown(move |_| quit.quit());
        std::thread::spawn(move || {
            context
                .with_thread_default(|| {
                    let node = gio::DBusNodeInfo::for_xml(
                        r#"<node>
                    <interface name="org.menyazaebalibari.Bar.Navigation">
                        <method name="MoveFocus"><arg type="s" direction="in"/></method>
                        <method name="Remember"/>
                        <method name="Back"/>
                        <method name="Confirm"/>
                        <method name="Cancel"/>
                        <method name="ProjectNames"><arg type="a{ss}" direction="out"/></method>
                    </interface>
                </node>"#,
                    )
                    .unwrap();
                    let interface = node
                        .lookup_interface("org.menyazaebalibari.Bar.Navigation")
                        .unwrap();
                    let registration = bus
                        .register_object("/org/menyazaebalibari/Bar", &interface)
                        .method_call(move |_, _, _, _, method, args, reply| {
                            if method == "ProjectNames" {
                                let names = Client::connect()
                                    .and_then(|mut c| c.state())
                                    .map(|s| projects::search_titles(&s.windows))
                                    .unwrap_or_default();
                                reply.return_value(Some(&(names,).to_variant()));
                                return;
                            }
                            let direction =
                                (method == "MoveFocus").then(|| args.child_get::<String>(0));
                            if let Some(direction) = &direction
                                && !DIRECTIONS.iter().any(|(d, _)| d == direction)
                            {
                                reply.return_dbus_error(
                                    "org.freedesktop.DBus.Error.InvalidArgs",
                                    "Invalid direction",
                                );
                                return;
                            }
                            if let Err(error) = worker.perform(method, direction.as_deref()) {
                                // Never repeat a step if only the acknowledgement was lost.
                                eprintln!("DriftWM navigation {method}: {error}");
                            }
                            reply.return_value(None);
                        })
                        .build();
                    match registration {
                        Ok(id) => {
                            main_loop.run();
                            let _ = bus.unregister_object(id);
                        }
                        Err(error) => eprintln!("Could not register overview navigation: {error}"),
                    }
                })
                .unwrap();
        });
        navigation
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::parse_driftwm_state;
    use super::*;

    #[test]
    fn only_navigate_on_the_active_unclipped_overview() {
        let mut state = parse_driftwm_state(concat!(
            "x=0\ny=0\nzoom=0.25\nwindows=",
            r#"[{"id":1,"app_id":"kitty","position":[0,0],"size":[100,100],"is_focused":true},"#,
            r#"{"id":2,"app_id":"kitty","position":[500,0],"size":[100,100]}]"#,
        ))
        .unwrap();
        state.active_output = Some("DP-1".into());
        let mut view = View {
            size: [320., 200.],
            rail: 0.,
            left: false,
        };
        assert_eq!(view.arrows(&state, "DP-1").target("right"), Some(2));
        assert!(view.complete(&state, "DP-1"));
        state.layers.picker = true;
        assert_eq!(view.arrows(&state, "DP-1"), Arrows::default());
        state.layers.picker = false;
        state.layers.search = true;
        assert_eq!(view.arrows(&state, "DP-1"), Arrows::default());
        state.layers.search = false;
        assert_eq!(view.arrows(&state, "DP-2"), Arrows::default());
        view.rail = 50.;
        assert!(!view.complete(&state, "DP-1"));
        assert_eq!(view.arrows(&state, "DP-1"), Arrows::default());
        view.left = true;
        assert_eq!(view.arrows(&state, "DP-1").target("right"), Some(2));
        state.windows[1].position[0] = -500;
        assert_eq!(view.arrows(&state, "DP-1").target("left"), None);
        view.rail = 0.;
        state.windows[1].position[0] = 110;
        state.views.get_mut("").unwrap()[2] = Some(0.5);
        assert_eq!(view.arrows(&state, "DP-1").target("right"), Some(2));
        state.views.get_mut("").unwrap()[2] = Some(PICK_LIMIT);
        assert_eq!(view.arrows(&state, "DP-1"), Arrows::default());
        state.views.get_mut("").unwrap()[2] = Some(0.25);
        state.fullscreen.insert("DP-1".into(), None);
        assert_eq!(view.arrows(&state, "DP-1"), Arrows::default());
    }
}
