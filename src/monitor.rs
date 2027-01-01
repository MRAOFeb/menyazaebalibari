//! A single, non-overlapping async read shared by the rail and control center.
//! All callbacks run on GTK's main context. Only the I/O is asynchronous.
use gtk4::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    future::Future,
    pin::Pin,
    rc::Rc,
    time::Duration,
};

type Read<T> = Box<dyn Fn() -> Pin<Box<dyn Future<Output = T>>>>;
type Listener<T> = Box<dyn Fn(&T)>;

/// A canvas window stays mapped when the user pans away. Timer lifetimes
/// follow both GTK mapping and intersection with a DriftWM viewport.
#[derive(Default, Clone)]
pub struct Activity(Rc<Visibility>);

#[derive(Default)]
struct Visibility {
    mapped: Cell<bool>,
    outside: Cell<bool>,
    local: Cell<bool>,
    active: Cell<bool>,
    listeners: RefCell<Vec<Listener<bool>>>,
}

impl Activity {
    pub fn attach(&self, widget: &impl IsA<gtk4::Widget>) {
        let start = self.clone();
        widget.connect_map(move |_| start.mapped(true));
        let stop = self.clone();
        widget.connect_unmap(move |_| stop.mapped(false));
        self.mapped(widget.is_mapped());
    }

    fn mapped(&self, mapped: bool) {
        self.0.mapped.set(mapped);
        self.sync();
    }

    pub fn set_outside(&self, outside: bool) {
        self.0.outside.set(outside);
        self.sync();
    }

    pub fn set_local(&self, local: bool) {
        self.0.local.set(local);
        self.sync();
    }

    fn sync(&self) {
        let active = self.0.local.get() || (self.0.mapped.get() && !self.0.outside.get());
        if self.0.active.replace(active) != active {
            for callback in self.0.listeners.borrow().iter() {
                callback(&active);
            }
        }
    }

    pub fn check(&self) -> impl Fn() -> bool + use<> {
        let weak = Rc::downgrade(&self.0);
        move || weak.upgrade().is_some_and(|state| state.active.get())
    }

    pub fn listen(&self, callback: impl Fn(&bool) + 'static) {
        callback(&self.0.active.get());
        self.0.listeners.borrow_mut().push(Box::new(callback));
    }
}

struct Inner<T> {
    read: Read<T>,
    signals: RefCell<Vec<gio::SignalSubscription>>,
    value: RefCell<Option<T>>,
    listeners: RefCell<Vec<Listener<T>>>,
    revision: Cell<u64>,
    busy: Cell<bool>,
    again: Cell<bool>,
    scheduled: Cell<bool>,
    paused: Cell<bool>,
}

#[derive(Clone)]
pub struct Monitor<T>(Rc<Inner<T>>);

