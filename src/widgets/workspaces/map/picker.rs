//! Letter navigation is opt-in. Only the small prompt owns the keyboard, and
//! only until the matching key release, Escape, a zoom-in or the timeout.
use super::{super::pick, Icons, MapWindow, MiniMap, Rect, overview::hud};
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

mod selection;
use selection::Selection;

const KEYS: &[u8] = b"ASDFGHJKLQWERTYUIOPZXCVBNM";

fn choices(windows: &[MapWindow]) -> Vec<(String, MapWindow)> {
    let mut list: Vec<_> = windows.iter().filter(|w| w.id.is_some()).collect();
    // The compositor changes z-order when focus moves. Freeze a spatial order
    // for the whole selection, even when a window opens or closes.
    list.sort_by_key(|w| (std::cmp::Reverse(w.position[1]), w.position[0], w.id));
    let digits = list.len().saturating_sub(1).max(1).ilog(KEYS.len()) + 1;
    list.into_iter()
        .enumerate()
        .map(|(mut index, window)| {
            let mut word = vec![KEYS[0]; digits as usize];
            for digit in word.iter_mut().rev() {
                *digit = KEYS[index % KEYS.len()];
                index /= KEYS.len();
            }
            (String::from_utf8(word).unwrap(), window.clone())
        })
        .collect()
}

#[derive(Default, Clone)]
pub(super) struct Picker(Rc<RefCell<Option<Session>>>);

enum Commit {
    Letter(char),
    Window(u64),
}

struct Session {
    prompt: gtk::ApplicationWindow,
    position: Rect,
    selection: Selection,
    pressed: Option<(u32, Commit)>,
    area: glib::WeakRef<gtk::DrawingArea>,
    maps: [MiniMap; 2],
    last_input: Instant,
}

impl Session {
    fn place(&mut self, r: Rect) {
        self.position = r;
        self.prompt.set_margin(Edge::Top, r.y as i32);
        self.prompt.set_margin(Edge::Left, r.x as i32);
        self.prompt.set_default_size(r.w as i32, r.h as i32);
    }

    fn redraw(&self) {
        for map in &self.maps {
            map.preview(self.selection.current);
        }
        if let Some(area) = self.area.upgrade() {
            area.queue_draw();
        }
        if let Some(child) = self.prompt.child() {
            child.queue_draw();
        }
    }
}

