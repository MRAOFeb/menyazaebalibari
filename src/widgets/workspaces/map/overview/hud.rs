//! Both keyboard modes share the same strip. The regular overview draws it
//! in free space. The letter picker paints its own keyboard surface there.
use super::{Icons, MapWindow, Rect, Scene, cairo, rounded, short_title};
use crate::config::{self, Config};

const HEIGHT: f64 = 50.;
const MARGIN: f64 = 20.;
const KEYS: [(&str, &str); 4] = [
    ("S", "Open"),
    ("H", "Hints"),
    ("⌫", "Back"),
    ("Esc", "Cancel"),
];
const PICKER_KEYS: [(&str, &str); 4] = [
    ("←↑↓→ / Tab", "Select"),
    ("⌫", "Back"),
    ("Enter", "Open"),
    ("Esc", "Cancel"),
];

fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w + 5. && a.x + a.w + 5. > b.x && a.y < b.y + b.h + 5. && a.y + a.h + 5. > b.y
}

// Lay out from the usable screen edges. Reserve the actual corner of the
// floating map only on the output where it is visible.
fn bands(scene: &Scene, width: f64, height: f64, cfg: &Config) -> [Rect; 2] {
    let left = scene.left_inset(cfg);
    let right = width - scene.rail + left;
    let map = &cfg.minimap;
    [false, true].map(|top| {
        let y = if top {
            MARGIN
        } else {
            (height - MARGIN - HEIGHT).max(0.)
        };
        let (mut start, mut end) = (left + MARGIN, right - MARGIN);
        let reserve = f64::from(map.margin + map.height) + 10.;
        let near = if map.position.top() {
            y < reserve
        } else {
            y + HEIGHT > height - reserve
        };
        if scene.has_map && near {
            let gap = f64::from(map.margin + map.width) + 10.;
            if map.position.left() {
                start = start.max(left + gap);
            } else {
                end = end.min(right - gap);
            }
        }
        let w = (end - start).clamp(1., 790.);
        let x = ((left + right - w) / 2.)
            .round()
            .max(start)
            .min((end - w).max(left));
        Rect { x, y, w, h: HEIGHT }
    })
}

fn position(scene: &Scene, width: f64, height: f64) -> Option<Rect> {
    if width - scene.rail < 400. || height < 220. {
        return None;
    }
    bands(scene, width, height, &config::current())
        .into_iter()
        .find(|&r| {
            r.w >= 340.
                && !scene.pinned.iter().any(|p| intersects(r, *p))
                && !scene
                    .windows
                    .iter()
                    .any(|win| intersects(r, scene.project(win, width, height)))
        })
}

pub(super) fn picker_position(scene: &Scene, width: f64, height: f64) -> Rect {
    // During a manual pan there may be no empty band. Always leave a
    // visible Escape hint while the picker has the keyboard.
    position(scene, width, height).unwrap_or_else(|| {
        let [bottom, top] = bands(scene, width, height, &config::current());
        if bottom.w >= 340. || bottom.w >= top.w {
            bottom
        } else {
            top
        }
    })
}

fn count_label(n: usize) -> &'static str {
    if n == 1 { "window" } else { "windows" }
}

fn key(cr: &cairo::Context, x: f64, cy: f64, s: &str, width: f64) {
    rounded(cr, x, cy - 10., width, 20., 5.);
    crate::theme::rgb(cr, 0.18, 0.145, 0.082);
    let _ = cr.fill_preserve();
    crate::theme::rgba(cr, 0.93, 0.75, 0.37, 0.45);
    cr.set_line_width(1.);
    let _ = cr.stroke();
    cr.set_font_size(if s == "⌫" { 14. } else { 11. });
    if let Ok(e) = cr.text_extents(s) {
        crate::theme::rgb(cr, 1., 0.83, 0.39);
        cr.move_to(
            (x + (width - e.width()) / 2. - e.x_bearing()).round(),
            (cy - e.height() / 2. - e.y_bearing()).round(),
        );
        let _ = cr.show_text(s);
    }
}

pub(super) fn draw(
    scene: &Scene,
    cr: &cairo::Context,
    w: &MapWindow,
    size: [f64; 2],
    icons: &Icons,
) {
    let Some(r) = position(scene, size[0], size[1]) else {
        return;
    };
    let n = scene.windows.len();
    let mut summary = format!("{n} {}  ·  {:.0}%", count_label(n), scene.zoom * 100.);
    if r.w >= 680. {
        summary.push_str("  ·  Super+G search");
    }
    paint(cr, w, r, icons, &summary, false);
}

pub(in super::super) fn draw_picker(
    cr: &cairo::Context,
    w: &MapWindow,
    width: i32,
    icons: &Icons,
    summary: &str,
) {
    let r = Rect {
        x: 0.,
        y: 0.,
        w: f64::from(width),
        h: HEIGHT,
    };
    paint(cr, w, r, icons, summary, true);
}

