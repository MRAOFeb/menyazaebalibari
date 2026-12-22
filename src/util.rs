//! Application and system status icons.

use std::collections::HashMap;
use std::fs;
use std::sync::OnceLock;

/// Papirus embeds 35% opacity into its muted glyphs. Use full-contrast
/// symbolic icons for actual device states, keeping Papirus for applications.
pub fn status_icon(image: &gtk4::Image, name: &str) {
    use gtk4::prelude::*;
    thread_local! {
        static SYMBOLS: gtk4::IconTheme = {
            let theme = gtk4::IconTheme::new();
            theme.set_theme_name(Some("Adwaita"));
            theme
        };
    }
    SYMBOLS.with(|theme| {
        if theme.has_icon(name) {
            let paintable = theme.lookup_icon(
                name,
                &[],
                image.pixel_size().max(16),
                image.scale_factor(),
                image.direction(),
                gtk4::IconLookupFlags::FORCE_SYMBOLIC,
            );
            image.set_paintable(Some(&paintable));
        } else {
            image.set_icon_name(Some(name));
        }
    });
}

pub fn class(widget: &impl gtk4::prelude::IsA<gtk4::Widget>, name: &str, active: bool) {
    use gtk4::prelude::*;
    if active {
        widget.add_css_class(name);
    } else {
        widget.remove_css_class(name);
    }
}

fn desktop_dirs() -> impl Iterator<Item = std::path::PathBuf> {
    std::iter::once(gtk4::glib::user_data_dir())
        .chain(gtk4::glib::system_data_dirs())
        .map(|base| base.join("applications"))
}

/// Earlier XDG directories win, including the user's own launcher overrides.
fn build_icon_map() -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    for dir in desktop_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut name = None;
            let mut icon = None;
            let mut wm_class = None;
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("Name=") {
                    if name.is_none() {
                        name = Some(v.to_string());
                    }
                } else if let Some(v) = line.strip_prefix("Icon=") {
                    icon = Some(v.to_string());
                } else if let Some(v) = line.strip_prefix("StartupWMClass=") {
                    wm_class = Some(v.to_string());
                }
            }
            let Some(icon) = icon else { continue };
            if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                map.entry(id.to_lowercase()).or_insert_with(|| icon.clone());
            }
            if let Some(wc) = wm_class {
                map.entry(wc.to_lowercase()).or_insert_with(|| icon.clone());
            }
            if let Some(n) = name {
                map.entry(n.to_lowercase()).or_insert_with(|| icon.clone());
            }
            map.entry(icon.to_lowercase()).or_insert(icon);
        }
    }
    map
}

/// Resolve a window class or desktop ID to its icon.
pub fn icon_for_class(cls: &str) -> String {
    if cls.is_empty() {
        return "application-x-executable".to_string();
    }
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    let map = MAP.get_or_init(build_icon_map);
    map.get(&cls.to_lowercase())
        .cloned()
        .unwrap_or_else(|| "application-x-executable".to_string())
}

/// Desktop entries may reference an icon name or an absolute image path.
pub fn image_for_icon(icon: &str, size: i32) -> gtk4::Image {
    if icon.starts_with('/') {
        if let Ok(pb) = gdk_pixbuf::Pixbuf::from_file_at_scale(icon, size, size, true) {
            return gtk4::Image::from_paintable(Some(&gtk4::gdk::Texture::for_pixbuf(&pb)));
        }
        return gtk4::Image::from_icon_name("application-x-executable");
    }
    let img = gtk4::Image::from_icon_name(icon);
    img.set_pixel_size(size);
    img
}
