//! Screen-space hints for the overview. One click-through layer per zoomed
//! output. No surface/buffer is kept mapped while working at normal scale.
use super::super::{PICK_LIMIT, Snapshot, viewport};
use super::{
    Icons, MapWindow, MiniMap, Rect,
    navigation::{Navigation, View},
    neighbors::Arrows,
    picker::Picker,
    window_rect,
};
use gtk::{cairo, gdk, prelude::*};
use gtk4 as gtk;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) mod hud;

const FRAME_ZOOM: f64 = 0.62;
const BADGE_ZOOM: f64 = PICK_LIMIT + 0.07;
const BADGE_AND_MARKER_HEIGHT: f64 = 64.;

pub(in super::super) struct Overviews {
    app: gtk::Application,
    icons: Icons,
    layers: HashMap<String, Surface>,
    navigation: Navigation,
}

struct Surface {
    window: gtk::ApplicationWindow,
    area: gtk::DrawingArea,
    scene: Rc<RefCell<Scene>>,
}

#[derive(Default)]
struct Scene {
    active: bool,
    searching: bool,
    zoom: f64,
    center: [f64; 2],
    windows: Vec<MapWindow>,
    pinned: Vec<Rect>,
    rail: f64,
    has_map: bool,
    picker: Picker,
    arrows: Arrows,
}

impl Overviews {
    pub(in super::super) fn install(
        app: &gtk::Application,
        icons: Icons,
        maps: [MiniMap; 2],
    ) -> Rc<RefCell<Self>> {
        let manager = Rc::new(RefCell::new(Self {
            app: app.clone(),
            icons,
            layers: HashMap::new(),
            navigation: Navigation::install(app),
        }));
        let action = gtk::gio::SimpleAction::new("pick-window", Some(gtk::glib::VariantTy::STRING));
        let weak = Rc::downgrade(&manager);
        action.connect_activate(move |_, param| {
            let Some(manager) = weak.upgrade() else {
                return;
            };
            let manager = manager.borrow();
            if let Some(layer) = manager
                .layers
                .values()
                .find(|s| s.scene.borrow().picker.active())
            {
                layer.scene.borrow().picker.close();
                return;
            }
            let Some(layer) = param
                .and_then(|v| v.str())
                .and_then(|name| manager.layers.get(name))
            else {
                return;
            };
            let scene = layer.scene.borrow();
            let cfg = crate::config::current();
            if cfg.overview.enabled
                && cfg.overview.letters
                && layer.window.is_visible()
                && scene.zoom < PICK_LIMIT
                && let Some(m) = layer.window.monitor()
            {
                let g = m.geometry();
                let position = hud::picker_position(&scene, g.width() as f64, g.height() as f64);
                scene.picker.toggle(
                    &manager.app,
                    &m,
                    (&layer.area, &maps),
                    &scene.windows,
                    position,
                    manager.icons.clone(),
                );
            }
        });
        app.add_action(&action);

        // Super shortcuts are consumed by DriftWM even when a layer owns
        // the keyboard. Apply them to the same preview as the bare keys.
        let action =
            gtk::gio::SimpleAction::new("picker-command", Some(gtk::glib::VariantTy::STRING));
        let weak = Rc::downgrade(&manager);
        action.connect_activate(move |_, param| {
            let Some(manager) = weak.upgrade() else {
                return;
            };
            let Some(command) = param.and_then(|v| v.str()) else {
                return;
            };
            if let Some(picker) = manager
                .borrow()
                .layers
                .values()
                .map(|layer| layer.scene.borrow().picker.clone())
                .find(|picker| picker.active())
            {
                picker.command(command);
            }
        });
        app.add_action(&action);

        manager
    }

