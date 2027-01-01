//! DriftWM sends a full snapshot on subscribe and on each frame that changes.
//! Both maps and the overview consume the same stream on the GTK main context.

use std::{
    cell::RefCell,
    env,
    io::{self, BufRead, BufReader, Error, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use gtk4::{gio, gio::prelude::*, glib};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{DriftWindow, Snapshot, fetch_driftwm_workspaces};

#[derive(Deserialize)]
struct Output {
    name: String,
    #[serde(default)]
    active: bool,
    camera: [f64; 2],
    zoom: f64,
}

#[derive(Deserialize)]
struct Fullscreen {
    output: String,
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Pinned {
    output: String,
    position: [i32; 2],
    size: [i32; 2],
}

#[derive(Deserialize)]
enum Event {
    State {
        camera: [f64; 2],
        zoom: f64,
        windows: Vec<DriftWindow>,
        #[serde(default)]
        layout_short: String,
        #[serde(default)]
        outputs: Vec<Output>,
        #[serde(default)]
        layers: Vec<String>,
        #[serde(default)]
        fullscreen: Vec<Fullscreen>,
        #[serde(default)]
        pinned: Vec<Pinned>,
    },
}

fn parse_event(line: &[u8]) -> Option<Snapshot> {
    Some(snapshot(serde_json::from_slice(line).ok()?))
}

fn snapshot(event: Event) -> Snapshot {
    let Event::State {
        camera,
        zoom,
        windows,
        layout_short,
        outputs,
        layers,
        fullscreen,
        pinned,
    } = event;

    let view = |[x, y]: [f64; 2], z| [Some(x), Some(y), Some(z)];
    let mut views = std::collections::HashMap::from([(String::new(), view(camera, zoom))]);
    let active_output = outputs.iter().find(|o| o.active).map(|o| o.name.clone());
    for output in outputs {
        views.insert(output.name, view(output.camera, output.zoom));
    }
    Snapshot {
        layout_short,
        active_output,
        layers: layers.iter().map(String::as_str).collect(),
        windows: windows
            .into_iter()
            .filter_map(DriftWindow::into_map)
            .collect(),
        views,
        fullscreen: fullscreen.into_iter().map(|w| (w.output, w.id)).collect(),
        pinned: pinned
            .into_iter()
            .map(|w| (w.output, w.position, w.size))
            .collect(),
    }
}

pub(super) fn socket_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("DRIFTWM_SOCKET") {
        return Some(path.into());
    }
    let display = env::var("WAYLAND_DISPLAY").ok()?;
    let runtime = env::var_os("XDG_RUNTIME_DIR").filter(|p| !p.is_empty())?;
    Some(
        PathBuf::from(runtime)
            .join("driftwm")
            .join(format!("ipc-{display}.sock")),
    )
}

async fn next_state(reader: &gio::DataInputStream) -> Option<Snapshot> {
    let line = reader
        .read_line_future(glib::Priority::DEFAULT)
        .await
        .ok()??;
    parse_event(&line)
}

async fn first_state(reader: &gio::DataInputStream) -> Option<Snapshot> {
    let ack = reader
        .read_line_future(glib::Priority::DEFAULT)
        .await
        .ok()??;
    if serde_json::from_slice::<Result<&str, &str>>(&ack).ok()? != Ok("Ok") {
        return None;
    }
    next_state(reader).await
}

async fn connect() -> Option<(gio::SocketConnection, gio::DataInputStream, Snapshot)> {
    let client = gio::SocketClient::new();
    client.set_enable_proxy(false);
    let address = gio::UnixSocketAddress::new(&socket_path()?);
    let connection = client.connect_future(&address).await.ok()?;
    let request = b"\"Subscribe\"\n";
    let (_, sent, error) = connection
        .output_stream()
        .write_all_future(request, glib::Priority::DEFAULT)
        .await
        .ok()?;
    if sent != request.len() || error.is_some() {
        return None;
    }
    let reader = gio::DataInputStream::new(&connection.input_stream());
    let first = first_state(&reader).await?;
    Some((connection, reader, first))
}

// A subscription only reports rendered frames. The navigation worker reads
// the actual focus before each key, even for multiple keys in one frame.
pub(super) struct Client(BufReader<UnixStream>);

impl Client {
    pub(super) fn connect() -> io::Result<Self> {
        let path = socket_path().ok_or_else(|| Error::other("missing DriftWM socket path"))?;
        let socket = UnixStream::connect(path)?;
        let timeout = Some(Duration::from_millis(400));
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
        Ok(Self(BufReader::new(socket)))
    }

    fn reply<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut line = String::new();
        self.0.read_line(&mut line)?;
        serde_json::from_str::<Result<T, String>>(&line)?.map_err(Error::other)
    }

    pub(super) fn state(&mut self) -> io::Result<Snapshot> {
        self.0.get_mut().write_all(b"\"State\"\n")?;
        self.reply().map(snapshot)
    }

    // Consecutive commands from one write run before DriftWM draws again.
    // In particular a pan must use the destination zoom, not the old zoom.
    pub(super) fn send(&mut self, commands: &[Value]) -> io::Result<()> {
        let mut buffer = Vec::new();
        for command in commands {
            serde_json::to_writer(&mut buffer, command)?;
            buffer.push(b'\n');
        }
        self.0.get_mut().write_all(&buffer)?;
        let mut result = Ok(());
        for _ in commands {
            let reply = self.reply::<serde::de::IgnoredAny>().map(|_| ());
            result = result.and(reply);
        }
        result
    }

    pub(super) fn focus(&mut self, id: u64) -> io::Result<()> {
        self.send(&[json!({"Focus": id})])
    }

    pub(super) fn select(&mut self, id: u64, confirm: bool) -> io::Result<()> {
        self.focus(id)?;
        if confirm {
            let state = self.state()?;
            if state.windows.iter().any(|w| w.id == Some(id) && w.focused) {
                self.action("center-window")?;
            }
        }
        Ok(())
    }

    pub(super) fn action(&mut self, name: &str) -> io::Result<()> {
        self.send(&[json!({"Action": name})])
    }
}

pub(super) fn current() -> io::Result<Snapshot> {
    Client::connect()?.state()
}

/// DriftWM can shift the camera during a mode change without sending a
/// snapshot. The returned callback requests one after the resize settles.
/// A newer frame or another resize supersedes that in-flight request.
pub(super) fn subscribe(apply: impl Fn(Snapshot) + Clone + 'static) -> impl Fn() + Clone {
    let pending = Rc::new(RefCell::new(None::<glib::JoinHandle<()>>));
    let cancel = {
        let pending = pending.clone();
        move || {
            if let Some(job) = pending.take() {
                job.abort();
            }
        }
    };
    let refresh = {
        let apply = apply.clone();
        let cancel = cancel.clone();
        move || {
            cancel();
            let apply = apply.clone();
            pending.replace(Some(glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(60)).await;
                if let Ok(Ok(snapshot)) = gio::spawn_blocking(current).await {
                    apply(snapshot);
                }
            })));
        }
    };
    let incoming = move |snapshot| {
        cancel();
        apply(snapshot);
    };
    glib::spawn_future_local(async move {
        loop {
            // Only the handshake has a deadline. An idle desktop sends no events.
            if let Ok(Some((_connection, reader, first))) =
                glib::future_with_timeout(Duration::from_secs(2), connect()).await
            {
                incoming(first);
                while let Some(snapshot) = next_state(&reader).await {
                    incoming(snapshot);
                }
            }

            // Older compositors and temporary IPC outages still have a state file.
            for _ in 0..10 {
                if let Ok(Some(snapshot)) = gio::spawn_blocking(fetch_driftwm_workspaces).await {
                    incoming(snapshot);
                }
                glib::timeout_future(Duration::from_millis(200)).await;
            }
        }
    });
    refresh
}

