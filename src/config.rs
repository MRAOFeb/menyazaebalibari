//! User-facing TOML schema. The defaults preserve the original right-hand rail.
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};

pub mod file;

#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: Theme,
    pub bar: Bar,
    pub minimap: Minimap,
    pub overview: Overview,
    pub center: Center,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    #[serde(alias = "fallen-gold")]
    Gold,
    Glacier,
    Iris,
    Moss,
}
impl Preset {
    pub const ALL: [Self; 4] = [Self::Gold, Self::Glacier, Self::Iris, Self::Moss];
    pub fn color(self) -> &'static str {
        match self {
            Self::Gold => "#efc260",
            Self::Glacier => "#73cdf5",
            Self::Iris => "#c4a0ff",
            Self::Moss => "#98d998",
        }
    }
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub preset: Preset,
    pub accent: Option<String>,
    pub radius: i32,
    pub font: String,
    pub animations: bool,
}
impl Theme {
    pub fn color(&self) -> &str {
        self.accent
            .as_deref()
            .unwrap_or_else(|| self.preset.color())
    }
}
impl Default for Theme {
    fn default() -> Self {
        Self {
            preset: Preset::Gold,
            accent: None,
            radius: 12,
            font: "JetBrainsMono Nerd Font".into(),
            animations: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Module {
    Workspace,
    Clock,
    Tray,
    System,
    Wifi,
    Bluetooth,
    Speaker,
    Mic,
    Battery,
    Center,
}
impl Module {
    pub const ALL: [Self; 10] = [
        Self::Workspace,
        Self::Clock,
        Self::Tray,
        Self::System,
        Self::Wifi,
        Self::Bluetooth,
        Self::Speaker,
        Self::Mic,
        Self::Battery,
        Self::Center,
    ];
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bar {
    pub enabled: bool,
    pub position: Side,
    pub width: i32,
    pub margin: i32,
    pub spacing: i32,
    pub opacity: f64,
    pub autohide: bool,
    pub reserve_space: bool,
    pub show_layout: bool,
    pub show_overview: bool,
    pub top: Vec<Module>,
    pub middle: Vec<Module>,
    pub bottom: Vec<Module>,
}
impl Default for Bar {
    fn default() -> Self {
        use Module::*;
        Self {
            enabled: true,
            position: Side::Right,
            width: 48,
            margin: 20,
            spacing: 5,
            opacity: 0.91,
            autohide: false,
            reserve_space: true,
            show_layout: true,
            show_overview: true,
            top: vec![Workspace],
            middle: vec![Clock, Tray],
            bottom: vec![System, Wifi, Bluetooth, Speaker, Mic, Battery, Center],
        }
    }
}

impl Bar {
    /// Keep our own controls clear of a visible rail, even when maximized
    /// applications are allowed to extend under it.
    pub fn inset(&self) -> i32 {
        if self.enabled && !self.autohide {
            self.width
        } else {
            0
        }
    }

    pub fn contains(&self, module: Module) -> bool {
        self.groups().iter().any(|group| group.contains(&module))
    }

    pub fn groups(&self) -> [&[Module]; 3] {
        [&self.top, &self.middle, &self.bottom]
    }
    pub fn disabled(&self) -> Vec<Module> {
        Module::ALL
            .into_iter()
            .filter(|m| !self.contains(*m))
            .collect()
    }

    /// Drop beside a module, append at the end of a section or move to the off list.
    pub fn place(&mut self, module: Module, group: usize, before: Option<Module>) {
        if before == Some(module) || group > 3 {
            return;
        }
        let mut groups = [&mut self.top, &mut self.middle, &mut self.bottom];
        for list in groups.iter_mut() {
            list.retain(|m| *m != module);
        }
        if let Some(list) = groups.get_mut(group) {
            let index = list
                .iter()
                .position(|m| Some(*m) == before)
                .unwrap_or(list.len());
            list.insert(index, module);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}
impl Corner {
    pub const ALL: [Self; 4] = [
        Self::BottomLeft,
        Self::BottomRight,
        Self::TopLeft,
        Self::TopRight,
    ];
    pub fn left(self) -> bool {
        matches!(self, Self::BottomLeft | Self::TopLeft)
    }
    pub fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapVisibility {
    Overview,
    Always,
    Normal,
    Manual,
}

impl MapVisibility {
    pub const ALL: [Self; 4] = [Self::Overview, Self::Always, Self::Normal, Self::Manual];

    pub fn visible(self, overview: bool) -> bool {
        match self {
            Self::Overview => overview,
            Self::Always => true,
            Self::Normal => !overview,
            Self::Manual => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapLayer {
    Bottom,
    Top,
    Overlay,
}

impl MapLayer {
    pub const ALL: [Self; 3] = [Self::Bottom, Self::Top, Self::Overlay];
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Minimap {
    pub enabled: bool,
    pub compact: bool,
    pub floating: bool,
    pub visibility: MapVisibility,
    pub layer: MapLayer,
    pub show_in_fullscreen: bool,
    pub hide_when_empty: bool,
    pub click_through: bool,
    pub opacity: f64,
    pub position: Corner,
    pub width: i32,
    pub height: i32,
    pub margin: i32,
    pub show_icons: bool,
    pub show_viewport: bool,
    pub show_tooltips: bool,
}
impl Default for Minimap {
    fn default() -> Self {
        Self {
            enabled: true,
            compact: true,
            floating: true,
            visibility: MapVisibility::Overview,
            layer: MapLayer::Bottom,
            show_in_fullscreen: false,
            hide_when_empty: false,
            click_through: false,
            opacity: 1.0,
            position: Corner::BottomLeft,
            width: 200,
            height: 140,
            margin: 20,
            show_icons: true,
            show_viewport: true,
            show_tooltips: true,
        }
    }
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Overview {
    pub enabled: bool,
    pub arrows: bool,
    pub letters: bool,
    pub window_titles: bool,
    pub frames: bool,
    pub hud: bool,
    pub history_limit: usize,
    pub timeout: u64,
}
impl Default for Overview {
    fn default() -> Self {
        Self {
            enabled: true,
            arrows: true,
            letters: true,
            window_titles: true,
            frames: true,
            hud: true,
            history_limit: 64,
            timeout: 15,
        }
    }
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Center {
    pub enabled: bool,
    pub width: i32,
    pub height: i32,
    pub system_left: bool,
    pub quick: bool,
    pub sliders: bool,
    pub media: bool,
    pub system: bool,
    pub osd: bool,
}
impl Default for Center {
    fn default() -> Self {
        Self {
            enabled: true,
            width: 772,
            height: 540,
            system_left: false,
            quick: true,
            sliders: true,
            media: true,
            system: true,
            osd: true,
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        c.validate()?;
        Ok(c)
    }
    pub fn validate(&self) -> Result<(), String> {
        let color = self.theme.color().as_bytes();
        if color.len() != 7 || color[0] != b'#' || !color[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err("theme.accent must be a color in #RRGGBB format".into());
        }
        let font = &self.theme.font;
        if font.trim().is_empty()
            || font.len() > 120
            || font
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '"' | '\\' | '{' | '}' | ';'))
        {
            return Err("theme.font must be a single font family name".into());
        }
        macro_rules! range {
            ($group:ident.$key:ident, $min:literal, $max:literal) => {
                if !($min..=$max).contains(&self.$group.$key) {
                    return Err(format!(
                        "{}.{} must be between {} and {}",
                        stringify!($group),
                        stringify!($key),
                        $min,
                        $max
                    ));
                }
            };
        }
        range!(theme.radius, 0, 24);
        range!(bar.width, 48, 128);
        range!(bar.margin, 0, 96);
        range!(bar.spacing, 0, 24);
        range!(bar.opacity, 0.0, 1.0);
        range!(minimap.width, 112, 600);
        range!(minimap.height, 80, 420);
        range!(minimap.margin, 0, 120);
        range!(minimap.opacity, 0.1, 1.0);
        range!(overview.history_limit, 0, 256);
        range!(overview.timeout, 3, 120);
        range!(center.width, 380, 1400);
        range!(center.height, 250, 1200);
        let mut seen = std::collections::HashSet::new();
        for m in self.bar.groups().into_iter().flatten() {
            if !seen.insert(*m) {
                return Err(format!("bar module {m:?} occurs more than once"));
            }
        }
        if self.bar.enabled && seen.is_empty() {
            return Err("bar needs at least one module, or set bar.enabled = false".into());
        }
        if self.center.enabled
            && !(self.center.quick
                || self.center.media
                || self.center.system
                || self.center.sliders)
        {
            return Err("center needs at least one section, or set center.enabled = false".into());
        }
        Ok(())
    }
    pub fn text(&self) -> String {
        toml::to_string_pretty(self).expect("the settings schema can be serialized as TOML")
    }
}

// GTK has one main thread. Keep immutable snapshots and notify each long-lived
// component in place, so a reload never creates another tray, timer or IPC stream.
type Subscriber = Rc<dyn Fn(&Config)>;
thread_local! {
    static LIVE:RefCell<Rc<Config>>=RefCell::default();
    static SUBS:RefCell<Vec<Subscriber>>=RefCell::default();
}
pub fn current() -> Rc<Config> {
    LIVE.with_borrow(Clone::clone)
}
pub fn listen(f: impl Fn(&Config) + 'static) {
    f(&current());
    SUBS.with_borrow_mut(|list| list.push(Rc::new(f)));
}
pub fn apply(settings: Config) {
    if *current() == settings {
        return;
    }
    let cfg = Rc::new(settings);
    LIVE.with_borrow_mut(|live| *live = cfg.clone());
    for callback in SUBS.with_borrow(Clone::clone) {
        callback(&cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_defaults_and_roundtrip() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert_eq!(
            Config::parse(&Config::default().text()).unwrap(),
            Config::default()
        );
        let c = Config::parse(
            "[bar]\nposition='left'\n[overview]\nhistory_limit=0\n[theme]\npreset='glacier'",
        )
        .unwrap();
        assert_eq!(c.bar.position, Side::Left);
        assert_eq!(c.theme.color(), Preset::Glacier.color());
        assert!(c.overview.arrows);
    }
    #[test]
    fn bundled_profiles_are_valid_and_full_tracks_the_defaults() {
        let full = Config::parse(include_str!("../profiles/full.toml")).unwrap();
        assert_eq!(full, Config::default());
        let spatial = Config::parse(include_str!("../profiles/spatial.toml")).unwrap();
        assert!(spatial.minimap.enabled && spatial.overview.enabled);
        let minimal = Config::parse(include_str!("../profiles/minimal.toml")).unwrap();
        assert!(!minimal.minimap.enabled && !minimal.overview.enabled);
        assert!(minimal.bar.disabled().contains(&Module::Workspace));
        let map = Config::parse(include_str!("../profiles/minimap.toml")).unwrap();
        assert!(
            !map.bar.enabled && !map.overview.enabled && !map.center.enabled && !map.center.osd
        );
        assert!(map.minimap.enabled && map.minimap.floating && !map.minimap.compact);
        assert_eq!(map.minimap.layer, MapLayer::Overlay);
        assert_eq!(map.minimap.visibility, MapVisibility::Always);
        assert_eq!(Config::parse(&map.text()).unwrap(), map);
    }

    #[test]
    fn old_map_switches_still_gate_both_surfaces() {
        let c = Config::parse("[minimap]\ncompact=false\nfloating=false").unwrap();
        assert!(!c.minimap.compact && !c.minimap.floating);
        assert_eq!(c.minimap.visibility, MapVisibility::Overview);
        assert_eq!(c.minimap.layer, MapLayer::Bottom);
        assert!(!c.minimap.show_in_fullscreen && !c.minimap.click_through);
        assert!(c.bar.reserve_space && c.bar.show_layout && c.bar.show_overview);
    }

    #[test]
    fn rejects_ambiguous_or_invalid_options() {
        for broken in [
            "[bar]\nwidht=200",
            "[bar]\nopacity=nan",
            "[bar]\ntop=['tray']",
            "[bar]\nwidth=30",
            "[minimap]\nposition='center'",
            "[minimap]\nvisibility='sometimes'",
            "[minimap]\nlayer='foreground'",
            "[minimap]\nopacity=0.0",
            "[minimap]\nopacity=nan",
            "[minimap]\nopacity=1.01",
            "[minimap]\nclick_through='false'",
            "[overview]\nhistory_limit=300",
            "[theme]\naccent='#123asd'",
            "[theme]\nfont='\";color:red;'",
            "[bar]\nposition='upper'",
        ] {
            assert!(Config::parse(broken).is_err(), "{broken}")
        }
    }
    #[test]
    fn moving_modules_is_a_permutation_even_after_disabling() {
        let mut c = Config::default();
        c.bar.place(Module::Clock, 0, Some(Module::Workspace));
        c.bar.place(Module::Mic, 3, None);
        assert_eq!(c.bar.disabled(), [Module::Mic]);
        assert_eq!(c.bar.top, [Module::Clock, Module::Workspace]);
        assert_eq!(c.bar.middle, [Module::Tray]);
        c.bar.place(Module::Mic, 1, None);
        assert!(c.bar.disabled().is_empty());
        c.validate().unwrap();
    }
}