    pub(in super::super) fn update(
        &mut self,
        display: &gdk::Display,
        state: &Snapshot,
        rail: &gdk::Monitor,
        floating: bool,
    ) {
        let cfg = crate::config::current();
        let monitors = display.monitors();
        let mut active = HashMap::new();
        let outputs = if cfg.overview.enabled {
            monitors.n_items()
        } else {
            0
        };
        for i in 0..outputs {
            let Some(m) = monitors
                .item(i)
                .and_then(|m| m.downcast::<gdk::Monitor>().ok())
            else {
                continue;
            };
            let name = m.connector().unwrap_or_default().to_string();
            if state.fullscreen.contains_key(&name)
                || (monitors.n_items() > 1 && !state.views.contains_key(&name))
            {
                continue;
            }
            let g = m.geometry();
            let size = [f64::from(g.width()), f64::from(g.height())];
            let Some(c) = viewport(state, &name, size) else {
                continue;
            };
            let zoom = size[0] / c.viewport[0];
            if !(0.0..FRAME_ZOOM).contains(&zoom) || state.windows.is_empty() {
                continue;
            }
            let layer = self
                .layers
                .entry(name.clone())
                .or_insert_with(|| Surface::new(&self.app, &m, self.icons.clone()));
            let pinned = state
                .pinned
                .iter()
                .filter(|(out, _, _)| *out == name)
                .map(|(_, pos, sz)| Rect {
                    x: (size[0] - sz[0] as f64) / 2. + pos[0] as f64,
                    y: (size[1] - sz[1] as f64) / 2. - pos[1] as f64,
                    w: sz[0] as f64,
                    h: sz[1] as f64,
                })
                .collect();
            let mut scene = layer.scene.borrow_mut();
            if zoom >= PICK_LIMIT || !cfg.overview.letters {
                scene.picker.close();
            }
            let has_map = m == *rail && floating;
            let rail = if m == *rail {
                f64::from(cfg.bar.inset())
            } else {
                0.0
            };
            let view = View {
                size,
                rail,
                left: cfg.bar.position == crate::config::Side::Left,
            };
            *scene = Scene {
                active: state.active_output.as_ref() == Some(&name),
                searching: state.layers.search && state.active_output.as_ref() == Some(&name),
                picker: scene.picker.clone(),
                arrows: view.arrows(state, &name),
                zoom,
                center: c.center,
                windows: state.windows.clone(),
                pinned,
                rail,
                has_map,
            };
            if scene.picker.active() {
                let position = hud::picker_position(&scene, size[0], size[1]);
                scene.picker.sync(&scene.windows, position);
            }
            drop(scene);
            if layer.window.monitor().as_ref() != Some(&m) {
                layer.window.set_monitor(Some(&m));
            }
            layer.window.set_visible(true);
            layer.area.queue_draw();
            active.insert(name, view);
        }
        self.layers.retain(|name, layer| {
            if active.contains_key(name) {
                return true;
            }
            // Keep the object through a zoom transition, release unplugged outputs.
            layer.scene.borrow().picker.close();
            layer.window.set_visible(false);
            if layer.window.monitor().is_some_and(|m| m.is_valid()) {
                return true;
            }
            layer.window.destroy();
            false
        });
        self.navigation.update(active, state);
    }
}

impl Surface {
    fn new(app: &gtk::Application, monitor: &gdk::Monitor, icons: Icons) -> Self {
        let window = gtk::ApplicationWindow::new(app);
        window.set_decorated(false);
        window.set_focusable(false);
        window.set_can_target(false);
        window.add_css_class("drift-overview");
        window.init_layer_shell();
        window.set_namespace(Some("menyazaebalibari-overview"));
        window.set_monitor(Some(monitor));
        window.set_layer(Layer::Top);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(-1);
        for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            window.set_anchor(edge, true);
        }
        // Wayland must pass pointer, trackpad and touch events straight through.
        window.connect_realize(|w| {
            if let Some(surface) = w.surface() {
                surface.set_input_region(&cairo::Region::create());
            }
        });
        let area = gtk::DrawingArea::new();
        area.set_can_target(false);
        let scene = Rc::new(RefCell::new(Scene::default()));
        let data = scene.clone();
        area.set_draw_func(move |_, cr, width, height| {
            data.borrow().draw(cr, width as f64, height as f64, &icons);
        });
        window.set_child(Some(&area));
        Self {
            window,
            area,
            scene,
        }
    }
}

impl Scene {
    fn left_inset(&self, cfg: &crate::config::Config) -> f64 {
        if cfg.bar.position == crate::config::Side::Left {
            self.rail
        } else {
            0.
        }
    }

    // DriftWM reports the visible frame centre, Y up. Pinned windows already
    // use screen coordinates and do not participate in this transform.
    fn project(&self, win: &MapWindow, width: f64, height: f64) -> Rect {
        let r = window_rect(win);
        Rect {
            x: width / 2. + (r.x - self.center[0]) * self.zoom,
            y: height / 2. + (self.center[1] - r.y - r.h) * self.zoom,
            w: r.w * self.zoom,
            h: r.h * self.zoom,
        }
    }

