//! Project hints for generic terminal titles. Never inspect command lines,
//! environment, terminal buffers or repository contents.
use std::{
    collections::HashMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};

use super::MapWindow;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Kind {
    Terminal,
    Shell,
    Editor,
}

fn terminal(name: &str) -> bool {
    matches!(
        name,
        "kitty"
            | "alacritty"
            | "foot"
            | "ghostty"
            | "com.mitchellh.ghostty"
            | "wezterm"
            | "wezterm-gui"
            | "org.wezfurlong.wezterm"
            | "konsole"
            | "org.kde.konsole"
            | "xterm"
            | "gnome-terminal"
            | "gnome-terminal-"
            | "org.gnome.terminal"
            | "org.gnome.console"
            | "kgx"
    )
}

fn program(name: &str) -> Option<Kind> {
    match name {
        "nvim" | "neovim" => Some(Kind::Editor),
        "bash" | "sh" | "zsh" | "fish" | "nu" | "dash" | "ksh" => Some(Kind::Shell),
        _ => None,
    }
}

// Some terminal programs publish a new title for every spinner frame.
// Strip just the isolated braille animation, so an idle overview can stay idle.
fn stable_title(title: &str) -> &str {
    if let Some((head, rest)) = title.split_once(' ')
        && head.chars().count() == 1
        && head.starts_with(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
        && !rest.trim().is_empty()
    {
        return rest.trim_start();
    }
    title
}

fn generic(app: &str, title: &str) -> Option<Kind> {
    if !terminal(&app.to_ascii_lowercase()) {
        return None;
    }
    let title = title.trim().to_lowercase();
    let mut words = title.split_whitespace();
    let name = words.next().unwrap_or("");
    if matches!(name, "nvim" | "neovim") {
        return match (words.next(), words.next(), words.next()) {
            (None | Some("." | "./" | "-s" | "+sessionrestore"), None, None)
            | (Some("-s"), Some("session.vim" | "./session.vim"), None) => Some(Kind::Editor),
            _ => None,
        };
    }
    match title.as_str() {
        "" | "terminal" => Some(Kind::Terminal),
        "~" => Some(Kind::Shell),
        s if terminal(s) => Some(Kind::Terminal),
        s => program(s.trim_start_matches('-')),
    }
}

type CacheKey = (Option<u64>, u32, Kind);

// Fuzzel needs the same project names as the overview. Resolve only generic
// terminal titles, on demand, without writing project names to disk.
pub(super) fn search_titles(windows: &[MapWindow]) -> HashMap<String, String> {
    windows
        .iter()
        .filter_map(|w| {
            let kind = generic(&w.app_id, stable_title(&w.title))?;
            Some((w.id?.to_string(), resolve(w.pid?, kind)?))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Projects {
    cache: HashMap<CacheKey, (Instant, Option<String>)>,
}

impl Projects {
    pub(super) fn annotate(&mut self, windows: &mut [MapWindow]) {
        // Negative results are cached too. A moving camera emits a snapshot per frame.
        let now = Instant::now();
        self.cache
            .retain(|_, (at, _)| now.duration_since(*at) < Duration::from_secs(2));
        for w in windows {
            if terminal(&w.app_id.to_ascii_lowercase()) {
                let title = stable_title(&w.title);
                if title.len() != w.title.len() {
                    w.title = title.to_owned();
                }
            }
            let (Some(pid), Some(kind)) = (w.pid, generic(&w.app_id, &w.title)) else {
                continue;
            };
            let (_, label) = self
                .cache
                .entry((w.id, pid, kind))
                .or_insert_with(|| (now, resolve(pid, kind)));
            if let Some(label) = label {
                w.title.clone_from(label);
            }
        }
    }
}

struct Process {
    name: String,
    parent: u32,
    group: u32,
    session: u32,
    tty: i32,
    foreground: i32,
}

impl Process {
    fn read(pid: u32) -> Option<Self> {
        Self::parse(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
    }

    fn parse(stat: &str) -> Option<Self> {
        // The comm field itself can contain spaces and right parentheses.
        let (name, rest) = stat.split_once('(')?.1.rsplit_once(')')?;
        let mut fields = rest.split_whitespace().skip(1); // state
        Some(Self {
            name: name.to_ascii_lowercase(),
            parent: fields.next()?.parse().ok()?,
            group: fields.next()?.parse().ok()?,
            session: fields.next()?.parse().ok()?,
            tty: fields.next()?.parse().ok()?,
            foreground: fields.next()?.parse().ok()?,
        })
    }
}

// Each terminal tab owns a PTY. Follow its foreground process group directly,
// skipping background jobs and editor children (LSP servers, git, etc.).
fn choose(
    pid: u32,
    kind: Kind,
    children: &[u32],
    read: impl Fn(u32) -> Option<Process>,
) -> Option<(u32, Kind)> {
    let mut found = None;
    for &id in children {
        let child = read(id)?;
        if child.parent != pid || child.tty == 0 || child.foreground <= 0 {
            continue;
        }
        let fg = child.foreground as u32;
        let leader = read(fg)?;
        if leader.session != child.session
            || leader.tty != child.tty
            || leader.group != fg
            || leader.foreground != child.foreground
        {
            return None;
        }
        let Some(actual) = program(&leader.name) else {
            if kind == Kind::Terminal {
                return None;
            }
            continue;
        };
        if kind != Kind::Terminal && actual != kind {
            continue;
        }
        if found.is_some_and(|prev| prev != (fg, actual)) {
            return None; // no reliable active tab when two PTYs match
        }
        found = Some((fg, actual));
    }
    found
}

fn resolve(pid: u32, kind: Kind) -> Option<String> {
    if !terminal(&Process::read(pid)?.name) {
        return None;
    }
    // Linux exposes children per thread. Never enumerate the global process list.
    let mut children: Vec<u32> = Vec::new();
    for (i, task) in fs::read_dir(format!("/proc/{pid}/task")).ok()?.enumerate() {
        if i >= 128 {
            return None;
        }
        let ids = fs::read_to_string(task.ok()?.path().join("children")).ok()?;
        for id in ids.split_whitespace() {
            if children.len() >= 64 {
                return None;
            }
            children.push(id.parse().ok()?);
        }
    }
    let (fg, actual) = choose(pid, kind, &children, Process::read)?;
    let cwd = fs::read_link(format!("/proc/{fg}/cwd")).ok()?;
    let label = project(&cwd, |dir| dir.join(".git").symlink_metadata().is_ok())?;
    Some(if actual == Kind::Editor {
        format!("{label} · nvim")
    } else {
        label
    })
}

fn project(cwd: &Path, is_repo: impl Fn(&Path) -> bool) -> Option<String> {
    if !cwd.is_absolute() || cwd.to_str()?.ends_with(" (deleted)") {
        return None;
    }
    let root = cwd.ancestors().take(16).find(|p| is_repo(p)).unwrap_or(cwd);
    if std::env::home_dir().as_deref() == Some(root) {
        return Some("~".into());
    }
    let name = root.file_name()?.to_str()?.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return None;
    }
    let mut label: String = name.chars().take(32).collect();
    if label.len() < name.len() {
        label.push('…');
    }
    Some(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_a_leading_spinner() {
        assert_eq!(stable_title("⠹ Project | shell"), "Project | shell");
        assert_eq!(stable_title("⠸ Project | shell"), "Project | shell");
        assert_eq!(stable_title("⠹⠴ Project"), "⠹⠴ Project");
        assert_eq!(stable_title("A project"), "A project");
        assert_eq!(stable_title("⠴"), "⠴");
    }

    #[test]
    fn preserves_specific_titles() {
        assert_eq!(generic("kitty", "nvim ."), Some(Kind::Editor));
        assert_eq!(generic("kitty", "nvim -S Session.vim"), Some(Kind::Editor));
        assert_eq!(generic("kitty", "zsh"), Some(Kind::Shell));
        assert_eq!(generic("Alacritty", "Terminal"), Some(Kind::Terminal));
        assert_eq!(generic("kitty", "nvim src/main.rs"), None);
        assert_eq!(generic("kitty", "ssh host"), None);
        assert_eq!(generic("browser", "nvim ."), None);
    }

    #[test]
    fn follows_foreground_group_and_rejects_ambiguous_tabs() {
        let read = |pid| {
            Process::parse(match pid {
                10 => "10 (zsh) S 1 10 10 111 11",
                11 => "11 (nvim) S 10 11 10 111 11",
                12 => "12 (helper) with spaces) S 1 12 12 0 -1",
                20 => "20 (bash) S 1 20 20 222 20",
                21 => "21 (zsh) S 1 21 21 223 11",
                30 => "30 (nvim) S 1 30 30 333 30",
                _ => return None,
            })
        };
        assert_eq!(
            choose(1, Kind::Editor, &[10, 12, 20], read),
            Some((11, Kind::Editor))
        );
        assert_eq!(
            choose(1, Kind::Shell, &[10, 20], read),
            Some((20, Kind::Shell))
        );
        assert_eq!(choose(1, Kind::Terminal, &[10, 20], read), None);
        assert_eq!(choose(1, Kind::Editor, &[10, 30], read), None);
        assert_eq!(choose(1, Kind::Editor, &[21], read), None);
    }

    #[test]
    fn nearest_repo_or_basename_only() {
        let cwd = Path::new("/fixtures/outer/inner/src");
        assert_eq!(
            project(cwd, |p| p.ends_with("outer") || p.ends_with("inner")).as_deref(),
            Some("inner")
        );
        assert_eq!(project(cwd, |_| false).as_deref(), Some("src"));
        if let Some(home) = std::env::home_dir() {
            assert_eq!(project(&home, |_| false).as_deref(), Some("~"));
        }
        assert_eq!(project(Path::new("/old (deleted)"), |_| false), None);
    }
}
