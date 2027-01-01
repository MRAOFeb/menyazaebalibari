//! Window IDs are only meaningful in one compositor session. Keep a short
//! per-output undo stack in memory, and drop it on leaving the overview.
use super::super::{PICK_LIMIT, Snapshot};
use super::navigation::View;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Location {
    pub id: Option<u64>,
    center: [f64; 2],
    pub zoom: f64,
    pub fullscreen: bool,
}

impl Location {
    pub(super) fn read(state: &Snapshot, name: &str) -> Option<Self> {
        let [Some(x), Some(y), Some(zoom)] = *state.views.get(name)? else {
            return None;
        };
        let fs = state.fullscreen.get(name);
        let id = fs
            .copied()
            .unwrap_or_else(|| state.windows.iter().find(|w| w.focused).and_then(|w| w.id));
        Some(Self {
            id,
            center: [x, y],
            zoom,
            fullscreen: fs.is_some(),
        })
    }

    pub(super) fn landed(self, at: Self) -> bool {
        (self.zoom - at.zoom).abs() < 0.0001
            && (self.center[0] - at.center[0]).abs() < 0.5
            && (self.center[1] - at.center[1]).abs() < 0.5
    }

    // DriftWM can move keyboard focus under the pointer on a camera change.
    // Request focus last if the frame fits at the destination. For a window
    // outside the saved view, a final Focus would pan away from that view.
    pub(super) fn restore(
        self,
        current: Self,
        state: &Snapshot,
        all_visible: bool,
        view: Option<View>,
    ) -> Vec<Value> {
        let mut out = Vec::new();
        if !all_visible || self.center != current.center || self.zoom != current.zoom {
            out.push(json!({"Zoom": self.zoom}));
            out.push(json!({"Camera": self.center}));
        }
        if let Some(id) = self.id
            && let Some(window) = state.windows.iter().find(|w| w.id == Some(id))
        {
            let focus = json!({"Focus": id});
            if view.is_some_and(|v| v.contains(window, self.center, self.zoom)) {
                out.push(focus);
            } else {
                out.insert(0, focus);
            }
        }
        out
    }
}

#[derive(Default)]
struct Visit {
    entry: Option<Location>,
    opening: Option<Instant>,
    steps: VecDeque<Location>,
}

pub(super) struct History(HashMap<String, Visit>, usize);

impl Default for History {
    fn default() -> Self {
        Self(
            HashMap::new(),
            crate::config::Overview::default().history_limit,
        )
    }
}

impl History {
    pub(super) fn set_limit(&mut self, limit: usize) {
        if self.1 == limit {
            return;
        }
        self.1 = limit;
        for v in self.0.values_mut() {
            v.steps.drain(..v.steps.len().saturating_sub(limit));
        }
    }

    pub(super) fn begin(&mut self, name: &str, entry: Location) {
        self.0.insert(
            name.to_owned(),
            Visit {
                entry: Some(entry),
                opening: Some(Instant::now()),
                ..Visit::default()
            },
        );
    }

    pub(super) fn observe(&mut self, state: &Snapshot) {
        self.0.retain(|name, visit| {
            let Some(at) = Location::read(state, name) else {
                return false;
            };
            if at.zoom < PICK_LIMIT {
                visit.opening = None;
                true
            } else {
                // The first frames of a zoom-out still report normal scale.
                visit
                    .opening
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
            }
        });
    }

    pub(super) fn record(&mut self, name: &str, from: Location, to: Option<u64>) {
        if from.zoom >= PICK_LIMIT || from.id.is_none() || to.is_none() || from.id == to {
            return;
        }
        let visit = self.0.entry(name.to_owned()).or_default();
        visit.opening = None;
        if self.1 == 0 {
            return;
        }
        if visit.steps.len() == self.1 {
            visit.steps.pop_front();
        }
        visit.steps.push_back(from);
    }

    pub(super) fn back(
        &mut self,
        name: &str,
        from: Location,
        state: &Snapshot,
    ) -> Option<Location> {
        let visit = self.0.get_mut(name)?;
        while let Some(step) = visit.steps.pop_back() {
            if step.id != from.id && state.windows.iter().any(|w| w.id == step.id) {
                return Some(step);
            }
        }
        None
    }

