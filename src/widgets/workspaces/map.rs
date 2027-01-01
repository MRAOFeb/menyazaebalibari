use crate::util::icon_for_class;
use gtk4::prelude::*;
use gtk4::{cairo, gdk};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MapWindow {
    pub id: Option<u64>,
    pub pid: Option<u32>,
    pub app_id: String,
    pub title: String,
    pub position: [i64; 2],
    pub size: [i32; 2],
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Camera {
    pub center: [f64; 2],
    pub viewport: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

// DriftWM rounds down by integer division before flipping the Y axis.
// Both projections and navigation must use the same half-pixel correction.
fn center(w: &MapWindow) -> [f64; 2] {
    [
        w.position[0] as f64 + f64::from(w.size[0] & 1) * 0.5,
        w.position[1] as f64 - f64::from(w.size[1] & 1) * 0.5,
    ]
}

fn window_rect(window: &MapWindow) -> Rect {
    let w = window.size[0].max(1) as f64;
    let h = window.size[1].max(1) as f64;
    let [x, y] = center(window);
    Rect {
        x: x - w / 2.0,
        y: y - h / 2.0,
        w,
        h,
    }
}

fn camera_rect(camera: &Camera) -> Option<Rect> {
    let [w, h] = camera.viewport;
    let [x, y] = camera.center;
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return None;
    }
    Some(Rect {
        x: x - w / 2.0,
        y: y - h / 2.0,
        w,
        h,
    })
}

fn scene_bounds(windows: &[MapWindow], camera: Option<&Camera>) -> Rect {
    let mut bounds: Option<Rect> = None;
    for r in windows
        .iter()
        .map(window_rect)
        .chain(camera.and_then(camera_rect))
    {
        bounds = Some(match bounds {
            None => r,
            Some(b) => {
                let x = b.x.min(r.x);
                let y = b.y.min(r.y);
                Rect {
                    x,
                    y,
                    w: (b.x + b.w).max(r.x + r.w) - x,
                    h: (b.y + b.h).max(r.y + r.h) - y,
                }
            }
        });
    }
    bounds.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    })
}

struct Projection {
    bounds: Rect,
    scale: f64,
    x: f64,
    y: f64,
}

impl Projection {
    fn new(bounds: Rect, width: f64, height: f64) -> Self {
        let width = (width - 6.0).max(1.0);
        let height = (height - 6.0).max(1.0);
        let scale = (width / bounds.w).min(height / bounds.h);
        Self {
            bounds,
            scale,
            x: 3.0 + (width - bounds.w * scale) / 2.0,
            y: 3.0 + (height - bounds.h * scale) / 2.0,
        }
    }

    fn rect(&self, r: Rect) -> Rect {
        Rect {
            x: self.x + (r.x - self.bounds.x) * self.scale,
            y: self.y + (self.bounds.y + self.bounds.h - r.y - r.h) * self.scale,
            w: r.w * self.scale,
            h: r.h * self.scale,
        }
    }
}

const MAX_ICON_SIZE: i32 = 16;
const ICON_RASTER_SCALE: i32 = 3;
const FALLBACK_ICON: &str = "application-x-executable";

// Do not enlarge the picking area to fit an icon. On the rail, a window can
// be just 4×3 logical pixels. Its footprint and a gold focus mark suffice.
fn icon_rect(window: Rect) -> Option<Rect> {
    let size = (window.w.min(window.h) - 2.0).min(f64::from(MAX_ICON_SIZE));
    (size >= 6.).then_some(Rect {
        x: window.x + (window.w - size) / 2.0,
        y: window.y + (window.h - size) / 2.0,
        w: size,
        h: size,
    })
}

struct MapIcon {
    surface: cairo::ImageSurface,
    symbolic: bool,
}

