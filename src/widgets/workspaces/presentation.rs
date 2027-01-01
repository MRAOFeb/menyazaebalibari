//! Zoom controls the overview. The floating map can follow it, stay in one
//! corner permanently, or be summoned from a keybinding.
use super::PICK_LIMIT;
use crate::config::{Config, MapLayer, MapVisibility, Module};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Slot {
    Hidden,
    Compact,
    Zoom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub overview: bool,
    pub slot: Slot,
    pub floating: Option<MapLayer>,
}

#[derive(Default)]
pub(super) struct Presentation {
    overview: bool,
    rule: Option<(bool, MapVisibility, bool)>,
    toggled: bool,
}

impl Presentation {
    pub fn toggle(&mut self) {
        self.toggled = !self.toggled;
    }

    pub fn update(&mut self, cfg: &Config, zoom: f64, fullscreen: bool, empty: bool) -> Layout {
        // Hysteresis keeps the zoom controls stable during small corrections.
        let limit = if self.overview { 0.55 } else { PICK_LIMIT };
        self.overview = !fullscreen && zoom < limit;
        let map = &cfg.minimap;
        let enabled = map.enabled && map.floating;
        let automatic = map.visibility.visible(self.overview);
        // A shortcut overrides the current rule until the rule itself changes.
        // In always/manual mode it survives zooming, resizing and recoloring.
        let rule = (enabled, map.visibility, automatic);
        if self.rule.replace(rule).is_some_and(|old| old != rule) {
            self.toggled = false;
        }
        let visible = enabled
            && (automatic != self.toggled)
            && (!fullscreen || map.show_in_fullscreen)
            && (!empty || !map.hide_when_empty);
        // DriftWM only composites the overlay layer above a fullscreen client.
        let floating = visible.then_some(if fullscreen {
            MapLayer::Overlay
        } else {
            map.layer
        });

        let compact = map.enabled && map.compact;
        let controls = cfg.bar.show_overview && cfg.overview.enabled;
        let slot = if !cfg.bar.enabled || !cfg.bar.contains(Module::Workspace) {
            Slot::Hidden
        } else if self.overview && controls && (!compact || visible) {
            Slot::Zoom
        } else if compact {
            Slot::Compact
        } else {
            Slot::Hidden
        };
        Layout {
            overview: self.overview,
            slot,
            floating,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_handoff_preserves_hysteresis_and_does_not_require_navigation() {
        let mut cfg = Config::default();
        let mut p = Presentation::default();
        for (zoom, large) in [
            (1., false),
            (0.501, false),
            (0.5, true),
            (0.1, true),
            (0.52, true),
            (0.55, false),
            (0.52, false),
        ] {
            let l = p.update(&cfg, zoom, false, false);
            assert_eq!(l.overview, large);
            assert_eq!(l.floating, large.then_some(MapLayer::Bottom));
            assert_eq!(l.slot, if large { Slot::Zoom } else { Slot::Compact });
        }
        cfg.overview.enabled = false;
        assert_eq!(
            p.update(&cfg, 0.4, false, false).floating,
            Some(MapLayer::Bottom)
        );
    }

    #[test]
    fn compact_survives_zoom_when_the_desktop_map_is_unavailable() {
        let mut cfg = Config::default();
        let mut p = Presentation::default();
        cfg.minimap.floating = false;
        for zoom in [0.4, 1.] {
            let l = p.update(&cfg, zoom, false, false);
            assert_eq!(l.slot, Slot::Compact);
            assert_eq!(l.floating, None);
        }
        cfg.minimap.floating = true;
        cfg.minimap.visibility = MapVisibility::Normal;
        assert_eq!(p.update(&cfg, 0.4, false, false).slot, Slot::Compact);
        cfg.minimap.visibility = MapVisibility::Always;
        let l = p.update(&cfg, 1., false, false);
        assert!(l.floating.is_some());
        assert_eq!(l.slot, Slot::Compact);
        cfg.bar.place(Module::Workspace, 3, None);
        let l = p.update(&cfg, 1., false, false);
        assert_eq!(l.slot, Slot::Hidden);
        assert!(l.floating.is_some());
    }

    #[test]
    fn a_standalone_map_does_not_imply_overview_or_require_the_rail() {
        let cfg = Config::parse(include_str!("../../../profiles/minimap.toml")).unwrap();
        let mut p = Presentation::default();
        for (zoom, fullscreen) in [(1., false), (0.4, false), (1., true)] {
            let l = p.update(&cfg, zoom, fullscreen, false);
            assert_eq!(l.floating, Some(MapLayer::Overlay));
            assert_eq!(l.overview, zoom < PICK_LIMIT);
            assert_eq!(l.slot, Slot::Hidden);
            assert_eq!(cfg.bar.inset(), 0);
        }
    }

    #[test]
    fn fullscreen_and_empty_filters_do_not_override_the_master_switches() {
        let mut cfg = Config::default();
        let mut p = Presentation::default();
        cfg.minimap.visibility = MapVisibility::Always;
        cfg.minimap.layer = MapLayer::Top;
        cfg.minimap.hide_when_empty = true;
        assert_eq!(
            p.update(&cfg, 1., false, false).floating,
            Some(MapLayer::Top)
        );
        assert_eq!(p.update(&cfg, 1., false, true).floating, None);
        assert_eq!(p.update(&cfg, 1., true, false).floating, None);
        cfg.minimap.show_in_fullscreen = true;
        assert_eq!(
            p.update(&cfg, 1., true, false).floating,
            Some(MapLayer::Overlay)
        );
        assert_eq!(
            p.update(&cfg, 1., false, false).floating,
            Some(MapLayer::Top)
        );
        cfg.minimap.enabled = false;
        assert_eq!(p.update(&cfg, 1., false, false).slot, Slot::Hidden);
        p.toggle();
        assert_eq!(p.update(&cfg, 1., true, false).floating, None);
    }

    #[test]
    fn disabling_zoom_controls_keeps_both_maps_through_overview() {
        let mut cfg = Config::default();
        cfg.bar.show_overview = false;
        cfg.minimap.visibility = MapVisibility::Always;
        let mut p = Presentation::default();
        for zoom in [1., 0.4, 0.53, 0.8] {
            let view = p.update(&cfg, zoom, false, false);
            assert_eq!(view.slot, Slot::Compact);
            assert!(view.floating.is_some());
        }
        cfg.minimap.compact = false;
        assert_eq!(p.update(&cfg, 0.3, false, false).slot, Slot::Hidden);
    }

    #[test]
    fn fullscreen_permission_respects_zoom_and_manual_visibility() {
        let mut cfg = Config::default();
        cfg.minimap.show_in_fullscreen = true;
        let mut p = Presentation::default();
        assert!(p.update(&cfg, 0.4, false, false).floating.is_some());
        assert!(p.update(&cfg, 0.4, true, false).floating.is_none());
        cfg.minimap.visibility = MapVisibility::Normal;
        assert_eq!(
            p.update(&cfg, 1., true, false).floating,
            Some(MapLayer::Overlay)
        );
        cfg.minimap.visibility = MapVisibility::Manual;
        assert!(p.update(&cfg, 1., true, false).floating.is_none());
        p.toggle();
        assert!(p.update(&cfg, 1., true, false).floating.is_some());
        cfg.minimap.floating = false;
        assert!(p.update(&cfg, 1., true, false).floating.is_none());
        cfg.minimap.floating = true;
        assert!(p.update(&cfg, 1., true, false).floating.is_none());
    }

    #[test]
    fn shortcuts_can_arrive_before_ipc_and_follow_the_selected_mode() {
        let mut cfg = Config::default();
        let mut p = Presentation::default();
        cfg.minimap.visibility = MapVisibility::Manual;
        p.toggle();
        for zoom in [1., 0.3, 1.] {
            cfg.minimap.width += 1;
            assert!(p.update(&cfg, zoom, false, false).floating.is_some());
        }
        p.toggle();
        assert!(p.update(&cfg, 1., false, false).floating.is_none());
        cfg.minimap.visibility = MapVisibility::Overview;
        assert!(p.update(&cfg, 1., false, false).floating.is_none());
        p.toggle();
        assert!(p.update(&cfg, 1., false, false).floating.is_some());
        assert!(p.update(&cfg, 0.4, false, false).floating.is_some());
        assert!(p.update(&cfg, 1., false, false).floating.is_none());
    }
}
