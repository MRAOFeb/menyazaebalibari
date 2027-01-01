use crate::config::{self, file};
use std::{
    path::PathBuf,
    process::{Command, ExitCode},
};

const HELP: &str = "mzb (menyazaebalibari) — GTK 4 side panel for Wayland

Usage: menyazaebalibari [COMMAND]

  --settings              Edit the panel with a live preview
  --open-center           Open the control center on the canvas
  --open-here             Toggle the control center beside the bar
  --toggle-minimap        Show or hide the floating DriftWM map for this session
  --reload                Reload the current configuration
  --overview              Show all windows or center the selected one
  --hints                 Select a window by letter
  --cancel                Restore the view saved on entering overview
  --search                Search window titles with fuzzel
  --check-config [PATH]   Check a TOML file without starting GTK
  --diagnose              Report saved settings and live DriftWM layers without titles
  --print-default         Print a complete default configuration
  --version               Print the version
  --help                  Show this help";

pub fn helper(search: bool) -> Option<PathBuf> {
    let base = gtk4::glib::user_config_dir();
    let name = if search {
        "window-search.py"
    } else {
        "overview.py"
    };
    let installed = base.join(env!("CARGO_PKG_NAME")).join("driftwm").join(name);
    installed.is_file().then_some(installed)
}

/// A signed width is passed to both hotkey and in-panel launches. A negative
/// inset reserves the left edge. Hidden panels don't reserve canvas space.
pub fn rail_argument(bar: &config::Bar) -> String {
    let width = if bar.position == config::Side::Left {
        -bar.inset()
    } else {
        bar.inset()
    };
    format!("--rail={width}")
}

fn script(command: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let cfg = if command != "--cancel" && file::path().exists() {
        file::load(&file::path())?
    } else {
        config::Config::default()
    };
    if !cfg.overview.enabled || command == "--hints" && !cfg.overview.letters {
        return Err("This navigation feature is disabled in config.toml".into());
    }
    let search = command == "--search";
    let script = helper(search).ok_or("Install the spatial or full profile first")?;
    let mut cmd = Command::new("python3");
    cmd.arg(script);
    if !search {
        cmd.arg(rail_argument(&cfg.bar));
    }
    if matches!(command, "--cancel" | "--hints") {
        cmd.arg(command);
    }
    Err(format!("python3: {}", cmd.exec()))
}

pub fn standalone(args: &[String]) -> Result<Option<ExitCode>, String> {
    match args {
        [] => return Ok(None),
        [command, ..] if command == "--check-config" && args.len() <= 2 => {
            let p = args.get(1).map(PathBuf::from).unwrap_or_else(file::path);
            file::load(&p)?;
            println!("OK {}", p.display());
        }
        [command] => match command.as_str() {
            "-h" | "--help" => println!("{HELP}"),
            "-V" | "--version" => {
                println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
            }
            "--print-default" => print!("{}", config::Config::default().text()),
            "--diagnose" => {
                let text = file::read(&file::path())?;
                let cfg = config::Config::parse(text.as_deref().unwrap_or_default())?;
                let m = &cfg.minimap;
                let compact = cfg.bar.enabled
                    && cfg.bar.contains(config::Module::Workspace)
                    && m.enabled
                    && m.compact;
                let source = if text.is_some() { "Saved" } else { "Default" };
                println!(
                    "{source} settings · panel={} compact={} floating={} mode={:?} layer={:?}",
                    cfg.bar.enabled,
                    compact,
                    m.enabled && m.floating,
                    m.visibility,
                    m.layer
                );
                println!(
                    "Floating map · fullscreen={} hide_when_empty={} click_through={}",
                    m.show_in_fullscreen, m.hide_when_empty, m.click_through
                );
                println!("{}", crate::widgets::workspaces::diagnose()?);
            }
            "--overview" | "--hints" | "--search" | "--cancel" => script(command)?,
            "--reload" => {
                file::load(&file::path())?;
                return Ok(None);
            }
            "--settings" | "--open-center" | "--open-here" | "--toggle-minimap" => return Ok(None),
            _ => return Err(HELP.into()),
        },
        _ => return Err(HELP.into()),
    }
    Ok(Some(ExitCode::SUCCESS))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inset_tracks_the_visible_edge() {
        let mut bar = config::Bar::default();
        assert_eq!(rail_argument(&bar), "--rail=48");
        bar.position = config::Side::Left;
        bar.width = 87;
        assert_eq!(rail_argument(&bar), "--rail=-87");
        bar.autohide = true;
        assert_eq!(rail_argument(&bar), "--rail=0");
        bar.autohide = false;
        bar.enabled = false;
        assert_eq!(rail_argument(&bar), "--rail=0");
    }
}