    fn draw(&self, cr: &cairo::Context, width: f64, height: f64, icons: &Icons) {
        let cfg = crate::config::current();
        let options = &cfg.overview;
        cr.rectangle(
            self.left_inset(&cfg),
            0.,
            (width - self.rail).max(0.),
            height,
        );
        cr.clip();
        for r in &self.pinned {
            cr.rectangle(0., 0., width, height);
            cr.rectangle(r.x, r.y, r.w, r.h);
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            cr.clip();
        }
        if self.searching {
            crate::theme::rgba(cr, 0.035, 0.028, 0.016, 0.48);
            let _ = cr.paint();
            return;
        }
        let alpha = ((FRAME_ZOOM - self.zoom) / (FRAME_ZOOM - PICK_LIMIT)).clamp(0., 1.);
        let picking = self.picker.active();
        let preview = self.picker.preview();
        let current = |w: &MapWindow| {
            if picking {
                preview.is_some() && w.id == preview
            } else {
                w.focused
            }
        };
        let focused = self.windows.iter().find(|w| current(w));
        for w in self
            .windows
            .iter()
            .filter(|w| !current(w))
            .chain(self.windows.iter().filter(|w| current(w)))
        {
            let r = self.project(w, width, height);
            if r.x + r.w < 0.
                || r.x >= width
                || r.y + r.h < 0.
                || r.y >= height
                || r.w.min(r.h) < 7.
            {
                continue;
            }
            // The frame and its arrows switch in a single draw. Keep the
            // reachable neighbours readable without competing with the focus.
            let label = if picking {
                self.picker.label(w).unwrap_or_default()
            } else if options.arrows {
                self.arrows.label(w.id)
            } else {
                String::new()
            };
            let selected = current(w);
            let neighbor = !picking && !label.is_empty();
            if (picking || options.frames && focused.is_some()) && !selected {
                let shade = match (picking, label.is_empty()) {
                    (true, true) => 0.64,
                    (true, false) => 0.37,
                    (false, true) => 0.36,
                    (false, false) => 0.16,
                };
                cr.rectangle(r.x, r.y, r.w, r.h);
                crate::theme::rgba(cr, 0.035, 0.028, 0.016, shade * alpha);
                let _ = cr.fill();
            }
            if (options.frames || picking) && (selected || neighbor) {
                let pad = if selected { 2. } else { 0.8 };
                rounded(cr, r.x + pad, r.y + pad, r.w - 2. * pad, r.h - 2. * pad, 4.);
                if selected {
                    // Dark keyline against light windows and bright wallpaper.
                    cr.set_line_width(4.);
                    crate::theme::rgba(cr, 0.06, 0.04, 0.01, alpha * 0.9);
                    let _ = cr.stroke_preserve();
                    cr.set_line_width(2.5);
                    crate::theme::rgba(cr, 1., 0.82, 0.27, alpha);
                } else {
                    cr.set_line_width(1.2);
                    crate::theme::rgba(cr, 1., 0.78, 0.28, alpha * 0.65);
                }
                let _ = cr.stroke();
            }
            if options.window_titles
                && self.zoom < BADGE_ZOOM
                && (!picking || !label.is_empty())
                && r.w >= 38.
                && r.h >= 38.
                && (label.is_empty() || r.h >= BADGE_AND_MARKER_HEIGHT)
            {
                let opacity = ((BADGE_ZOOM - self.zoom) / (BADGE_ZOOM - PICK_LIMIT)).clamp(0., 1.);
                if opacity >= 1.0 {
                    draw_badge(cr, w, r, icons, selected);
                } else if cr.save().is_ok() {
                    // Limit the transient fade buffer to this badge, not the output.
                    cr.rectangle(r.x, r.y + 4., r.w, 32.);
                    cr.clip();
                    cr.push_group();
                    draw_badge(cr, w, r, icons, selected);
                    if cr.pop_group_to_source().is_ok() {
                        let _ = cr.paint_with_alpha(opacity);
                    }
                    let _ = cr.restore();
                }
            }
            if !label.is_empty() {
                draw_marker(cr, r, &label, picking);
            }
        }
        if options.hud
            && self.active
            && !picking
            && self.zoom < PICK_LIMIT
            && let Some(w) = focused
        {
            hud::draw(self, cr, w, [width, height], icons);
        }
    }
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let radius = radius.min(0.5 * w.min(h)).max(0.);
    let quarter = std::f64::consts::FRAC_PI_2;
    cr.new_sub_path();
    for (n, (a, b)) in [
        (x + w - radius, y + h - radius),
        (x + radius, y + h - radius),
        (x + radius, y + radius),
        (x + w - radius, y + radius),
    ]
    .into_iter()
    .enumerate()
    {
        cr.arc(a, b, radius, n as f64 * quarter, (n + 1) as f64 * quarter);
    }
    cr.close_path();
}

