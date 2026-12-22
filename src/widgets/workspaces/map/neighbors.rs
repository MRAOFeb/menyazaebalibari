//! The overview uses the same frame geometry and stable window IDs for the
//! on-screen hints and the key action. DriftWM only exposes the outer frame.
use super::{MapWindow, center};

pub(super) const DIRECTIONS: [(&str, char); 4] =
    [("left", '←'), ("up", '↑'), ("right", '→'), ("down", '↓')];

#[derive(Default, Debug, PartialEq)]
pub(super) struct Arrows([Option<u64>; 4]);

fn direction(origin: [f64; 2], w: &MapWindow) -> [f64; 2] {
    let [x, y] = center(w);
    let (dx, dy) = (x - origin[0], y - origin[1]);
    let hw = f64::from(w.size[0].max(0)) * 0.5;
    let hh = f64::from(w.size[1].max(0)) * 0.5;
    let nearest = [dx - dx.clamp(-hw, hw), dy - dy.clamp(-hh, hh)];
    if nearest == [0.0, 0.0] {
        [dx, dy]
    } else {
        nearest
    }
}

impl Arrows {
    pub(super) fn new(windows: &[MapWindow], visible: impl Fn(&MapWindow) -> bool) -> Self {
        let Some(source) = windows
            .iter()
            .find(|w| w.focused && w.id.is_some() && visible(w))
        else {
            return Self::default();
        };
        let origin = center(source);
        let mut best: [Option<(f64, u64, &MapWindow)>; 4] = [None; 4];
        for window in windows {
            let Some(id) = window.id.filter(|_| !window.focused) else {
                continue;
            };
            let [dx, dy] = direction(origin, window);
            let distance_squared = dx * dx + dy * dy;
            for (dir, (dot, cross)) in [(-dx, dy), (dy, dx), (dx, dy), (-dy, dx)]
                .into_iter()
                .enumerate()
            {
                if dot > 0.0 && cross.abs() <= dot {
                    // Within DriftWM's 45° cone, charge for the sideways gap
                    // to the frame. A smaller window directly in the row can
                    // beat a wide neighbour one row away. Exact ties keep
                    // their ID even when a raise reorders the window list.
                    let score = distance_squared / dot + cross.abs();
                    if best[dir].is_none_or(|(s, i, _)| (score, id) < (s, i)) {
                        best[dir] = Some((score, id, window));
                    }
                }
            }
        }
        // A direct IPC focus on a clipped window may reset zoom. Delegate
        // that direction to native panning instead of skipping a neighbour.
        Self(best.map(|hit| hit.and_then(|(_, id, w)| visible(w).then_some(id))))
    }

    pub(super) fn target(&self, name: &str) -> Option<u64> {
        self.0[DIRECTIONS.iter().position(|(d, _)| *d == name)?]
    }

    pub(super) fn label(&self, id: Option<u64>) -> String {
        DIRECTIONS
            .into_iter()
            .zip(self.0)
            .filter_map(|((_, glyph), target)| (id.is_some() && id == target).then_some(glyph))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, x: i64, y: i64) -> MapWindow {
        MapWindow {
            pid: None,
            id: Some(id),
            app_id: "client".into(),
            title: String::new(),
            position: [x, y],
            size: [100, 100],
            focused: id == 1,
        }
    }

    fn arrows(scene: &[MapWindow]) -> Arrows {
        Arrows::new(scene, |_| true)
    }

    #[test]
    fn every_hint_selects_its_own_window_with_positive_y_up() {
        let scene = [
            window(10, 0, -200),
            window(12, 0, 200),
            window(1, 0, 0),
            window(23, 200, 0),
            window(17, -200, 0),
        ];
        let a = arrows(&scene);
        for (key, glyph, id) in [
            ("left", "←", 17),
            ("up", "↑", 12),
            ("right", "→", 23),
            ("down", "↓", 10),
        ] {
            assert_eq!(a.target(key), Some(id));
            assert_eq!(a.label(Some(id)), glyph);
        }
        assert_eq!(arrows(&scene[..2]), Arrows::default());
        assert_eq!(arrows(&[window(1, 0, 0)]), Arrows::default());
        assert!(a.label(None).is_empty());
    }

    #[test]
    fn almost_symmetric_left_candidates_use_visible_frames_for_both_paths() {
        // A one-pixel difference used to be outweighed by a hidden title bar.
        let mut scene = [
            window(1, 1750, 0),
            window(132, -1751, 1750),
            window(8, -1750, -1750),
        ];
        for w in &mut scene {
            w.size = [1395, 904];
        }
        for app in ["kitty", "Postman", "zen"] {
            scene[2].app_id = app.into();
            let a = arrows(&scene);
            assert_eq!(a.target("left"), Some(8));
            assert_eq!(a.label(Some(8)), "←");
            assert!(a.label(Some(132)).is_empty());
        }
    }

    #[test]
    fn follows_a_row_past_a_nearer_but_misaligned_corner() {
        let mut scene = [
            window(1, 0, -2664),
            window(8, -1750, -1750),
            window(87, -1750, -2527),
        ];
        scene[0].size = [1395, 904];
        scene[1].size = [1395, 904];
        scene[2].size = [904, 630];
        assert_eq!(arrows(&scene).target("left"), Some(87));
        scene[0].focused = false;
        scene[2].focused = true;
        assert_eq!(arrows(&scene).target("right"), Some(1));
        // A very distant aligned candidate should not block a short diagonal.
        scene[0].focused = true;
        scene[2].focused = false;
        scene[2].position[0] = -6000;
        assert_eq!(arrows(&scene).target("left"), Some(8));
    }

    #[test]
    fn nearest_edge_and_alignment_both_matter() {
        let wide = MapWindow {
            size: [700, 100],
            ..window(3, 500, 0)
        };
        assert_eq!(
            arrows(&[window(1, 0, 0), window(2, 150, 130), wide]).target("right"),
            Some(3)
        );
    }

    #[test]
    fn diagonal_ties_survive_reordering_and_overlap() {
        let mut scene = [window(1, 0, 0), window(9, -150, 150), window(5, -150, 150)];
        let a = arrows(&scene);
        assert_eq!(a.label(Some(5)), "←↑");
        scene.reverse();
        assert_eq!(arrows(&scene), a);
        assert_eq!(
            arrows(&[window(1, 0, 0), window(3, 0, 0), window(4, 10, 0)]).target("right"),
            Some(4)
        );
    }

    #[test]
    fn clipped_source_or_target_leaves_panning_to_driftwm() {
        let scene = [window(1, 0, 0), window(2, 400, 0), window(3, 200, 0)];
        assert_eq!(Arrows::new(&scene, |w| w.id != Some(1)), Arrows::default());
        assert_eq!(Arrows::new(&scene, |w| w.id != Some(3)), Arrows::default());
    }

    #[test]
    fn restores_half_pixel_for_odd_sizes() {
        let w = MapWindow {
            size: [105, 105],
            ..window(2, 100, -100)
        };
        assert_eq!(direction([0., 0.], &w), [48., -48.]);
    }
}
