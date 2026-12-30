//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(Edge { Bottom, Top });
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Lang { Auto, En, Pl });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Disk,
    Network,
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Custom,
}

impl Island {
    pub const ALL: &'static [Island] =
        &[Island::Status, Island::Pill, Island::Apps, Island::Memory, Island::Cpu, Island::Disk, Island::Network, Island::Ai, Island::Github, Island::ScreenTime, Island::Wallpaper, Island::Custom];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
    /// The system readings. They belong together, on the same side of the pill.
    pub fn system(self) -> bool {
        matches!(self, Island::Disk | Island::Memory | Island::Cpu)
    }
}

/// Where an island belongs when it is switched back on: beside its own kind,
/// never simply at the far end of the bar. Switching Memory off and on used
/// to exile it to the extreme right, away from Disk and Processor.
pub fn insert_island(order: &mut Vec<Island>, island: Island) {
    use Island::*;
    const HOME: &[Island] = &[Disk, Memory, Cpu, Network, Status, Pill, Apps, Ai, Github, ScreenTime, Wallpaper, Custom];
    if order.contains(&island) {
        return;
    }
    let rank = |i: Island| HOME.iter().position(|h| *h == i).unwrap_or(HOME.len());
    let at = order.iter().position(|i| rank(*i) > rank(island)).unwrap_or(order.len());
    order.insert(at, island);
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
    /// User-defined JSON metric widgets; empty means no fetching at all.
    pub widgets: Vec<WidgetCfg>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Lang,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Kept for old files. New versions are only looked for by hand, in Settings;
    /// this is always repaired to false so nothing is asked in the background.
    pub updates: bool,
    /// Write step-aside/activation decisions to debug.log. Off by default;
    /// only for diagnosing game/Alt+Tab trouble.
    pub debug_log: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub marquee: bool,
    pub album_colour: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    pub all_screens: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    pub magnify: bool,
    pub labels: bool,
    /// A wireless mouse's battery beside the laptop's, asked of its
    /// dongle every few minutes. Nothing is shown when no mouse answers.
    pub mouse_battery: bool,
    /// Experiment: answer HSHELL_GETMINRECT with the bar icon's place so
    /// windows minimise to / restore from their icon. Off until proven.
    pub animate_from_icons: bool,
    /// Show a voice pill while Discord is using the microphone. Off by default.
    pub voice_pill: bool,
    /// The current lyric line in the pill, when lyrics are on at all.
    pub lyrics_line: bool,
    /// The pill lives at the top centre as a dynamic island instead of in
    /// the bar. Same pill, same news; no extra process or polling.
    pub dynamic_island: bool,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    /// Fetch synced lyrics from LRCLIB for the playing song. Off by default:
    /// it is the one media feature that sends a song title off the PC.
    pub lyrics: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

/// Whether the shell must let go of the keyboard: any full-screen window in
/// front counts, whatever program it is. (The old rule only recognised Steam
/// paths and D3D-fullscreen reports, so an Epic game kept the hook and ate
/// Win+R / Win+D / Alt+Tab.) A full-screen video steps aside too: native
/// Windows keys there are the right behaviour anyway.
/// Packaged apps known to never surface while Smooth is in the way, so
/// launching one steps Smooth aside first. Only apps proven to need it:
/// stepping aside for every packaged app broke normal ones (MSI Centre
/// opened a small non-closable window over the returned taskbar, and the
/// restore did not always re-hide it, leaving two taskbars).
pub fn needs_launch_step_aside(id: &str) -> bool {
    id.starts_with("Facebook.Muse_") && id.contains('!')
}

pub fn step_aside_for_game(enabled: bool, front_fullscreen: bool, covered: bool, d3d_fullscreen: bool) -> bool {
    enabled && (front_fullscreen || covered && d3d_fullscreen)
}

/// Hold step-aside through the nobody-in-front transient after a game
/// activation: the game drops foreground for a moment mid display-mode
/// change, and ending step-aside then (hook restart, taskbar re-hide,
/// overlay raise, display rebuild) knocks it back to minimised. Hold
/// while the game window is still in front, or while nobody is, for a
/// grace period; end only when something else actually comes forward.
pub fn hold_step_aside(was_game: bool, present: bool, front: isize, game_front: isize, nobody_ms: u64) -> bool {
    was_game && present && (front == game_front && front != 0 || front == 0 && nobody_ms < 5000)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

/// One custom metric widget: a JSON file or HTTPS address plus a dotted
/// path into it, e.g. `sales.today`. No headers are supported on purpose, so
/// no other service's key is ever stored in this file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetCfg {
    pub name: String,
    /// Local JSON file path or an `https://` address.
    pub source: String,
    /// Dotted path, with numbers for arrays: `data.0.value`.
    pub path: String,
    pub unit: String,
    /// Optional `https://` page a click opens.
    pub link: String,
    /// Never below five minutes; see `Config::repair`.
    pub refresh_minutes: u32,
}
impl Default for WidgetCfg {
    fn default() -> Self {
        Self { name: String::new(), source: String::new(), path: String::new(), unit: String::new(), link: String::new(), refresh_minutes: 15 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    pub codex: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: Lang::Auto,
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: false,
            updates: false,
            debug_log: false,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            all_screens: true,
            hide: Hide::Never,
            reserve_space: true,
            magnify: true,
            labels: true,
            mouse_battery: true,
            animate_from_icons: false,
            voice_pill: false,
            lyrics_line: true,
            dynamic_island: false,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, lyrics: false, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { do_not_disturb: false, in_pill: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, codex: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
            widgets: t.get("widgets").and_then(|v| v.clone().try_into().ok()).unwrap_or_default(),
        };
        c.repair();
        c
    }
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        // Disk, Memory and Processor stay together on one side of the pill,
        // whatever size the bar is and however an older file left them. A
        // separated trio is gathered, in its usual order, where its first
        // member already was; a trio that is together keeps the order it has.
        let trio: Vec<Island> = self.bar.order.iter().copied().filter(|i| i.system()).collect();
        if trio.len() > 1 {
            let first = self.bar.order.iter().position(|i| i.system()).unwrap_or(0);
            let together = self.bar.order[first..first + trio.len()].iter().all(|i| i.system());
            if !together {
                self.bar.order.retain(|i| !i.system());
                for (n, i) in [Island::Disk, Island::Memory, Island::Cpu].into_iter().filter(|i| trio.contains(i)).enumerate() {
                    self.bar.order.insert(first + n, i);
                }
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        if !self.look.accent.is_empty() && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        // Updates are manual-only: an old `updates = true` must not restart background checks.
        self.general.updates = false;
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
        // Bounded on purpose: at most a dozen tiny readings, refreshed rarely.
        self.widgets.truncate(12);
        for w in &mut self.widgets {
            w.name = w.name.trim().chars().take(40).collect();
            w.source = w.source.trim().chars().take(500).collect();
            w.path = w.path.trim().chars().take(200).collect();
            w.unit = w.unit.trim().chars().take(12).collect();
            w.link = if w.link.trim().starts_with("https://") { w.link.trim().chars().take(500).collect() } else { String::new() };
            w.refresh_minutes = w.refresh_minutes.clamp(5, 1440);
        }
        self.widgets.retain(|w| !w.name.is_empty() && !w.source.is_empty());
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn any_fullscreen_window_gets_the_keyboard() {
        // Epic/other-launcher game: full screen in front, no D3D report. Must step aside.
        assert!(step_aside_for_game(true, true, true, false));
        assert!(step_aside_for_game(true, false, true, true), "D3D fullscreen report");
        assert!(!step_aside_for_game(true, false, false, false), "desktop");
        assert!(!step_aside_for_game(true, false, false, true), "report alone, nothing covered");
        assert!(!step_aside_for_game(false, true, true, true), "setting off");
        assert!(!Config::default().general.debug_log);
        assert!(hold_step_aside(true, true, 7, 7, 0), "game still in front");
        assert!(hold_step_aside(true, true, 0, 7, 1200), "nobody in front, within grace");
        assert!(!hold_step_aside(true, true, 0, 7, 6000), "grace over");
        assert!(!hold_step_aside(true, true, 9, 7, 0), "something else came forward");
        assert!(!hold_step_aside(true, false, 0, 7, 0), "game gone");
        assert!(!hold_step_aside(false, true, 0, 0, 0), "was not stepped aside");
    }
    #[test]
    fn system_islands_stay_together_at_every_size() {
        use Island::*;
        // Memory exiled to the extreme right, as switching it off and on
        // used to leave it: gathered back beside Disk and Processor.
        for size in ["small", "normal", "large", "larger"] {
            let c = Config::parse(&format!("[general]\nsize = \"{size}\"\n[bar]\norder = [\"disk\", \"cpu\", \"status\", \"pill\", \"apps\", \"ai\", \"memory\"]\n"));
            assert_eq!(c.bar.order, [Disk, Memory, Cpu, Status, Pill, Apps, Ai], "size {size}");
        }
        // Switching Memory back on puts it with its own kind, not at the end.
        let mut order = vec![Disk, Cpu, Status, Pill, Apps, Ai];
        insert_island(&mut order, Memory);
        assert_eq!(order, [Disk, Memory, Cpu, Status, Pill, Apps, Ai]);
        // A trio already together keeps the order it was arranged in.
        let c = Config::parse("[bar]\norder = [\"cpu\", \"memory\", \"disk\", \"status\", \"pill\", \"apps\"]\n");
        assert_eq!(c.bar.order, [Cpu, Memory, Disk, Status, Pill, Apps]);
    }
    #[test]
    fn launch_step_aside_only_for_apps_proven_to_need_it() {
        assert!(needs_launch_step_aside("Facebook.Muse_8xx8rvfyw5nnt!App"));
        // MSI Centre and other packaged apps launch normally.
        assert!(!needs_launch_step_aside("9426MICRO-STARINTERNATION.MSICenter_kzh8wxbdkxb8p!App"));
        assert!(!needs_launch_step_aside("Microsoft.WindowsStore_8wekyb3d8bbwe!App"));
        assert!(!needs_launch_step_aside("Facebook.Muse"));
        assert!(!Config::default().bar.dynamic_island, "dynamic island is opt-in");
    }
    #[test]
    fn updates_are_manual_only() {
        assert!(!Config::default().general.updates);
        assert!(!Config::parse("[general]\nupdates = true\n").general.updates, "an old file cannot turn background checks back on");
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
    }
}