impl<T: Clone + PartialEq + 'static> Monitor<T> {
    pub fn new<F: Future<Output = T> + 'static>(read: impl Fn() -> F + 'static) -> Self {
        Self(Rc::new(Inner {
            read: Box::new(move || Box::pin(read())),
            signals: RefCell::default(),
            value: RefCell::default(),
            listeners: RefCell::default(),
            revision: Cell::new(0),
            busy: Cell::new(false),
            again: Cell::new(false),
            scheduled: Cell::new(false),
            paused: Cell::new(false),
        }))
    }

    pub fn listen(&self, apply: impl Fn(&T) + 'static) {
        if let Some(state) = self.0.value.borrow().as_ref() {
            apply(state);
        }
        self.0.listeners.borrow_mut().push(Box::new(apply));
    }

    pub fn current(&self) -> Option<T> {
        self.0.value.borrow().clone()
    }

    /// Optimistic updates invalidate an in-flight read that predates a user edit.
    pub fn publish(&self, value: T) {
        let inner = &self.0;
        inner.revision.set(inner.revision.get().wrapping_add(1));
        if inner.value.borrow().as_ref() != Some(&value) {
            inner.value.replace(Some(value.clone()));
            for apply in inner.listeners.borrow().iter() {
                apply(&value);
            }
        }
    }

    /// A button in a listener must not keep its own data source alive.
    pub fn weak(&self) -> impl Fn() -> Option<Self> + Clone + use<T> {
        let weak = Rc::downgrade(&self.0);
        move || weak.upgrade().map(Monitor)
    }

    pub fn refresher(&self) -> impl Fn() + Clone + use<T> {
        let weak = self.weak();
        move || {
            if let Some(monitor) = weak() {
                monitor.refresh();
            }
        }
    }

    pub fn pause(&self) {
        self.0.paused.set(true);
        self.0.again.set(false);
    }

    pub fn resume(&self) {
        self.0.paused.set(false);
        self.refresh();
    }

    pub fn set_enabled(&self, enabled: bool) {
        if !enabled {
            self.pause();
        } else if self.0.paused.get() {
            self.resume();
        }
    }

    fn poll(&self) {
        // A timer is not an invalidation. A slow reader must still get to
        // publish its result even when it takes longer than one interval.
        if !self.0.busy.get() {
            self.refresh();
        }
    }

    pub fn refresh(&self) {
        if self.0.paused.get() {
            return;
        }
        if self.0.busy.replace(true) {
            self.0.again.set(true);
            return;
        }
        let this = self.clone();
        let mut revision = self.0.revision.get();
        glib::spawn_future_local(async move {
            let inner = &this.0;
            loop {
                let value = (inner.read)().await;
                // An event during a read invalidates that sample.
                if inner.again.replace(false) {
                    revision = inner.revision.get();
                    continue;
                }
                inner.busy.set(false);
                if !inner.paused.get() && revision == inner.revision.get() {
                    this.publish(value);
                }
                break;
            }
        });
    }

    pub fn soon(&self) {
        if !self.0.scheduled.replace(true) {
            let this = self.clone();
            glib::timeout_add_local_once(Duration::from_millis(100), move || {
                this.0.scheduled.set(false);
                this.refresh();
            });
        }
    }

    pub fn watch_properties(&self, service: &'static str, keys: &'static [&'static str]) {
        let weak = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
                return;
            };
            let Some(inner) = weak.upgrade() else { return };
            let signal = bus.subscribe_to_signal(
                Some(service),
                Some("org.freedesktop.DBus.Properties"),
                Some("PropertiesChanged"),
                None,
                None,
                gio::DBusSignalFlags::NONE,
                move |event| {
                    let Some(properties) = event.parameters.try_child_value(1) else {
                        return;
                    };
                    if properties.type_().as_str() == "a{sv}"
                        && properties.iter().any(|pair| {
                            pair.child_value(0).str().is_some_and(|k| keys.contains(&k))
                        })
                        && let Some(inner) = weak.upgrade()
                    {
                        Monitor(inner).soon();
                    }
                },
            );
            inner.signals.borrow_mut().push(signal);
        });
    }

    pub fn every(&self, seconds: u32) {
        self.refresh();
        let weak = self.weak();
        glib::timeout_add_seconds_local(seconds, move || {
            let Some(this) = weak() else {
                return glib::ControlFlow::Break;
            };
            this.poll();
            glib::ControlFlow::Continue
        });
    }

    pub fn while_mapped(&self, owner: &impl IsA<gtk4::Widget>, seconds: u32) {
        let activity = Activity::default();
        activity.attach(owner);
        self.while_active(&activity, seconds);
    }

    pub fn while_active(&self, activity: &Activity, seconds: u32) {
        let timer = RefCell::new(None::<glib::SourceId>);
        let this = self.clone();
        activity.listen(move |active| {
            if let Some(id) = timer.take() {
                id.remove();
            }
            if !active {
                return;
            }
            this.refresh();
            let weak = this.weak();
            timer.replace(Some(glib::timeout_add_seconds_local(seconds, move || {
                let Some(this) = weak() else {
                    return glib::ControlFlow::Break;
                };
                this.poll();
                glib::ControlFlow::Continue
            })));
        });
    }
}

// No shell or unbounded waits. nmcli's translated statuses cannot be parsed
// reliably unless the locale is fixed. Keep SSIDs and device names as UTF-8.
pub fn spawn(args: &[&str]) -> Option<gio::Subprocess> {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.setenv("LC_ALL", "C.UTF-8", true);
    let argv: Vec<_> = args.iter().map(OsStr::new).collect();
    launcher.spawn(&argv).ok()
}

pub async fn command(args: &[&str]) -> Option<String> {
    command_timeout(args, 4).await
}

