//! A single editor layer. Changes are previewed in the running widgets, and
//! written only on explicit save. Closing restores the newest valid file.
mod controls;
mod forms;
mod modules;
mod profiles;

use crate::config::{self, Config, file};
use controls::{label, line, stack};
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Editor = Rc<Session>;
type Page = fn(&Editor, &gtk::Box, &Config);
const PAGES: [(&str, &str, Page); 7] = [
    ("Appearance", "applications-graphics-symbolic", forms::theme),
    ("Panel", "view-dual-symbolic", forms::bar),
    ("Modules", "view-list-symbolic", modules::build),
    ("Minimap", "mark-location-symbolic", forms::map),
    ("Window overview", "view-grid-symbolic", forms::overview),
    (
        "Control center",
        "preferences-system-symbolic",
        forms::center,
    ),
    ("Profiles", "folder-symbolic", profiles::build),
];

struct Session {
    draft: RefCell<Config>,
    saved: RefCell<Config>,
    original: RefCell<Option<String>>,
    blocked: RefCell<Option<String>>,
    page: Cell<usize>,
    body: glib::WeakRef<gtk::ScrolledWindow>,
    status: gtk::Label,
    save: gtk::Button,
}

impl Session {
    fn message(&self, text: &str, error: bool) {
        let msg = text.lines().next().unwrap_or_default();
        self.status.set_text(msg);
        self.status.set_tooltip_text(Some(text));
        crate::util::class(&self.status, "error", error);
    }

    fn edit(&self, change: impl FnOnce(&mut Config)) {
        let mut draft = self.draft.borrow_mut();
        change(&mut draft);
        if let Err(e) = draft.validate() {
            self.message(&e, true);
            self.save.set_sensitive(false);
            return;
        }
        let dirty = *draft != *self.saved.borrow() || self.original.borrow().is_none();
        config::apply(draft.clone());
        if let Some(reason) = self.blocked.borrow().as_ref() {
            self.message(reason, true);
            self.save.set_sensitive(false);
            return;
        }
        self.save.set_sensitive(dirty);
        self.message(
            if dirty {
                "Preview · unsaved changes"
            } else {
                "No changes"
            },
            false,
        );
    }

    fn disk_changed(self: &Editor) {
        let text = file::read(&file::path());
        if let Ok(disk) = &text
            && *disk == *self.original.borrow()
            && self.blocked.borrow().is_none()
        {
            return; // The editor's own atomic save.
        }
        if *self.draft.borrow() == *self.saved.borrow() {
            match self.restore() {
                Ok(()) => {
                    self.show(self.page.get());
                    return;
                }
                Err(e) => self.blocked.replace(Some(e)),
            };
        } else {
            self.blocked.replace(Some(
                "The file changed elsewhere. Export your draft or click Revert.".into(),
            ));
        }
        self.edit(|_| {});
    }

    fn commit(&self) -> Result<(), String> {
        let draft = self.draft.borrow();
        let old = self.original.borrow().clone();
        let text = file::patch(old.as_deref(), &draft)?;
        file::save(&file::path(), old.as_deref(), &text)?;
        self.original.replace(Some(text));
        self.saved.replace(draft.clone());
        config::apply(draft.clone());
        self.save.set_sensitive(false);
        self.message("Settings saved", false);
        Ok(())
    }

    fn restore(&self) -> Result<(), String> {
        let disk = file::read(&file::path())?;
        let cfg = Config::parse(disk.as_deref().unwrap_or(""))?;
        self.blocked.take();
        self.original.replace(disk);
        self.saved.replace(cfg.clone());
        self.draft.replace(cfg.clone());
        config::apply(cfg);
        self.save.set_sensitive(self.original.borrow().is_none());
        self.message("Settings reloaded", false);
        Ok(())
    }

    fn show(self: &Editor, page: usize) {
        let Some(body) = self.body.upgrade() else {
            return;
        };
        let (title, _, build) = PAGES[page];
        let form = stack(14, "editor-page");
        form.append(&label(title, "editor-title"));
        build(self, &form, &self.draft.borrow());
        let keep = self.page.replace(page) == page;
        let scroll = body.vadjustment();
        let offset = if keep { scroll.value() } else { 0. };
        body.set_child(Some(&form));
        scroll.set_value(offset);
    }
}

pub fn install(app: &gtk::Application) {
    let action = gio::SimpleAction::new("settings", None);
    let weak = app.downgrade();
    let current = glib::WeakRef::<gtk::ApplicationWindow>::new();
    let active = Rc::new(RefCell::new(std::rc::Weak::<Session>::new()));
    let editor = active.clone();
    action.connect_activate(move |_, _| {
        if let Some(app) = weak.upgrade() {
            if let Some(window) = current.upgrade() {
                window.present();
                return;
            }
            if app.has_action("picker-command") {
                app.activate_action("picker-command", Some(&"Close".to_variant()));
            }
            let (window, session) = open(&app);
            editor.replace(Rc::downgrade(&session));
            current.set(Some(&window));
            window.present();
        }
    });
    app.add_action(&action);

    let reload = gio::SimpleAction::new("reload", None);
    reload.connect_activate(move |_, _| {
        if let Some(s) = active.borrow().upgrade() {
            s.disk_changed();
        } else {
            file::reload();
        }
    });
    app.add_action(&reload);
    file::watch(move || reload.activate(None));
}