// Stroke the arrow ourselves: the font's arrows are small at fractional
// scale, and different fallback fonts give them different baselines.
fn arrow(cr: &cairo::Context, x: f64, y: f64, glyph: char) {
    let (dx, dy) = match glyph {
        '←' => (-1., 0.),
        '↑' => (0., -1.),
        '→' => (1., 0.),
        '↓' => (0., 1.),
        _ => return,
    };
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_line_width(1.9);
    cr.move_to(x - dx * 5., y - dy * 5.);
    cr.line_to(x + dx * 5., y + dy * 5.);
    cr.move_to(x + dy * 4.5 + dx * 0.5, y - dx * 4.5 + dy * 0.5);
    cr.line_to(x + dx * 5., y + dy * 5.);
    cr.line_to(x - dy * 4.5 + dx * 0.5, y + dx * 4.5 + dy * 0.5);
    let _ = cr.stroke();
}

fn draw_marker(cr: &cairo::Context, r: Rect, label: &str, letter: bool) {
    let h = if letter && r.h >= 68. { 26. } else { 21. };
    let count = label.chars().count();
    let w = 26. + 14. * count.saturating_sub(1) as f64;
    let cx = (r.x + r.w * 0.5).round();
    let cy = if r.h < BADGE_AND_MARKER_HEIGHT {
        (r.y + r.h * 0.5).round()
    } else {
        (r.y + r.h - h * 0.5 - 5.).round()
    };
    if cr.save().is_err() {
        return;
    }
    cr.translate(cx, cy);
    let scale = ((r.w - 2.) / w).min((r.h - 2.) / h).clamp(0.45, 1.);
    cr.scale(scale, scale);
    rounded(cr, -w * 0.5, -h * 0.5, w, h, 6.);
    cr.set_line_width(2.5);
    crate::theme::rgba(cr, 0.05, 0.03, 0.01, 0.9);
    let _ = cr.stroke_preserve();
    if letter {
        crate::theme::rgb(cr, 1., 0.82, 0.30);
        let _ = cr.fill();
        cr.select_font_face(
            &crate::config::current().theme.font,
            cairo::FontSlant::Normal,
            cairo::FontWeight::Bold,
        );
        cr.set_font_size(16.);
        if let Ok(e) = cr.text_extents(label) {
            cr.move_to(
                -e.width() / 2. - e.x_bearing(),
                -e.height() / 2. - e.y_bearing(),
            );
            crate::theme::rgb(cr, 0.095, 0.076, 0.041);
            let _ = cr.show_text(label);
        }
    } else {
        crate::theme::rgb(cr, 0.15, 0.115, 0.052);
        let _ = cr.fill_preserve();
        cr.set_line_width(1.25);
        crate::theme::rgb(cr, 1., 0.80, 0.24);
        let _ = cr.stroke();
        for (i, ch) in label.chars().enumerate() {
            arrow(cr, (i as f64 - (count - 1) as f64 * 0.5) * 14., 0., ch);
        }
    }
    let _ = cr.restore();
}

