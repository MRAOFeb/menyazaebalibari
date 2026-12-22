//! One palette for GTK and for Cairo's overview, meters and thumbnails.
use crate::config::{self, Config, Preset};
use gtk4::{self as gtk, cairo, gdk, prelude::*};
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
struct Palette(Option<[f64; 3]>);
thread_local! {static PALETTE:Cell<Palette>=Cell::default();}

fn hex(text: &str) -> [f64; 3] {
    let number = u32::from_str_radix(&text[1..], 16).expect("validated palette");
    [16, 8, 0].map(|shift| f64::from((number >> shift) & 255) / 255.)
}
impl Palette {
    fn new(cfg: &Config) -> Self {
        let accent = cfg.theme.color();
        Self((!accent.eq_ignore_ascii_case(Preset::Gold.color())).then(|| hex(accent)))
    }

    // Keep the original brightness hierarchy. Only the amber ramp changes;
    // the red alerts, blue network indicators and green activity stay semantic.
    fn tint(self, [r, g, b]: [f64; 3]) -> [f64; 3] {
        let Some(c) = self.0 else { return [r, g, b] };
        let span = r - b;
        if !(r >= g && g > b && (g - b) > 0.28 * span) {
            return [r, g, b];
        }
        let hi = c.into_iter().fold(0., f64::max);
        let lo = c.into_iter().fold(1., f64::min);
        let sat = ((hi - lo) * 1.65).min(1.);
        let level = (0.6 * r + 0.4 * b).clamp(0., 1.);
        c.map(|v| {
            let unit = (v - lo) / (hi - lo).max(0.0001);
            (1. - sat) * level + sat * (b + span * unit)
        })
    }
    fn css(self, cfg: &Config, template: &str) -> String {
        let mut css = String::with_capacity(template.len() + 500);
        let mut source = template;
        while let Some(i) = source.find('#') {
            css.push_str(&source[..i]);
            source = &source[i..];
            if let Some(value) = source
                .get(..7)
                .filter(|v| v[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            {
                let [r, g, b] = self.tint(hex(value)).map(|v| (v * 255.).round() as u8);
                css.push_str(&format!("#{r:02x}{g:02x}{b:02x}"));
                source = &source[7..];
            } else {
                css.push('#');
                source = &source[1..]
            }
        }
        css.push_str(source);
        let radius = cfg.theme.radius;
        css = css
            .replace("JetBrainsMono Nerd Font", &cfg.theme.font)
            .replace(", 0.91)", &format!(", {})", cfg.bar.opacity));
        css.push_str(&format!(r#"
            .Bar .rail {{min-width: {}px; border-radius: {radius}px;}}
            .Bar .rail-group, .Bar button.expand-toggle {{border-radius: {}px;}}
            .panel, .panel-card, .local-center .panel, .desktop-minimap, .editor-card {{border-radius: {radius}px;}}
            .accent-swatch {{background: {};}}
        "#,cfg.bar.width-8,(radius-3).max(0),cfg.theme.color()));
        css
    }
}

pub fn tint(r: f64, g: f64, b: f64) -> [f64; 3] {
    PALETTE.get().tint([r, g, b])
}
pub fn rgb(cr: &cairo::Context, r: f64, g: f64, b: f64) {
    let [r, g, b] = tint(r, g, b);
    cr.set_source_rgb(r, g, b)
}
pub fn rgba(cr: &cairo::Context, r: f64, g: f64, b: f64, a: f64) {
    let [r, g, b] = tint(r, g, b);
    cr.set_source_rgba(r, g, b, a)
}

pub fn install(app: &gtk::Application) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let settings = gtk::Settings::default();
    let icons = gtk::IconTheme::for_display(&display);
    if let Some(s) = &settings
        && icons.theme_name() != "Papirus-Dark"
        && icons
            .search_path()
            .iter()
            .any(|dir| dir.join("Papirus-Dark").is_dir())
    {
        s.set_gtk_icon_theme_name(Some("Papirus-Dark"));
    }
    let weak = app.downgrade();
    let mut_prev = std::cell::RefCell::new(None);
    config::listen(move |cfg| {
        let key = (cfg.theme.clone(), cfg.bar.width, cfg.bar.opacity);
        if mut_prev.borrow().as_ref() == Some(&key) {
            return;
        }
        mut_prev.replace(Some(key));
        let palette = Palette::new(cfg);
        PALETTE.set(palette);
        let css = palette.css(
            cfg,
            concat!(include_str!("style.css"), "\n", include_str!("editor.css")),
        );
        provider.load_from_data(&css);
        if let Some(s) = &settings {
            s.set_gtk_enable_animations(cfg.theme.animations)
        }
        if let Some(app) = weak.upgrade() {
            for w in app.windows() {
                w.queue_draw()
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tint_is_consistent_and_semantic() {
        let mut c = Config::default();
        let a = hex("#efc260");
        assert_eq!(a, Palette::new(&c).tint(a));
        c.theme.preset = Preset::Glacier;
        let p = Palette::new(&c);
        let [r, _, b] = p.tint(a);
        assert!(b > r);
        assert_eq!(p.tint([0.3, 0.9, 0.7]), [0.3, 0.9, 0.7]);
        let css = p.css(&c, ".x {color:#efc260;}");
        assert!(!css.contains("#efc260"));
    }
}