fn paint(cr: &cairo::Context, w: &MapWindow, r: Rect, icons: &Icons, summary: &str, picking: bool) {
    let cy = r.y + HEIGHT / 2.;
    rounded(cr, r.x + 0.5, r.y + 0.5, r.w - 1., HEIGHT - 1., 12.);
    crate::theme::rgba(cr, 0.078, 0.064, 0.037, 0.97);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.);
    crate::theme::rgba(cr, 0.97, 0.77, 0.27, 0.52);
    let _ = cr.stroke();
    icons.draw(
        cr,
        w,
        Rect {
            x: r.x + 14.,
            y: cy - 13.,
            w: 26.,
            h: 26.,
        },
    );

    cr.select_font_face(
        &crate::config::current().theme.font,
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    let mut edge = r.x + r.w - 16.;
    if r.w >= 590. || picking && r.w >= 340. {
        let items = match (picking, r.w) {
            (true, width) if width >= 680. => &PICKER_KEYS[..],
            (true, width) if width >= 470. => &PICKER_KEYS[2..],
            (true, _) => &PICKER_KEYS[3..],
            (false, width) if width >= 680. => &KEYS[..],
            (false, _) => &KEYS[..2],
        };
        let options = &config::current().overview;
        for &(shortcut, text) in items.iter().rev() {
            if (shortcut == "H" && !options.letters)
                || (shortcut == "⌫" && !picking && options.history_limit == 0)
            {
                continue;
            }
            cr.set_font_size(11.);
            let advance = cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.);
            edge -= advance;
            crate::theme::rgb(cr, 0.91, 0.85, 0.72);
            cr.move_to(edge.round(), cy + 4.);
            let _ = cr.show_text(text);
            let kw = (shortcut.chars().count() as f64 * 7. + 12.).max(22.);
            edge -= kw + 6.;
            key(cr, edge, cy, shortcut, kw);
            edge -= 14.;
        }
        if !picking {
            cr.set_font_size(11.);
            crate::theme::rgb(cr, 0.87, 0.75, 0.49);
            cr.move_to(edge - 52., cy + 4.);
            let _ = cr.show_text("Super +");
            edge -= 66.;
        }
        crate::theme::rgba(cr, 0.95, 0.8, 0.45, 0.24);
        cr.rectangle(edge, cy - 12., 1., 24.);
        let _ = cr.fill();
        edge -= 15.;
    }

    let x = r.x + 52.;
    cr.set_font_size(12.);
    let mut limit = ((edge - x) / 7.2).floor() as usize;
    let mut title = if config::current().overview.window_titles {
        short_title(w, limit)
    } else {
        String::new()
    };
    while limit > 1
        && cr
            .text_extents(&title)
            .is_ok_and(|e| e.x_advance() > edge - x)
    {
        limit -= 1;
        title = short_title(w, limit);
    }
    crate::theme::rgb(cr, 1., 0.94, 0.79);
    cr.move_to(x, cy - 3.);
    let _ = cr.show_text(&title);

    cr.set_font_size(10.);
    crate::theme::rgb(cr, 0.85, 0.72, 0.43);
    cr.move_to(x, cy + 13.);
    let _ = cr.show_text(if picking && r.w < 340. {
        "Esc to cancel"
    } else {
        summary
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_strip_never_covers_content_or_pins() {
        let mut s = Scene {
            zoom: 0.25,
            center: [600., 100.],
            windows: vec![super::super::tests::sample()],
            rail: 50.,
            ..Default::default()
        };
        let bottom = position(&s, 1920., 1080.).unwrap();
        assert!(bottom.x > 220. && bottom.y > 980.);
        s.pinned.push(bottom);
        let top = position(&s, 1920., 1080.).unwrap();
        assert!(top.y < 80.);
        s.pinned.push(top);
        assert!(position(&s, 1920., 1080.).is_none());
    }

    #[test]
    fn bands_respect_left_rail_and_all_map_corners() {
        let s = Scene {
            rail: 80.,
            has_map: true,
            ..Default::default()
        };
        let mut cfg = Config::default();
        cfg.bar.position = config::Side::Left;
        cfg.minimap.width = 320;
        for corner in config::Corner::ALL {
            cfg.minimap.position = corner;
            let r = bands(&s, 1024., 720., &cfg)[corner.top() as usize];
            assert!(r.x >= 100. && r.x + r.w <= 1004.);
            if corner.left() {
                assert!(r.x > 420.);
            } else {
                assert!(r.x + r.w < 684.);
            }
        }
    }

    #[test]
    fn english_window_counts() {
        assert_eq!(count_label(0), "windows");
        assert_eq!(count_label(1), "window");
        assert_eq!(count_label(21), "windows");
    }
}