impl Picker {
    pub(super) fn active(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub(super) fn preview(&self) -> Option<u64> {
        self.0.borrow().as_ref()?.selection.current
    }

    pub(super) fn sync(&self, windows: &[MapWindow], position: Rect) {
        let empty = {
            let mut slot = self.0.borrow_mut();
            let Some(s) = slot.as_mut() else { return };
            s.selection.sync(windows);
            if position != s.position {
                s.place(position);
            }
            s.redraw();
            s.selection.current.is_none()
        };
        if empty {
            self.close();
        }
    }

    pub(super) fn label(&self, window: &MapWindow) -> Option<String> {
        self.0
            .borrow()
            .as_ref()?
            .selection
            .label(window.id)
            .map(str::to_owned)
    }

    pub(super) fn command(&self, command: &str) {
        if command == "Close" {
            self.close();
            return;
        }
        let target = {
            let mut slot = self.0.borrow_mut();
            let Some(s) = slot.as_mut() else { return };
            if s.pressed.is_some() {
                return;
            }
            s.last_input = Instant::now();
            if command == "Confirm" {
                s.selection.selected().cloned()
            } else {
                match command {
                    "left" | "up" | "right" | "down" => s.selection.step(command),
                    "Back" => s.selection.back(),
                    _ => return,
                }
                s.redraw();
                None
            }
        };
        if let Some(w) = target {
            self.close();
            pick(&w, true);
        }
    }

    pub(super) fn close(&self) {
        let session = self.0.borrow_mut().take();
        if let Some(s) = session {
            for map in &s.maps {
                map.preview(None);
            }
            if s.prompt.is_layer_window() {
                s.prompt.set_keyboard_mode(KeyboardMode::None);
            }
            s.prompt.destroy();
            WidgetExt::display(&s.prompt).flush();
            if let Some(area) = s.area.upgrade() {
                area.queue_draw();
            }
        }
    }

    fn controller(&self, select: impl Fn(&MapWindow) + 'static) -> gtk::EventControllerKey {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&self.0);
        controller.connect_key_pressed(move |controller, key, code, mods| {
            let Some(state) = weak.upgrade() else {
                return glib::Propagation::Stop;
            };
            if key == gdk::Key::Escape {
                Picker(state).close();
            } else if let Some(s) = state.borrow_mut().as_mut() {
                s.last_input = Instant::now();
                if s.pressed.is_none()
                    && !mods.intersects(
                        gdk::ModifierType::CONTROL_MASK
                            | gdk::ModifierType::ALT_MASK
                            | gdk::ModifierType::SUPER_MASK,
                    )
                {
                    use gdk::Key;
                    match key {
                        Key::Left => s.selection.step("left"),
                        Key::Right => s.selection.step("right"),
                        Key::Up => s.selection.step("up"),
                        Key::Down => s.selection.step("down"),
                        Key::Tab | Key::ISO_Left_Tab => s.selection.cycle(
                            key == Key::ISO_Left_Tab
                                || mods.contains(gdk::ModifierType::SHIFT_MASK),
                        ),
                        Key::BackSpace => s.selection.back(),
                        Key::Return | Key::KP_Enter => {
                            s.pressed = s.selection.current.map(|id| (code, Commit::Window(id)));
                        }
                        _ => {
                            // If this layout has no Latin symbol, try the same physical
                            // key in another configured keyboard group.
                            let letter = key
                                .to_unicode()
                                .filter(char::is_ascii_alphabetic)
                                .or_else(|| {
                                    controller
                                        .widget()?
                                        .display()
                                        .map_keycode(code)?
                                        .into_iter()
                                        .filter_map(|(_, key)| key.to_unicode())
                                        .find(char::is_ascii_alphabetic)
                                });
                            s.pressed =
                                letter.map(|c| (code, Commit::Letter(c.to_ascii_uppercase())));
                        }
                    }
                    s.redraw();
                }
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(&self.0);
        controller.connect_key_released(move |_, _, code, _| {
            let Some(state) = weak.upgrade() else { return };
            let target = {
                let mut slot = state.borrow_mut();
                let Some(s) = slot.as_mut() else { return };
                if !s
                    .pressed
                    .as_ref()
                    .is_some_and(|(pressed, _)| *pressed == code)
                {
                    return;
                }
                let Some((_, action)) = s.pressed.take() else {
                    return;
                };
                let target = match action {
                    Commit::Letter(letter) => s.selection.type_letter(letter),
                    Commit::Window(id) => {
                        s.selection.selected().filter(|w| w.id == Some(id)).cloned()
                    }
                };
                if target.is_none() {
                    s.redraw();
                }
                target
            };
            if let Some(w) = target {
                Picker(state).close();
                select(&w);
            }
        });
        controller
    }

    pub(super) fn toggle(
        &self,
        app: &gtk::Application,
        monitor: &gdk::Monitor,
        (area, maps): (&gtk::DrawingArea, &[MiniMap; 2]),
        windows: &[MapWindow],
        position: Rect,
        icons: Icons,
    ) {
        if self.active() {
            self.close();
            return;
        }
        let selection = Selection::new(windows);
        if selection.current.is_none() {
            return;
        }
        let prompt = gtk::ApplicationWindow::new(app);
        prompt.init_layer_shell();
        prompt.set_namespace(Some("menyazaebalibari-window-picker"));
        prompt.set_layer(Layer::Overlay);
        prompt.set_monitor(Some(monitor));
        prompt.set_keyboard_mode(KeyboardMode::Exclusive);
        prompt.set_exclusive_zone(-1);
        prompt.set_anchor(Edge::Left, true);
        prompt.set_anchor(Edge::Top, true);
        prompt.add_css_class("drift-overview");
        prompt.set_decorated(false);
        prompt.connect_realize(|w| {
            if let Some(surface) = w.surface() {
                surface.set_input_region(&gtk::cairo::Region::create());
            }
        });
        let strip = gtk::DrawingArea::new();
        let weak = Rc::downgrade(&self.0);
        strip.set_draw_func(move |_, cr, width, _| {
            let Some(state) = weak.upgrade() else { return };
            let slot = state.borrow();
            let Some(s) = slot.as_ref() else { return };
            let Some(selected) = s.selection.selected() else {
                return;
            };
            let hint = match (s.selection.digits(), s.selection.prefix.as_str()) {
                (1, _) => "Press the letter on a window".to_owned(),
                (n, "") => format!("Type the {n}-letter code"),
                (_, typed) => format!("Code  {typed}…"),
            };
            hud::draw_picker(cr, selected, width, &icons, &hint);
        });
        prompt.set_child(Some(&strip));
        let controller = self.controller(|w| pick(w, true));
        prompt.add_controller(controller);
        let mut session = Session {
            prompt: prompt.clone(),
            position,
            selection,
            last_input: Instant::now(),
            pressed: None,
            area: area.downgrade(),
            maps: maps.clone(),
        };
        session.place(position);
        session.redraw();
        *self.0.borrow_mut() = Some(session);
        prompt.present();
        let weak = Rc::downgrade(&self.0);
        let window = prompt.downgrade();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if let (Some(state), Some(win)) = (weak.upgrade(), window.upgrade()) {
                let idle = state
                    .borrow()
                    .as_ref()
                    .filter(|s| s.prompt == win)
                    .map(|s| s.last_input.elapsed());
                if let Some(idle) = idle {
                    if idle < Duration::from_secs(crate::config::current().overview.timeout) {
                        return glib::ControlFlow::Continue;
                    }
                    Picker(state).close();
                }
            }
            glib::ControlFlow::Break
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hint_alphabet_has_every_english_letter_once() {
        let mut alphabet = KEYS.to_vec();
        alphabet.sort_unstable();
        assert_eq!(alphabet, b"ABCDEFGHIJKLMNOPQRSTUVWXYZ");
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn gtk_picker_selects_on_release_and_cancels_on_escape() {
        gtk::init().unwrap();
        let picker = Picker::default();
        let area = gtk::DrawingArea::new();
        let app = gtk::Application::builder()
            .application_id("org.menyazaebalibari.PickerTest")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gtk::gio::Cancellable::NONE).unwrap();
        for (sym, code, expected) in [
            (gdk::Key::a, 38u32, Some(42u64)),
            (gdk::Key::A, 38u32, Some(42u64)),
            (gdk::Key::Escape, 9u32, None),
            (gdk::Key::Return, 36u32, Some(74u64)),
            (gdk::Key::KP_Enter, 104u32, Some(74u64)),
        ] {
            let window = gtk::ApplicationWindow::new(&app);
            let selected = Rc::new(std::cell::Cell::new(None));
            let result = selected.clone();
            let controller = picker.controller(move |win| result.set(win.id));
            window.add_controller(controller.clone());
            let first = MapWindow {
                id: Some(42),
                pid: None,
                app_id: "kitty".into(),
                title: "test".into(),
                position: [0, 0],
                size: [900, 600],
                focused: true,
            };
            let second = MapWindow {
                id: Some(74),
                focused: false,
                position: [910, 0],
                ..first.clone()
            };
            let targets = Selection::new(&[first, second]);
            window.set_child(Some(&gtk::Label::new(None)));
            *picker.0.borrow_mut() = Some(Session {
                prompt: window.clone(),
                position: Rect {
                    x: 0.,
                    y: 0.,
                    w: 790.,
                    h: 50.,
                },
                selection: targets,
                last_input: Instant::now(),
                pressed: None,
                area: area.downgrade(),
                maps: Default::default(),
            });
            window.present();
            let flags = gdk::ModifierType::empty();
            if sym == gdk::Key::Return || sym == gdk::Key::KP_Enter {
                for (nav, keycode, id) in [
                    (gdk::Key::Right, 114u32, 74),
                    (gdk::Key::BackSpace, 22u32, 42),
                    (gdk::Key::Tab, 23u32, 74),
                    (gdk::Key::ISO_Left_Tab, 23u32, 42),
                    (gdk::Key::Right, 114u32, 74),
                ] {
                    let args: &[&dyn gtk::glib::value::ToValue] = &[&nav, &keycode, &flags];
                    assert!(controller.emit_by_name::<bool>("key-pressed", args));
                    controller.emit_by_name::<()>("key-released", args);
                    assert_eq!(picker.preview(), Some(id));
                    assert!(selected.get().is_none());
                    assert!(picker.active());
                }
            }
            let args: &[&dyn gtk::glib::value::ToValue] = &[&sym, &code, &flags];
            assert!(controller.emit_by_name::<bool>("key-pressed", args));
            assert!(selected.get().is_none());
            controller.emit_by_name::<()>("key-released", args);
            assert_eq!(selected.get(), expected);
            assert!(!picker.active());
        }
    }

    #[test]
    fn keys_stay_stable_across_focus_order_and_more_than_26_windows() {
        let mut windows: Vec<_> = (0..34)
            .map(|id| MapWindow {
                id: Some(id),
                pid: None,
                app_id: "kitty".into(),
                title: String::new(),
                position: [id as i64 * 100, 0],
                size: [90, 90],
                focused: false,
            })
            .collect();
        let single = choices(&windows[..17]);
        assert!(single.iter().all(|(word, _)| word.len() == 1));
        let many = choices(&windows);
        assert!(many.iter().all(|(word, _)| word.len() == 2));
        let unique: std::collections::HashSet<_> = many.iter().map(|(word, _)| word).collect();
        assert_eq!(unique.len(), windows.len());
        windows.reverse();
        assert_eq!(choices(&windows), many);
    }
}