pub async fn command_timeout(args: &[&str], seconds: u64) -> Option<String> {
    let child = spawn(args)?;
    let limit = Duration::from_secs(seconds);
    match glib::future_with_timeout(limit, child.communicate_utf8_future(None)).await {
        Ok(Ok((stdout, _))) if child.is_successful() => Some(
            stdout
                .unwrap_or_default()
                .trim_end_matches(['\r', '\n'])
                .to_owned(),
        ),
        Ok(_) => None,
        Err(_) => {
            child.force_exit();
            let _ = child.wait_future().await;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(task: impl Future<Output = ()>) {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    glib::future_with_timeout(Duration::from_secs(4), task)
                        .await
                        .unwrap();
                })
            })
            .unwrap();
    }

    async fn drain<T: Clone + PartialEq + 'static>(data: &Monitor<T>) {
        while data.0.busy.get() {
            glib::timeout_future(Duration::from_millis(1)).await;
        }
    }

    #[test]
    fn canvas_and_popup_share_one_subscription_until_both_are_hidden() {
        let visibility = Activity::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        let transitions = log.clone();
        visibility.listen(move |v| transitions.borrow_mut().push(*v));
        visibility.mapped(true);
        visibility.set_local(true);
        visibility.set_outside(true);
        visibility.mapped(false);
        assert_eq!(*log.borrow(), [false, true]);
        visibility.set_local(false);
        assert_eq!(*log.borrow(), [false, true, false]);
    }

    #[test]
    fn refresh_only_while_mapped_and_in_view() {
        let exposure = Activity::default();
        let events = Rc::new(RefCell::new(vec![]));
        let active = exposure.check();
        let sink = events.clone();
        exposure.listen(move |enabled| sink.borrow_mut().push(*enabled));
        exposure.mapped(true);
        assert!(active());
        exposure.set_outside(true);
        exposure.set_outside(true);
        assert!(!active());
        exposure.mapped(false);
        exposure.set_outside(false);
        exposure.mapped(true);
        exposure.mapped(false);
        assert_eq!(*events.borrow(), [false, true, false, true, false]);
        drop(exposure);
        assert!(!active());
    }

    #[test]
    fn bursts_coalesce_and_stale_data_does_not_reach_listeners() {
        run(async {
            let calls = Rc::new(Cell::new(0));
            let counter = calls.clone();
            let monitor = Monitor::new(move || {
                counter.set(counter.get() + 1);
                std::future::ready(counter.get())
            });
            let events = Rc::new(RefCell::new(Vec::new()));
            let sink = events.clone();
            monitor.listen(move |v| sink.borrow_mut().push(*v));
            for _ in 0..64 {
                monitor.refresh();
            }
            drain(&monitor).await;
            assert_eq!(calls.get(), 2);
            assert_eq!(*events.borrow(), [2]);
            // Identical data is not a change, including values published by a slider.
            monitor.publish(2);
            assert_eq!(*events.borrow(), [2]);
            let late = Rc::new(Cell::new(0));
            let result = late.clone();
            monitor.listen(move |v| result.set(*v));
            assert_eq!(late.get(), 2);
        });
    }

    #[test]
    fn disabled_sources_ignore_device_events_and_resume_only_once() {
        run(async {
            let calls = Rc::new(Cell::new(0));
            let counter = calls.clone();
            let monitor = Monitor::new(move || {
                counter.set(counter.get() + 1);
                std::future::ready(counter.get())
            });
            monitor.set_enabled(false);
            monitor.poll();
            monitor.refresh();
            drain(&monitor).await;
            assert_eq!(calls.get(), 0);
            for _ in 0..4 {
                monitor.set_enabled(true);
            }
            drain(&monitor).await;
            assert_eq!(monitor.current(), Some(1));
        });
    }

    #[test]
    fn writes_win_over_in_flight_reads_then_resync_to_hardware() {
        run(async {
            let monitor = Monitor::new(|| async { 17 });
            monitor.refresh();
            monitor.pause();
            monitor.publish(45);
            monitor.poll();
            drain(&monitor).await;
            assert_eq!(monitor.current(), Some(45));
            monitor.resume();
            drain(&monitor).await;
            assert_eq!(monitor.current(), Some(17));
        });
    }

    #[test]
    fn polling_cannot_starve_a_slow_reader_or_revive_a_dropped_one() {
        run(async {
            let monitor = Monitor::new(|| async { 80 });
            let refresh = monitor.refresher();
            let owner = monitor.weak();
            let button = owner.clone();
            monitor.listen(move |v| assert_eq!(button().unwrap().current(), Some(*v)));
            monitor.poll();
            monitor.poll();
            assert!(!monitor.0.again.get());
            drain(&monitor).await;
            assert_eq!(monitor.current(), Some(80));
            let weak = Rc::downgrade(&monitor.0);
            drop(monitor);
            refresh();
            assert!(owner().is_none());
            assert!(weak.upgrade().is_none());
        });
    }

    #[test]
    fn external_commands_are_bounded_and_arguments_are_literal() {
        run(async {
            let ssid = "a:' $HOME; *  ";
            assert_eq!(
                command(&["printf", "%s", ssid]).await.as_deref(),
                Some(ssid)
            );
            assert_eq!(command(&["false"]).await, None);
            assert_eq!(
                command(&["/definitely-not-installed-menyazaebalibari-bar-test"]).await,
                None
            );
            assert_eq!(command_timeout(&["sleep", "8"], 0).await, None);
        });
    }
}