    pub(super) fn cancel(&mut self, name: &str) -> Option<Location> {
        self.0.remove(name)?.entry
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::parse_driftwm_state;
    use super::*;

    fn scene() -> Snapshot {
        parse_driftwm_state(concat!(
            "outputs.DP.x=0\noutputs.DP.y=0\noutputs.DP.zoom=0.15\n",
            "outputs.HDMI.x=0\noutputs.HDMI.y=0\noutputs.HDMI.zoom=0.15\n",
            r#"windows=[{"id":1,"app_id":"kitty"},{"id":2,"app_id":"kitty"},{"id":3,"app_id":"zen"}]"#
        )).unwrap()
    }

    fn at(id: u64) -> Location {
        Location {
            id: Some(id),
            center: [0., 0.],
            zoom: 0.15,
            fullscreen: false,
        }
    }

    #[test]
    fn back_replays_steps_even_for_asymmetric_routes_and_skips_closed_windows() {
        let mut state = scene();
        let mut h = History::default();
        h.record("DP", at(1), Some(2));
        h.record("DP", at(2), Some(3));
        h.record("DP", at(3), Some(3));
        assert_eq!(h.back("DP", at(3), &state), Some(at(2)));
        h.record("DP", at(2), Some(3));
        state.windows.retain(|w| w.id != Some(2));
        assert_eq!(h.back("DP", at(3), &state), Some(at(1)));
        assert_eq!(h.back("DP", at(1), &state), None);
    }

    #[test]
    fn a_clipped_back_step_keeps_the_overview_and_an_unclipped_step_only_focuses() {
        let state = scene();
        assert_eq!(
            at(1).restore(at(2), &state, true, None),
            [json!({"Focus":1})]
        );
        assert_eq!(
            at(1).restore(at(2), &state, false, None),
            [
                json!({"Focus":1}),
                json!({"Zoom":0.15}),
                json!({"Camera":[0.,0.]})
            ]
        );
    }

    #[test]
    fn cancel_preserves_focus_without_panning_toward_offscreen_windows() {
        let mut state = scene();
        let view = Some(View {
            size: [1600., 900.],
            rail: 48.,
            left: false,
        });
        state.windows[0].size = [1124, 648];
        let entry = Location {
            center: [24., 0.],
            zoom: 1.,
            ..at(1)
        };
        assert_eq!(
            entry.restore(at(2), &state, false, view),
            [
                json!({"Zoom":1.0}),
                json!({"Camera":[24.,0.]}),
                json!({"Focus":1})
            ]
        );
        let panned = Location {
            center: [3344., 0.],
            ..entry
        };
        assert_eq!(
            panned.restore(at(2), &state, false, view),
            [
                json!({"Focus":1}),
                json!({"Zoom":1.0}),
                json!({"Camera":[3344.,0.]})
            ]
        );
        state.windows.remove(0);
        assert_eq!(
            entry.restore(at(2), &state, false, view),
            [json!({"Zoom":1.0}), json!({"Camera":[24.,0.]})]
        );
    }

    #[test]
    fn fullscreen_entry_uses_the_id_on_its_own_monitor() {
        let mut state = scene();
        state.windows[0].focused = true;
        state.fullscreen.insert("HDMI".into(), Some(0));
        let entry = Location::read(&state, "HDMI").unwrap();
        assert!(entry.fullscreen);
        assert_eq!(entry.id, Some(0));
        assert_eq!(Location::read(&state, "DP").unwrap().id, Some(1));
        assert!(entry.landed(Location {
            fullscreen: false,
            ..entry
        }));
        assert!(!entry.landed(Location {
            center: [10., 0.],
            ..entry
        }));
        assert!(!entry.landed(Location { zoom: 0.5, ..entry }));
    }

    #[test]
    fn undo_stays_bounded_and_keeps_the_latest_step() {
        let mut h = History::default();
        let state = scene();
        for _ in 0..100 {
            h.record("DP", at(1), Some(2));
            h.record("DP", at(2), Some(3));
        }
        assert_eq!(h.0["DP"].steps.len(), 64);
        assert_eq!(h.back("DP", at(3), &state), Some(at(2)));
        assert_eq!(h.back("DP", at(2), &state), Some(at(1)));
    }

    #[test]
    fn reducing_limit_drops_old_steps_without_losing_escape_origin() {
        let mut h = History::default();
        h.begin("DP", at(1));
        h.record("DP", at(1), Some(2));
        h.record("DP", at(2), Some(3));
        h.set_limit(1);
        assert_eq!(h.back("DP", at(3), &scene()), Some(at(2)));
        assert!(h.back("DP", at(2), &scene()).is_none());
        h.set_limit(0);
        h.record("DP", at(2), Some(3));
        assert!(h.back("DP", at(3), &scene()).is_none());
        assert_eq!(h.cancel("DP"), Some(at(1)));
    }

    #[test]
    fn a_new_visit_never_inherits_an_old_window() {
        let mut state = scene();
        let mut h = History::default();
        let entry = Location {
            zoom: 0.8,
            center: [50., -8.],
            ..at(1)
        };
        h.begin("DP", entry);
        state.views.get_mut("DP").unwrap()[2] = Some(0.7);
        h.observe(&state);
        h.record("HDMI", at(3), Some(2));
        h.record("DP", at(1), Some(2));
        state.views.get_mut("DP").unwrap()[2] = Some(1.);
        h.observe(&state);
        assert_eq!(h.cancel("DP"), None);
        assert_eq!(h.back("HDMI", at(2), &state), Some(at(3)));
        h.begin("DP", entry);
        h.record("DP", at(1), Some(3));
        h.begin(
            "DP",
            Location {
                id: Some(3),
                ..entry
            },
        );
        assert_eq!(h.back("DP", at(3), &state), None);
        let origin = h.cancel("DP").unwrap();
        assert_eq!(origin.id, Some(3));
        assert_eq!(
            origin.restore(at(2), &state, true, None),
            [
                json!({"Focus":3}),
                json!({"Zoom":0.8}),
                json!({"Camera":[50.,-8.]})
            ]
        );
        state.windows.retain(|w| w.id != Some(3));
        assert_eq!(
            origin.restore(at(2), &state, true, None),
            [json!({"Zoom":0.8}), json!({"Camera":[50.,-8.]})]
        );
    }
}
