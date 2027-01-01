//! XDG persistence. A partial write or a broken config must never tear down a working bar.
use super::Config;
use gtk4::glib;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

pub fn path() -> PathBuf {
    glib::user_config_dir()
        .join(env!("CARGO_PKG_NAME"))
        .join("config.toml")
}

pub fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn load(path: &Path) -> Result<Config, String> {
    let text = read(path)?.ok_or_else(|| format!("{} does not exist", path.display()))?;
    Config::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Observe atomic renames as well as in-place writes. A cheap stat also handles
/// configuration directories created after startup, and symlinked dotfiles.
fn stamp(path: &Path) -> Option<(u64, u64, i64, i64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.ino(), m.size(), m.mtime(), m.mtime_nsec()))
}
pub fn watch(reload: impl Fn() + 'static) {
    let file = path();
    let mut last = stamp(&file);
    if last.is_some() {
        reload()
    }
    glib::timeout_add_local(Duration::from_millis(650), move || {
        let now = stamp(&file);
        if last != now {
            last = now;
            if last.is_some() {
                reload()
            }
        }
        glib::ControlFlow::Continue
    });
}
pub fn reload() {
    match load(&path()) {
        Ok(cfg) => super::apply(cfg),
        Err(e) => eprintln!("[config] {e}\nKeeping the last valid settings."),
    }
}

/// Preserve untouched sections, comments and formatting in hand-written configurations.
pub fn patch(old: Option<&str>, next: &Config) -> Result<String, String> {
    use toml_edit::{DocumentMut, Item, Table};
    next.validate()?;
    let Some(text) = old else {
        return Ok(next.text());
    };
    let before = Config::parse(text)?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let original: DocumentMut = before.text().parse().unwrap();
    let revised: DocumentMut = next.text().parse().unwrap();
    for (section, item) in revised.iter() {
        let table = item.as_table().unwrap();
        let old_table = original[section].as_table().unwrap();
        if table.to_string() == old_table.to_string() {
            continue;
        }
        let entry = doc.entry(section).or_insert(Item::Table(Table::new()));
        let dst = entry
            .as_table_like_mut()
            .ok_or_else(|| format!("Invalid section {section}"))?;
        for (key, val) in table {
            if old_table
                .get(key)
                .is_some_and(|v| v.to_string() == val.to_string())
            {
                continue;
            }
            let mut fresh = val.clone();
            if let Some(old) = dst.get(key).and_then(Item::as_value) {
                *fresh.as_value_mut().unwrap().decor_mut() = old.decor().clone();
            }
            dst.insert(key, fresh);
        }
        for (key, _) in old_table {
            if !table.contains_key(key) {
                dst.remove(key);
            }
        }
    }
    let out = doc.to_string();
    if &Config::parse(&out)? != next {
        return Err("Saved values do not match the preview".into());
    }
    Ok(out)
}

pub fn save(target: &Path, expected: Option<&str>, text: &str) -> Result<(), String> {
    if target.is_symlink() {
        return Err("This file is a symlink. Edit the original TOML directly.".into());
    }
    let dir = target.parent().ok_or("Missing destination directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".settings-{}.tmp", glib::uuid_string_random()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let mut write = || -> Result<(), String> {
        file.write_all(text.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        if read(target)?.as_deref() != expected {
            return Err("The file changed elsewhere. Close and reopen settings.".into());
        }
        if expected.is_none() {
            // Do not replace a new profile created between the read and publish.
            fs::hard_link(&tmp, target).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&tmp);
            Ok(())
        } else {
            fs::rename(&tmp, target).map_err(|e| e.to_string())
        }
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_a_standalone_overlay_over_a_partial_legacy_config() {
        let old = "# custom\n[bar]\nwidth = 68 # keep\n[minimap]\nfloating = false # switch\n";
        let mut c = Config::parse(old).unwrap();
        c.bar.enabled = false;
        c.minimap.floating = true;
        c.minimap.visibility = super::super::MapVisibility::Always;
        c.minimap.layer = super::super::MapLayer::Overlay;
        c.minimap.click_through = true;
        let revised = patch(Some(old), &c).unwrap();
        assert!(revised.contains("width = 68 # keep"));
        assert!(revised.contains("floating = true # switch"));
        assert!(!revised.contains("show_viewport"));
        assert_eq!(Config::parse(&revised).unwrap(), c);
    }

    #[test]
    fn only_patch_values_that_changed() {
        let old = "# Keep me\n[theme]\naccent = '#123456'\n[bar]\nwidth = 50 # rail\n# Map\n[minimap]\nmargin = 30\n";
        let mut c = Config::parse(old).unwrap();
        c.bar.width = 60;
        c.theme.accent = None;
        c.overview.hud = false;
        let revised = patch(Some(old), &c).unwrap();
        assert_eq!(Config::parse(&revised).unwrap(), c);
        assert!(revised.contains("width = 60 # rail"));
        assert!(revised.contains("# Keep me"));
        assert!(revised.contains("# Map"));
        assert!(!revised.contains("accent"));
        assert!(!revised.contains("spacing"));
    }
    #[test]
    fn patch_dotted_keys_and_inline_tables_without_filling_in_defaults() {
        for input in ["bar.width = 60\n", "bar = {width=60}\n"] {
            let mut c = Config::parse(input).unwrap();
            c.bar.position = super::super::Side::Left;
            c.theme.accent = Some("#91cbea".into());
            let out = patch(Some(input), &c).unwrap();
            assert_eq!(Config::parse(&out).unwrap(), c);
            assert!(!out.contains("opacity"));
        }
    }
    #[test]
    fn concurrent_save_protects_user_edits() {
        let dir = std::env::temp_dir().join(format!("bar-save-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("config.toml");
        save(&file, None, "# unexpected").unwrap();
        assert!(save(&file, None, "bad").is_err());
        assert!(save(&file, Some(""), "bad").is_err());
        assert_eq!(read(&file).unwrap().unwrap(), "# unexpected");
        save(&file, Some("# unexpected"), "good").unwrap();
        assert_eq!(read(&file).unwrap().unwrap(), "good");
        let link = dir.join("managed");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(save(&link, Some("good"), "bad").is_err());
        assert_eq!(read(&link).unwrap().unwrap(), "good");
        fs::remove_file(link).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