#[cfg(test)]
mod tests {
    use super::*;

    // Supply just the expected replies, then close the write side. Any
    // extra action is observable without a mock compositor or a timeout.
    fn dialogue(replies: &[Value], run: impl FnOnce(&mut Client)) -> Vec<Value> {
        let (local, mut server) = UnixStream::pair().unwrap();
        for reply in replies {
            writeln!(server, "{reply}").unwrap();
        }
        server.shutdown(std::net::Shutdown::Write).unwrap();
        run(&mut Client(BufReader::new(local)));
        BufReader::new(server)
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect()
    }

    fn focus_state(id: u64) -> Value {
        json!({"Ok":{"State":{"camera":[0,0],"zoom":0.4,
            "windows":[{"id":id,"app_id":"kitty","is_focused":true}]}}})
    }

    #[test]
    fn center_only_after_an_exact_focus_even_with_duplicate_apps_and_id_zero() {
        let ack = json!({"Ok":{"Focused":{"id":0}}});
        let focus = json!({"Focus":0});
        let no_zoom = dialogue(std::slice::from_ref(&ack), |c| c.select(0, false).unwrap());
        assert_eq!(no_zoom, std::slice::from_ref(&focus));
        let wrong = dialogue(&[ack.clone(), focus_state(42)], |c| {
            c.select(0, true).unwrap()
        });
        assert_eq!(wrong, [focus.clone(), json!("State")]);
        let right = dialogue(&[ack, focus_state(0), json!({"Ok":"Ok"})], |c| {
            c.select(0, true).unwrap()
        });
        assert_eq!(
            right,
            [focus, json!("State"), json!({"Action":"center-window"})]
        );
    }

