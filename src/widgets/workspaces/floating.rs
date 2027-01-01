//! One non-exclusive layer, independent of the rail and the overview surfaces.
use crate::config::{Config, MapLayer, Side};
use gtk4::{self as gtk, ApplicationWindow, cairo, gdk, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

pub(super) struct Floating {
    window: ApplicationWindow,
    frame: gtk::Box,
}

impl Floating {
    pub fn new(app: &gtk::Application, drawing: &gtk::DrawingArea) -> Self {
        let window = ApplicationWindow::new(app);
        window.set_decorated(false);
        window.set_focusable(false);
        window.add_css_class("minimap-window");
        window.init_layer_shell();
        window.set_namespace(Some("menyazaebalibari-desktop-minimap"));
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(-1);
        window.connect_realize(|window| {
            if !window.can_target()
                && let Some(surface) = window.surface()
            {
                surface.set_input_region(&cairo::Region::create());
            }
        });
        // Apply opacity to the entire frame, including icons and the viewport.
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.add_css_class("desktop-minimap");
        drawing.set_vexpand(true);
        frame.append(drawing);
        window.set_child(Some(&frame));
        Self { window, frame }
    }

    pub fn configure(&self, cfg: &Config) {
        let window = &self.window;
        let m = &cfg.minimap;
        if window.can_target() == m.click_through {
            // Realize a fresh Wayland surface when restoring the default input
            // region. It follows resizes without a fixed-size input rectangle.
            window.set_visible(false);
            window.set_can_target(!m.click_through);
        }
        self.frame.set_opacity(m.opacity);
        let (left, top) = (m.position.left(), m.position.top());
        let inset = if left == (cfg.bar.position == Side::Left) {
            cfg.bar.inset()
        } else {
            0
        };
        for (edge, anchor, margin) in [
            (Edge::Left, left, m.margin + inset),
            (Edge::Right, !left, m.margin + inset),
            (Edge::Top, top, m.margin),
            (Edge::Bottom, !top, m.margin),
        ] {
            window.set_anchor(edge, anchor);
            window.set_margin(edge, if anchor { margin } else { 0 });
        }
        window.set_default_size(m.width, m.height);
        window.set_size_request(m.width, m.height);
    }

    pub fn update(&self, monitor: &gdk::Monitor, layer: Option<MapLayer>, controls_active: bool) {
        let win = &self.window;
        let Some(layer) = layer else {
            win.set_visible(false);
            return;
        };
        let layer = match layer {
            MapLayer::Bottom => Layer::Bottom,
            MapLayer::Top => Layer::Top,
            // A remapped overlay would otherwise cover the editor's Save
            // button (or the local center) while previewing a large map.
            MapLayer::Overlay if controls_active => Layer::Top,
            MapLayer::Overlay => Layer::Overlay,
        };
        if win.monitor().as_ref() != Some(monitor) {
            win.set_visible(false);
            win.set_monitor(Some(monitor));
        }
        // Reusing a frame clock with a pending hover frame trips a GDK
        // assertion. Wait until the next show so pointer leave has run.
        if !win.is_visible() && win.is_realized() {
            WidgetExt::unrealize(win);
        }
        if win.layer() != layer {
            win.set_layer(layer);
        }
        win.set_visible(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Corner;

    #[test]
    #[ignore = "requires an isolated GTK display with layer shell"]
    fn floating_map_reconfigures_without_covering_settings_or_reserving_space() {
        gtk::init().unwrap();
        let app = gtk::Application::builder()
            .application_id("org.menyazaebalibari.MapTest")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gtk::gio::Cancellable::NONE).unwrap();
        let map = Floating::new(&app, &gtk::DrawingArea::new());
        let win = &map.window;
        let monitor = WidgetExt::display(win)
            .monitors()
            .item(0)
            .and_downcast::<gdk::Monitor>()
            .unwrap();
        let mut cfg = Config::default();
        cfg.bar.width = 70;
        cfg.minimap.margin = 13;
        for corner in Corner::ALL {
            cfg.minimap.position = corner;
            map.configure(&cfg);
            map.update(&monitor, Some(MapLayer::Overlay), false);
            assert_eq!(win.layer(), Layer::Overlay);
            assert_eq!(win.is_anchor(Edge::Left), corner.left());
            assert_eq!(win.is_anchor(Edge::Top), corner.top());
            assert_eq!(win.margin(Edge::Right), if corner.left() { 0 } else { 83 });
            assert_eq!(win.margin(Edge::Bottom), if corner.top() { 0 } else { 13 });
        }
        cfg.bar.enabled = false;
        cfg.minimap.opacity = 0.75;
        cfg.minimap.click_through = true;
        map.configure(&cfg);
        map.update(&monitor, Some(MapLayer::Overlay), true);
        assert_eq!(win.layer(), Layer::Top);
        assert_eq!(win.margin(Edge::Right), 13);
        assert!(!win.can_target());
        assert!((map.frame.opacity() - 0.75).abs() < 0.01);
        cfg.minimap.click_through = false;
        map.configure(&cfg);
        map.update(&monitor, Some(MapLayer::Overlay), false);
        assert!(win.can_target() && win.is_visible());
        assert_eq!(win.layer(), Layer::Overlay);
        assert_eq!(win.keyboard_mode(), KeyboardMode::None);
        assert_eq!(win.exclusive_zone(), -1);
        map.update(&monitor, None, false);
        assert!(!win.is_visible());
        win.destroy();
    }
}