impl MapIcon {
    fn load(theme: &gtk4::IconTheme, app_id: &str) -> Option<Self> {
        let name = icon_for_class(app_id);
        let raster_size = MAX_ICON_SIZE * ICON_RASTER_SCALE;
        let (paintable, symbolic) = if name.starts_with('/')
            && !name.contains('\0')
            && let Ok(pixbuf) =
                gdk_pixbuf::Pixbuf::from_file_at_scale(&name, raster_size, raster_size, true)
        {
            (
                gdk::Texture::for_pixbuf(&pixbuf).upcast::<gdk::Paintable>(),
                name.ends_with("-symbolic.svg"),
            )
        } else {
            let requested_name = if name == FALLBACK_ICON && !app_id.is_empty() {
                app_id
            } else {
                &name
            };
            let icon_name =
                if !requested_name.contains(['/', '\0']) && theme.has_icon(requested_name) {
                    requested_name
                } else {
                    FALLBACK_ICON
                };
            let icon = theme.lookup_icon(
                icon_name,
                &[],
                MAX_ICON_SIZE,
                ICON_RASTER_SCALE,
                gtk4::TextDirection::None,
                gtk4::IconLookupFlags::empty(),
            );
            let symbolic = icon.is_symbolic();
            (icon.upcast::<gdk::Paintable>(), symbolic)
        };

        // Snapshot and rasterize here: GTK can load a themed icon lazily.
        let size = f64::from(raster_size);
        let ratio = paintable.intrinsic_aspect_ratio();
        let (width, height) = if ratio > 1.0 {
            (size, size / ratio)
        } else if ratio > 0.0 {
            (size * ratio, size)
        } else {
            (size, size)
        };
        let snapshot = gtk4::Snapshot::new();
        paintable.snapshot(&snapshot, width, height);
        let node = snapshot.to_node()?;
        let surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, raster_size, raster_size).ok()?;
        let cr = cairo::Context::new(&surface).ok()?;
        cr.translate((size - width) / 2.0, (size - height) / 2.0);
        node.draw(&cr);
        Some(Self { surface, symbolic })
    }

    fn draw(&self, cr: &cairo::Context, rect: Rect) {
        if cr.save().is_err() {
            return;
        }
        cr.translate(rect.x, rect.y);
        let scale = rect.w / f64::from(self.surface.width());
        cr.scale(scale, scale);
        if self.symbolic {
            crate::theme::rgb(cr, 1.0, 0.95, 0.82);
            let _ = cr.mask_surface(&self.surface, 0.0, 0.0);
        } else if cr.set_source_surface(&self.surface, 0.0, 0.0).is_ok() {
            let _ = cr.paint();
        }
        let _ = cr.restore();
    }
}

mod history;
mod navigation;
mod neighbors;
mod overview;
mod picker;
pub(super) use overview::Overviews;

#[derive(Clone, Default)]
pub(super) struct Icons {
    cache: Rc<RefCell<HashMap<String, Option<MapIcon>>>>,
    changed: Rc<Cell<bool>>,
}

impl Icons {
    pub(super) fn new(display: &gdk::Display) -> Self {
        let theme = gtk4::IconTheme::for_display(display);
        let changed = Rc::new(Cell::new(false));
        let dirty = changed.clone();
        theme.connect_changed(move |_| dirty.set(true));
        Self {
            cache: Rc::default(),
            changed,
        }
    }

    pub(super) fn refresh(&self, display: &gdk::Display, windows: &[MapWindow]) {
        let theme = gtk4::IconTheme::for_display(display);
        let mut cache = self.cache.borrow_mut();
        if self.changed.replace(false) {
            cache.clear();
        }
        let ids: HashSet<_> = windows.iter().map(|w| w.app_id.as_str()).collect();
        cache.retain(|id, _| ids.contains(id.as_str()));
        for id in ids {
            if !cache.contains_key(id) {
                cache.insert(id.to_owned(), MapIcon::load(&theme, id));
            }
        }
    }

    fn draw(&self, cr: &cairo::Context, window: &MapWindow, rect: Rect) {
        if let Some(Some(icon)) = self.cache.borrow().get(&window.app_id) {
            icon.draw(cr, rect);
        }
    }
}