fn open(app: &gtk::Application) -> (gtk::ApplicationWindow, Editor) {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("mzb Settings")
        .decorated(false)
        .build();
    window.init_layer_shell();
    window.set_namespace(Some("menyazaebalibari-bar-settings"));
    window.set_layer(Layer::Overlay);
    // Route Escape and Ctrl+S here even when launched entirely from the keyboard.
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.set_exclusive_zone(-1);
    window.add_css_class("editor");
    let display = WidgetExt::display(&window);
    let area = display
        .monitors()
        .item(0)
        .and_downcast::<gdk::Monitor>()
        .map(|m| m.geometry());
    let (w, h) = area.map_or((820, 612), |r| {
        (
            (r.width() - 48).clamp(400, 820),
            (r.height() - 48).clamp(320, 612),
        )
    });
    window.set_default_size(w, h);

    let root = stack(0, "editor-shell");
    let main = line(0);
    let sidebar = stack(5, "editor-sidebar");
    let brand = line(10);
    let logo = gtk::Image::from_icon_name("preferences-system-symbolic");
    logo.set_pixel_size(18);
    brand.append(&logo);
    brand.append(&label("mzb Settings", "editor-brand"));
    brand.add_css_class("editor-brand-row");
    sidebar.append(&brand);
    let nav = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .child(&sidebar)
        .vexpand(true)
        .build();
    main.append(&nav);
    let body = gtk::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .build();
    main.append(&body);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&main));
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("editor-icon");
    close.set_halign(gtk::Align::End);
    close.set_valign(gtk::Align::Start);
    close.set_margin_end(18);
    close.set_margin_top(17);
    close.set_tooltip_text(Some("Close and discard unsaved changes · Esc"));
    let weak = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            w.close()
        }
    });
    overlay.add_overlay(&close);
    root.append(&overlay);
    let foot = line(10);
    foot.add_css_class("editor-foot");
    let status = label("Live preview", "editor-note");
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_hexpand(true);
    foot.append(&status);
    let reset = gtk::Button::with_label("Revert");
    reset.set_tooltip_text(Some("Reload settings from disk"));
    foot.append(&reset);
    let save = gtk::Button::with_label("Save");
    save.add_css_class("editor-primary");
    save.set_tooltip_text(Some("Save to config.toml · Ctrl+S"));
    foot.append(&save);
    root.append(&foot);
    window.set_child(Some(&root));

    let loaded = file::read(&file::path());
    let original = loaded.clone().unwrap_or_default();
    let disk = loaded.and_then(|text| Config::parse(text.as_deref().unwrap_or("")));
    let cfg = disk
        .clone()
        .unwrap_or_else(|_| (*config::current()).clone());
    config::apply(cfg.clone());
    save.set_sensitive(disk.is_ok() && original.is_none());
    let session = Rc::new(Session {
        draft: RefCell::new(cfg.clone()),
        saved: RefCell::new(cfg),
        original: RefCell::new(original),
        blocked: RefCell::new(disk.clone().err()),
        page: Cell::new(0),
        body: body.downgrade(),
        status,
        save: save.clone(),
    });
    if let Err(error) = disk {
        session.message(&error, true);
    }
    let mut first = None;
    for (page, (name, icon, _)) in PAGES.iter().enumerate() {
        let btn = gtk::ToggleButton::new();
        btn.add_css_class("editor-nav");
        let caption = line(10);
        caption.append(&gtk::Image::from_icon_name(icon));
        caption.append(&label(name, "editor-name"));
        btn.set_child(Some(&caption));
        if page == 0 {
            btn.set_active(true);
            first = Some(btn.clone());
        } else {
            btn.set_group(first.as_ref());
        }
        let s = session.clone();
        btn.connect_toggled(move |b| {
            if b.is_active() {
                s.show(page)
            }
        });
        sidebar.append(&btn);
    }
    let version = label(
        concat!("menyazaebalibari  ", env!("CARGO_PKG_VERSION")),
        "editor-version",
    );
    version.set_vexpand(true);
    version.set_valign(gtk::Align::End);
    sidebar.append(&version);
    session.show(0);

    let s = Rc::downgrade(&session);
    save.connect_clicked(move |_| {
        if let Some(s) = s.upgrade()
            && let Err(e) = s.commit()
        {
            s.message(&e, true);
        }
    });
    let s = session.clone();
    reset.connect_clicked(move |_| {
        if let Err(e) = s.restore() {
            s.message(&e, true);
        } else {
            s.show(s.page.get());
        }
    });
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::Escape {
            if let Some(w) = weak.upgrade() {
                w.close()
            }
        } else if mods.contains(gdk::ModifierType::CONTROL_MASK) && key.to_lower() == gdk::Key::s {
            if save.is_sensitive() {
                save.emit_clicked()
            }
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    let closing = session.clone();
    window.connect_close_request(move |w| {
        w.set_keyboard_mode(KeyboardMode::None);
        if closing.restore().is_err() {
            config::apply(closing.saved.borrow().clone());
        }
        glib::Propagation::Proceed
    });
    (window, session)
}