fn draw_badge(cr: &cairo::Context, w: &MapWindow, r: Rect, icons: &Icons, selected: bool) {
    let project = w.title.strip_suffix(" · nvim");
    let size = if project.is_some() && r.w < 180. {
        9.0
    } else {
        10.0
    };
    let max_chars = ((r.w - 42.) / (size * 0.61)).clamp(0., 28.) as usize;
    let label = if max_chars < 5 {
        String::new()
    } else if let Some(project) = project
        && w.title.chars().count() > max_chars
    {
        if project.chars().count() <= max_chars {
            project.to_owned()
        } else {
            let head = (max_chars - 1) / 2;
            let skip = project.chars().count() - (max_chars - head - 1);
            format!(
                "{}…{}",
                project.chars().take(head).collect::<String>(),
                project.chars().skip(skip).collect::<String>()
            )
        }
    } else {
        short_title(w, max_chars)
    };
    cr.select_font_face(
        &crate::config::current().theme.font,
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size(size);
    let mut tw = cr.text_extents(&label).map(|e| e.x_advance()).unwrap_or(0.);
    if tw + 42. >= r.w && tw > 0. {
        cr.set_font_size(size * (r.w - 43.) / tw);
        tw = cr.text_extents(&label).map(|e| e.x_advance()).unwrap_or(0.);
    }
    let text = !label.is_empty() && tw + 42. < r.w;
    let width = if text { 36. + tw } else { 28. };
    let x = (r.x + (r.w - width) * 0.5).round();
    let y = (r.y + 6.).round();
    rounded(cr, x, y, width, 28., 8.);
    if selected {
        crate::theme::rgb(cr, 1., 0.82, 0.32);
    } else {
        crate::theme::rgba(cr, 0.075, 0.062, 0.037, 0.96);
    }
    let _ = cr.fill_preserve();
    if selected {
        crate::theme::rgba(cr, 0.12, 0.085, 0.02, 0.92);
    } else {
        crate::theme::rgba(cr, 0.97, 0.79, 0.32, 0.38);
    }
    cr.set_line_width(1.);
    let _ = cr.stroke();
    icons.draw(
        cr,
        w,
        Rect {
            x: x + 4.,
            y: y + 4.,
            w: 20.,
            h: 20.,
        },
    );
    if text {
        cr.move_to(x + 28., y + 17.5);
        if selected {
            crate::theme::rgb(cr, 0.10, 0.064, 0.01);
        } else {
            crate::theme::rgb(cr, 0.99, 0.92, 0.76);
        }
        let _ = cr.show_text(&label);
    }
}

pub(super) fn short_title(w: &MapWindow, max: usize) -> String {
    let line = w.title.lines().next().unwrap_or("").trim();
    let s = if line.is_empty() {
        w.app_id.as_str()
    } else {
        line
    };
    let mut chars = s.chars().filter(|c| !c.is_control());
    let mut label = chars.by_ref().take(max).collect::<String>();
    if chars.next().is_some() && max > 0 {
        label.pop();
        label.push('…');
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sample() -> MapWindow {
        MapWindow {
            pid: None,
            id: Some(17),
            app_id: "kitty".into(),
            title: "Window 1\nLine 2".into(),
            position: [600, 100],
            size: [800, 600],
            focused: true,
        }
    }
    #[test]
    fn screen_frame_at_quarter_zoom() {
        let s = Scene {
            center: [200., -100.],
            zoom: 0.25,
            ..Default::default()
        };
        let r = s.project(&sample(), 1920., 1080.);
        assert_eq!((r.x, r.y, r.w, r.h), (960., 415., 200., 150.));
    }
    #[test]
    fn render_frame_and_badge_but_keep_rail_and_pins_clear() {
        for zoom in [0.25, 0.53] {
            let scene = Scene {
                active: true,
                searching: false,
                windows: vec![MapWindow {
                    size: [(200. / zoom) as i32, (150. / zoom) as i32],
                    ..sample()
                }],
                center: [600., 100.],
                zoom,
                rail: 100.,
                has_map: false,
                picker: Picker::default(),
                arrows: Arrows::default(),
                pinned: vec![Rect {
                    x: 0.,
                    y: 110.,
                    w: 100.,
                    h: 80.,
                }],
            };
            let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 320, 240).unwrap();
            let ctx = cairo::Context::new(&image).unwrap();
            scene.draw(&ctx, 320., 240., &Icons::default());
            ctx.status().unwrap();
            drop(ctx);
            let data = image.data().unwrap();
            let painted = |x: usize, y: usize| {
                let i = 4 * (320 * y + x);
                data[i..i + 4].iter().any(|c| *c > 0)
            };
            let top = 45;
            assert!(painted(160, top + 1));
            assert!(painted(160, top + 18));
            assert!(!painted(160, 120));
            assert!(!painted(240, top + 1));
            assert!(!painted(61, 120));
            assert!(!painted(0, 0));
        }
    }

    #[test]
    fn overview_titles_are_short_single_lines() {
        assert_eq!(short_title(&sample(), 10), "Window 1");
        assert_eq!(short_title(&sample(), 5), "Wind…");
    }
}