fn draw_map(cr: &cairo::Context, content: &MapContent, width: f64, height: f64, icons: &Icons) {
    let windows = &content.windows;
    let camera = content.camera.as_ref();
    let projection = Projection::new(scene_bounds(windows, camera), width, height);
    let settings = crate::config::current();
    let rail = content.compact;
    for window in windows
        .iter()
        .filter(|w| !w.focused)
        .chain(windows.iter().filter(|w| w.focused))
    {
        let r = projection.rect(window_rect(window));
        if rail {
            let pad = (r.w.min(r.h) * 0.12).min(0.6);
            cr.rectangle(r.x + pad, r.y + pad, r.w - 2. * pad, r.h - 2. * pad);
            if window.focused {
                crate::theme::rgb(cr, 1., 0.81, 0.26);
            } else {
                crate::theme::rgb(cr, 0.56, 0.47, 0.31);
            }
            let _ = cr.fill();
            continue;
        }
        cr.rectangle(r.x, r.y, r.w, r.h);
        if window.focused {
            crate::theme::rgb(cr, 0.60, 0.43, 0.12);
        } else {
            crate::theme::rgb(cr, 0.20, 0.17, 0.11);
        }
        let _ = cr.fill_preserve();
        if window.focused {
            crate::theme::rgb(cr, 0.95, 0.79, 0.30);
        } else {
            crate::theme::rgb(cr, 0.55, 0.43, 0.22);
        }
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        if settings.minimap.show_icons
            && let Some(icon) = icon_rect(r)
        {
            icons.draw(cr, window, icon);
        }
    }
    // Keep the gold fill for keyboard focus. A light outline marks only
    // the actual mouse target, including on the narrow side rail.
    if let Some(window) = content.hover.and_then(|i| windows.get(i)) {
        let r = projection.rect(window_rect(window));
        cr.rectangle(r.x, r.y, r.w, r.h);
        crate::theme::rgb(cr, 1., 0.96, 0.81);
        cr.set_line_width(if rail { 0.9 } else { 1.5 });
        let _ = cr.stroke();
    }
    if settings.minimap.show_viewport
        && let Some(view) = camera.and_then(camera_rect)
    {
        let r = projection.rect(view);
        let pad = if rail { 0.7 } else { 0.0 };
        cr.rectangle(r.x - pad, r.y - pad, r.w + 2. * pad, r.h + 2. * pad);
        crate::theme::rgb(cr, 0.98, 0.84, 0.47);
        cr.set_line_width(if rail { 0.65 } else { 1.0 });
        if !rail {
            cr.set_dash(&[2.0, 2.0], 0.0);
        }
        let _ = cr.stroke();
    }
}

#[derive(Default)]
struct MapContent {
    compact: bool,
    windows: Vec<MapWindow>,
    camera: Option<Camera>,
    live_focus: Option<u64>,
    preview: Option<u64>,
    pointer: Option<[f64; 2]>,
    hover: Option<usize>,
}

impl MapContent {
    fn hit(&self, area: &gtk4::DrawingArea, [x, y]: [f64; 2]) -> Option<usize> {
        hit_test(
            &self.windows,
            scene_bounds(&self.windows, self.camera.as_ref()),
            area.width() as f64,
            area.height() as f64,
            x,
            y,
        )
    }