    #[test]
    fn closed_window_and_disconnect_never_center_the_old_selection() {
        for replies in [vec![json!({"Err":"gone"})], vec![json!({"Ok":"Ok"})]] {
            let requests = dialogue(&replies, |c| assert!(c.select(17, true).is_err()));
            assert_eq!(requests[0], json!({"Focus":17}));
            assert!(requests.iter().all(|req| req.get("Action").is_none()));
        }
    }

    #[test]
    fn restoration_drains_all_replies_after_a_window_closes() {
        let batch = [
            json!({"Focus":19}),
            json!({"Zoom":0.25}),
            json!({"Camera":[36.,-55.]}),
        ];
        let replies = [
            json!({"Err":"gone"}),
            json!({"Ok":{"Zoom":0.25}}),
            json!({"Ok":{"Camera":{"x":36,"y":-55}}}),
            focus_state(31),
        ];
        let requests = dialogue(&replies, |c| {
            assert_eq!(c.send(&batch).unwrap_err().to_string(), "gone");
            assert_eq!(c.state().unwrap().windows[0].id, Some(31));
        });
        assert_eq!(requests[..3], batch);
        assert_eq!(requests[3], json!("State"));
    }

    #[test]
    fn reads_acked_snapshots_until_disconnect() {
        let bytes = glib::Bytes::from_static(
            br#"{"Ok":"Ok"}
{"State":{"camera":[0,0],"zoom":1,"windows":[]}}
{"State":{"camera":[1,2],"zoom":0.5,"windows":[]}}
"#,
        );
        let reader = gio::DataInputStream::new(&gio::MemoryInputStream::from_bytes(&bytes));
        glib::MainContext::new().block_on(async {
            assert_eq!(first_state(&reader).await.unwrap().views[""][2], Some(1.0));
            assert_eq!(next_state(&reader).await.unwrap().views[""][2], Some(0.5));
            assert!(next_state(&reader).await.is_none());
        });
    }

    #[test]
    fn state_keeps_per_output_views_and_separates_fixed_windows() {
        let snapshot = parse_event(
            br#"{"State":{
            "camera":[12.5,-36],"zoom":0.5,
            "outputs":[{"name":"DP-1","camera":[42,20],"zoom":0.25,"active":true}],
            "windows":[
                {"id":8,"app_id":"kitty","position":[5,2],"size":[800,600],"is_focused":true},
                {"id":9,"app_id":"clock","is_widget":true}
            ],
            "fullscreen":[{"output":"eDP-1","app_id":"video","id":0}],
            "pinned":[{"output":"DP-1","position":[20,-35],"size":[400,300]}]
        }}"#,
        )
        .unwrap();
        assert_eq!(snapshot.views[""], [Some(12.5), Some(-36.0), Some(0.5)]);
        assert_eq!(snapshot.views["DP-1"], [Some(42.0), Some(20.0), Some(0.25)]);
        assert_eq!(snapshot.active_output.as_deref(), Some("DP-1"));
        assert_eq!(snapshot.windows.len(), 1);
        assert_eq!(snapshot.windows[0].app_id, "kitty");
        assert!(snapshot.windows[0].focused);
        assert_eq!(snapshot.fullscreen["eDP-1"], Some(0));
        assert_eq!(snapshot.pinned, [("DP-1".into(), [20, -35], [400, 300])]);
    }

    #[test]
    fn invalid_events_cannot_blank_the_live_map() {
        assert!(parse_event(br#"{"Ok":"Ok"}"#).is_none());
        assert!(parse_event(br#"{"State":{"camera":[0,0],"zoom":1}}"#).is_none());
        assert!(parse_event(b"").is_none());
    }
}
