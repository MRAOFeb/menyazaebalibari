//! Presets are portable, self-contained TOML files, not diffs against a local setup.
use super::{Editor, controls::*};
use crate::config::{Config, file};
use gtk4::{self as gtk, Box, prelude::*};
use std::path::PathBuf;

fn directory() -> PathBuf {
    file::path().with_file_name("presets")
}

fn filename(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 48
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
    {
        return Err("Use letters, digits, spaces, hyphens or underscores.".into());
    }
    Ok(format!("{name}.toml"))
}

fn export(s: &Editor, name: &str) -> Result<(), String> {
    let path = directory().join(filename(name)?);
    let c = s.draft.borrow();
    c.validate()?;
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("A profile with this name already exists. Choose another name.".into());
    }
    file::save(&path, None, &c.text())
}

fn profile(
    s: &Editor,
    parent: &Box,
    name: &str,
    load: impl Fn() -> Result<Config, String> + 'static,
) {
    let use_it = gtk::Button::with_label("Preview");
    let s = s.clone();
    use_it.connect_clicked(move |_| match load() {
        Ok(c) => s.edit(|draft| *draft = c),
        Err(e) => s.message(&e, true),
    });
    row(parent, name, &use_it);
}

pub(super) fn build(s: &Editor, page: &Box, _: &Config) {
    note(
        page,
        "Export the current settings as TOML. To import a profile, put the file in the folder below and reopen this page.",
    );
    let entry = gtk::Entry::new();
    entry.set_max_length(48);
    entry.set_placeholder_text(Some("Profile name"));
    entry.set_hexpand(true);
    let export_btn = gtk::Button::with_label("Export");
    let input = line(10);
    input.append(&entry);
    input.append(&export_btn);
    page.append(&input);
    let edit = s.clone();
    export_btn.connect_clicked(move |_| match export(&edit, &entry.text()) {
        Ok(()) => {
            edit.show(6);
            edit.message("Profile exported", false);
        }
        Err(e) => edit.message(&e, true),
    });
    let path = directory();
    let location = label(&path.to_string_lossy(), "editor-path");
    location.set_selectable(true);
    location.set_wrap(true);
    location.set_max_width_chars(50);
    location.set_wrap_mode(gtk::pango::WrapMode::Char);
    page.append(&location);
    let profiles = card(page);
    profile(s, &profiles, "Default", || Ok(Config::default()));
    // Binary-only upgrades may not have installed the new preset yet.
    if !path.join("Minimap only.toml").is_file() {
        profile(s, &profiles, "Minimap only", || {
            Config::parse(include_str!("../../profiles/minimap.toml"))
        });
    }
    if let Ok(items) = path.read_dir() {
        let mut items = items
            .flatten()
            .map(|v| v.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "toml") && p.is_file())
            .collect::<Vec<_>>();
        items.sort();
        for p in items {
            let name = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            profile(s, &profiles, &name, move || file::load(&p));
        }
    }
    note(
        page,
        "Click Save to keep a preview. Revert restores your saved settings.",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_names_within_the_preset_directory() {
        for bad in [
            "",
            "  ",
            "..",
            "../secret",
            "/etc/config",
            "bad.toml",
            "a\nb",
        ] {
            assert!(filename(bad).is_err());
        }
        assert_eq!(filename("  My profile 2  ").unwrap(), "My profile 2.toml");
    }
}