    fn highlight(&mut self) {
        let selected = self.preview.or(self.live_focus);
        for win in &mut self.windows {
            if win.id.is_some() {
                win.focused = win.id == selected;
            }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct MiniMap {
    state: Rc<RefCell<MapContent>>,
    drawing: gtk4::glib::WeakRef<gtk4::DrawingArea>,
}

// DriftWM moves fullscreen clients out of the canvas inventory. Remember
// their last frames even if the map is first opened while already fullscreen.
#[derive(Default)]
pub(super) struct FullscreenFrames(HashMap<u64, MapWindow>);

impl FullscreenFrames {
    pub(super) fn track(&mut self, previous: &super::Snapshot, next: &super::Snapshot) {
        self.0
            .retain(|id, _| next.fullscreen.values().any(|v| *v == Some(*id)));
        for &id in next.fullscreen.values().flatten() {
            if !self.0.contains_key(&id)
                && let Some(w) = previous.windows.iter().find(|w| w.id == Some(id))
            {
                self.0.insert(id, w.clone());
            }
        }
    }

    pub(super) fn project(
        &self,
        mut windows: Vec<MapWindow>,
        fullscreen: Option<u64>,
    ) -> Vec<MapWindow> {
        if let Some(id) = fullscreen {
            if !windows.iter().any(|w| w.id == Some(id))
                && let Some(window) = self.0.get(&id)
            {
                windows.push(window.clone());
            }
            for w in &mut windows {
                w.focused = w.id == Some(id);
            }
        }
        windows
    }
}

impl MiniMap {
    pub(super) fn update(&self, windows: Vec<MapWindow>, camera: Option<Camera>) {
        let mut state = self.state.borrow_mut();
        state.live_focus = windows.iter().find(|w| w.focused).and_then(|w| w.id);
        state.windows = windows;
        state.camera = camera;
        if state.preview.is_some() {
            state.highlight();
        }
        drop(state);
        self.redraw();
    }

    // The compositor releases application focus while the picker owns
    // the keyboard. Highlight the preview without raising the application.
    fn preview(&self, id: Option<u64>) {
        let mut state = self.state.borrow_mut();
        if state.preview == id {
            return;
        }
        state.preview = id;
        state.highlight();
        drop(state);
        self.redraw();
    }

    fn redraw(&self) {
        let pos = self.state.borrow().pointer;
        self.point(pos, true);
    }

    fn point(&self, pointer: Option<[f64; 2]>, changed: bool) {
        let Some(area) = self.drawing.upgrade() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        state.pointer = pointer;
        let hover = pointer.and_then(|pos| state.hit(&area, pos));
        if !changed && state.hover == hover {
            return;
        }
        let cursor_change = state.hover.is_some() != hover.is_some();
        state.hover = hover;
        let limit = if state.compact { 72 } else { 40 };
        let title = hover
            .filter(|_| crate::config::current().minimap.show_tooltips)
            .map(|i| overview::short_title(&state.windows[i], limit));
        drop(state);
        if cursor_change {
            area.set_cursor_from_name(hover.map(|_| "pointer"));
        }
        if area.tooltip_text().as_deref() != title.as_deref() {
            area.set_tooltip_text(title.as_deref());
        }
        area.queue_draw();
    }
}

pub(super) fn compact(
    icons: Icons,
    compact: bool,
    on_pick: impl Fn(&MapWindow) + 'static,
) -> (gtk4::DrawingArea, MiniMap) {
    let drawing = gtk4::DrawingArea::new();
    drawing.set_content_width(34);
    drawing.set_content_height(54);
    let state = Rc::new(RefCell::new(MapContent {
        compact,
        ..Default::default()
    }));
    let map = MiniMap {
        state: state.clone(),
        drawing: drawing.downgrade(),
    };
    {
        let state = state.clone();
        drawing.set_draw_func(move |_, cr, width, height| {
            let state = state.borrow();
            draw_map(cr, &state, width as f64, height as f64, &icons);
        });
    }
    let click = gtk4::GestureClick::new();
    {
        let state = state.clone();
        let drawing = drawing.downgrade();
        click.connect_released(move |_, _, x, y| {
            let Some(drawing) = drawing.upgrade() else {
                return;
            };
            let selected = {
                let state = state.borrow();
                state
                    .hit(&drawing, [x, y])
                    .map(|i| state.windows[i].clone())
            };
            if let Some(window) = selected {
                on_pick(&window);
            }
        });
    }
    drawing.add_controller(click);
    let motion = gtk4::EventControllerMotion::new();
    let enter = map.clone();
    motion.connect_enter(move |_, x, y| enter.point(Some([x, y]), false));
    let hover = map.clone();
    motion.connect_motion(move |_, x, y| hover.point(Some([x, y]), false));
    let leave = map.clone();
    motion.connect_leave(move |_| leave.point(None, false));
    let hidden = map.clone();
    drawing.connect_unmap(move |_| hidden.point(None, false));
    drawing.add_controller(motion);
    (drawing, map)
}

fn hit_test(
    windows: &[MapWindow],
    bounds: Rect,
    width: f64,
    height: f64,
    x: f64,
    y: f64,
) -> Option<usize> {
    let projection = Projection::new(bounds, width, height);
    windows
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, w)| w.focused)
        .chain(windows.iter().enumerate().rev().filter(|(_, w)| !w.focused))
        .find_map(|(i, w)| {
            let r = projection.rect(window_rect(w));
            (x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h).then_some(i)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_retains_frame_and_icon_until_the_client_leaves() {
        use super::super::parse_driftwm_state;
        let canvas = parse_driftwm_state(
            r#"windows=[{"id":0,"app_id":"video","position":[30,-20]},{"id":1,"app_id":"editor","is_focused":true}]"#,
        ).unwrap();
        let fullscreen = parse_driftwm_state(
            "outputs.DP-1.fullscreen={\"id\":0}\nwindows=[{\"id\":1,\"app_id\":\"editor\"}]",
        )
        .unwrap();
        let mut frames = FullscreenFrames::default();
        frames.track(&canvas, &fullscreen);
        frames.track(&fullscreen, &fullscreen);
        let shown = frames.project(fullscreen.windows.clone(), Some(0));
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].app_id, "video");
        assert_eq!(shown[1].position, [30, -20]);
        assert!(shown[1].focused && !shown[0].focused);
        assert_eq!(frames.project(canvas.windows.clone(), Some(0)).len(), 2);
        assert_eq!(frames.project(fullscreen.windows.clone(), None).len(), 1);
        frames.track(&fullscreen, &Default::default());
        assert!(frames.project(vec![], Some(0)).is_empty());
    }

    #[test]
    fn picker_preview_survives_snapshot_and_releases_to_live_focus() {
        let mini = MiniMap::default();
        let first = MapWindow {
            id: Some(0),
            pid: None,
            app_id: "kitty".into(),
            title: String::new(),
            position: [0, 0],
            size: [200, 100],
            focused: true,
        };
        let next = MapWindow {
            id: Some(3),
            focused: false,
            ..first.clone()
        };
        let selected = || {
            mini.state
                .borrow()
                .windows
                .iter()
                .find(|w| w.focused)
                .and_then(|w| w.id)
        };
        mini.update(vec![first.clone(), next.clone()], None);
        assert_eq!(selected(), Some(0));
        mini.preview(Some(3));
        assert_eq!(selected(), Some(3));
        mini.update(vec![next, first], None);
        assert_eq!(selected(), Some(3));
        mini.preview(None);
        assert_eq!(selected(), Some(0));
    }

    #[test]
    fn icon_fits_inside_projected_window() {
        let window = Rect {
            x: 3.0,
            y: 5.0,
            w: 24.0,
            h: 14.0,
        };
        let icon = icon_rect(window).unwrap();
        assert_eq!((icon.x, icon.y, icon.w, icon.h), (9.0, 6.0, 12.0, 12.0));
        assert!(
            icon_rect(Rect {
                w: 12.,
                h: 7.6,
                ..window
            })
            .is_none()
        );
        // Zooming out can project a regular window into
        // approximately 17×11 on the compact desktop map.
        let icon = icon_rect(Rect {
            w: 17.,
            h: 11.,
            ..window
        })
        .unwrap();
        assert_eq!((icon.w, icon.h), (9., 9.));
        let small = icon_rect(Rect {
            w: 12.,
            h: 8.3,
            ..window
        })
        .unwrap();
        assert!((small.h - 6.3).abs() < 0.01);
        let icon = icon_rect(Rect { h: 24.0, ..window }).unwrap();
        assert_eq!((icon.x, icon.y, icon.w, icon.h), (7.0, 9.0, 16.0, 16.0));
    }

    #[test]
    fn current_layout_centers() {
        // Opt in with a saved state, never record window titles in test output.
        let Ok(path) = std::env::var("DRIFTWM_TEST_STATE") else {
            return;
        };
        let snapshot =
            super::super::parse_driftwm_state(&std::fs::read_to_string(path).unwrap()).unwrap();
        let windows = &snapshot.windows;
        assert!(!windows.is_empty());
        let camera = super::super::viewport(&snapshot, "", [1920., 1080.]);
        let bounds = scene_bounds(windows, camera.as_ref());
        for (w, h) in [(34., 54.), (42., 54.), (174., 118.), (186., 186.)] {
            let p = Projection::new(bounds, w, h);
            let hits = windows
                .iter()
                .enumerate()
                .filter(|(i, win)| {
                    let r = p.rect(window_rect(win));
                    hit_test(windows, bounds, w, h, r.x + r.w / 2., r.y + r.h / 2.) == Some(*i)
                })
                .count();
            println!("{w}×{h}: {hits}/{}", windows.len());
            assert_eq!(hits, windows.len());
        }
    }

    #[test]
    fn adjacent_terminals_never_steal_each_others_clicks() {
        let windows: Vec<_> = (0..18)
            .map(|i| MapWindow {
                pid: None,
                id: Some(i as u64),
                app_id: "kitty".into(),
                title: String::new(),
                position: [(i % 6) * 1405 - 2700, (i / 6) * 914 - 1500],
                size: [1395, 904],
                focused: i == 1,
            })
            .collect();
        let bounds = scene_bounds(&windows, None);
        for (w, h) in [(34., 54.), (42., 54.), (174., 118.), (186., 186.)] {
            let p = Projection::new(bounds, w, h);
            for (i, win) in windows.iter().enumerate() {
                let r = p.rect(window_rect(win));
                assert_eq!(
                    hit_test(&windows, bounds, w, h, r.x + r.w / 2., r.y + r.h / 2.),
                    Some(i)
                );
            }
        }
    }

    #[test]
    fn compact_projection_leaves_small_padding() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: 44.0,
            h: 54.0,
        };
        let rect = Projection::new(bounds, 44.0, 54.0).rect(bounds);
        assert!(rect.x <= 4.0 && rect.y <= 4.0);
    }

    #[test]
    fn window_position_is_center() {
        let window = MapWindow {
            pid: None,
            id: None,
            app_id: String::new(),
            title: String::new(),
            position: [10, -20],
            size: [21, 40],
            focused: false,
        };
        let r = window_rect(&window);
        assert_eq!((r.x, r.y, r.w, r.h), (0., -40.0, 21.0, 40.0));
        let odd = MapWindow {
            size: [21, 41],
            ..window
        };
        assert_eq!(center(&odd), [10.5, -20.5]);
        assert_eq!(window_rect(&odd).y, -41.);
    }

    #[test]
    fn focused_window_is_picked_above_later_windows() {
        let window = MapWindow {
            pid: None,
            id: None,
            app_id: String::new(),
            title: String::new(),
            position: [0, 0],
            size: [100, 100],
            focused: true,
        };
        let mut other = window.clone();
        other.focused = false;
        let windows = vec![window, other];
        let bounds = scene_bounds(&windows, None);
        assert_eq!(
            hit_test(&windows, bounds, 200.0, 200.0, 100.0, 100.0),
            Some(0)
        );
    }

    #[test]
    fn projection_preserves_aspect_and_flips_y() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 100.0,
        };
        let p = Projection::new(bounds, 200.0, 200.0);
        let lower = p.rect(Rect {
            x: 0.0,
            y: 0.0,
            w: 50.0,
            h: 50.0,
        });
        let upper = p.rect(Rect {
            x: 0.0,
            y: 50.0,
            w: 50.0,
            h: 50.0,
        });
        assert_eq!(lower.w, lower.h);
        assert!(upper.y < lower.y);
    }

    #[test]
    fn bounds_include_camera_and_windows() {
        let windows = vec![MapWindow {
            pid: None,
            id: None,
            app_id: String::new(),
            title: String::new(),
            position: [-100, -50],
            size: [20, 30],
            focused: false,
        }];
        let camera = Camera {
            center: [100.0, 100.0],
            viewport: [40.0, 40.0],
        };
        let b = scene_bounds(&windows, Some(&camera));
        assert!(b.x <= -100.0 && b.y <= -50.0);
        assert!(b.x + b.w >= 120.0 && b.y + b.h >= 120.0);
    }
}
