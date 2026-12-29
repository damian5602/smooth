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

choice!(Activity { Timer, Downloads, Printing, Music });
choice!(Edge { Bottom, Top });
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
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
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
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
    Batteries,
    Printers,
    Ai,
    Github,
    Assistant,
    ScreenTime,
    Wallpaper,
    Tray,
    ShowDesktop,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Disk,
        Island::Network,
        Island::Batteries,
        Island::Printers,
        Island::Ai,
        Island::Github,
        Island::Assistant,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
        Island::ShowDesktop,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `auto`, or the code of one of the languages in `i18n`.
    pub language: String,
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
    /// Ask GitHub for new versions.
    pub updates: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    pub blur: u8,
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
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub magnify: bool,
    pub middle_click_closes: bool,
    pub task_view: bool,
    pub labels: bool,
    pub disk: DiskShows,
    pub gpu: bool,
    pub cpu_chart: bool,
    pub pawnio: bool,
    pub network_reader: bool,
    pub pill_hover: bool,
    pub priorities: Vec<Activity>,
    pub low_battery: bool,
    pub printers: Vec<Printer>,
    pub hide_offline_printers: bool,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub folders: Vec<Vec<String>>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
    /// Keep `Apps` centered and let all other islands be placed manually anywhere along the bar.
    pub free_layout: bool,
    /// Prevent islands from being dragged along the bar.
    pub locked: bool,
    /// Normalized horizontal positions (`0.0..=1.0`) for manually placed non-`Apps` islands.
    pub positions: BTreeMap<Island, f32>,
}

impl Bar {
    pub fn remove_from_folder(&mut self, id: &str) {
        for group in &mut self.folders {
            group.retain(|p| p != id);
        }
        self.folders.retain(|g| g.len() > 1);
    }
    pub fn group(&mut self, first: &str, second: &str) {
        if first == second || !self.pins.as_ref().is_some_and(|pins| [first, second].iter().all(|id| pins.iter().any(|p| p == id))) {
            return;
        }
        self.remove_from_folder(second);
        if let Some(group) = self.folders.iter_mut().find(|g| g.iter().any(|p| p == first)) {
            group.push(second.into());
        } else {
            self.folders.push(vec![first.into(), second.into()]);
        }
    }
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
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
    pub builtin_index: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub spikes: bool,
    pub heat: bool,
    pub downloads: bool,
    pub torrent_port: u16,
    pub browser_downloads: bool,
    pub firefox_downloads: bool,
    pub chromium_downloads: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub save_resources: bool,
    pub cs2: bool,
    pub league: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalDav {
    /// Last colour advertised by the collection, available offline.
    pub color: Option<u32>,
    #[serde(default)]
    pub name: String,
    pub url: String,
    pub user: String,
    /// Windows DPAPI ciphertext bound to this collection and user.
    pub sealed: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub assistant: Option<Assistant>,
    pub github: String,
    pub calendars: Vec<String>,
    pub caldav: Vec<CalDav>,
    pub calendar_settings: BTreeMap<String, CalendarSettings>,
    pub clipboard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    /// Read what the Claude app and Claude Code tell.
    pub claude: bool,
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
            language: crate::i18n::AUTO.into(),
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
            updates: true,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            blur: 45,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Printer {
    pub name: String,
    pub url: String,
    #[serde(alias = "octoprint", deserialize_with = "PrinterProtocol::read")]
    pub protocol: PrinterProtocol,
    pub user: String,
    pub camera: String,
    pub sealed: Vec<u8>,
}

choice!(PrinterProtocol { Moonraker, Octoprint, Prusalink, Bambu, Creality, Duet, Repetier });

impl PrinterProtocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::Moonraker => "Moonraker",
            Self::Octoprint => "OctoPrint",
            Self::Prusalink => "PrusaLink",
            Self::Bambu => "Bambu Lab LAN",
            Self::Creality => "Creality OS",
            Self::Duet => "Duet (RRF)",
            Self::Repetier => "Repetier-Server",
        }
    }

    fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Legacy(bool),
            Named(PrinterProtocol),
        }
        Ok(match Saved::deserialize(d)? {
            Saved::Legacy(true) => Self::Octoprint,
            Saved::Legacy(false) => Self::Moonraker,
            Saved::Named(p) => p,
        })
    }
}

impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            all_screens: true,
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            hide: Hide::Never,
            reserve_space: true,
            icon_size: 26.0,
            magnify: true,
            middle_click_closes: false,
            task_view: true,
            labels: true,
            disk: DiskShows::Free,
            gpu: false,
            cpu_chart: true,
            pawnio: false,
            network_reader: false,
            pill_hover: true,
            priorities: Activity::ALL.to_vec(),
            low_battery: true,
            printers: vec![],
            hide_offline_printers: true,
            pins: None,
            hidden_apps: vec![],
            folders: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
            free_layout: false,
            locked: false,
            positions: BTreeMap::new(),
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, builtin_index: false, recent: true, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self {
            do_not_disturb: false,
            in_pill: true,
            spikes: true,
            heat: true,
            downloads: true,
            torrent_port: 0,
            browser_downloads: false,
            firefox_downloads: false,
            chromium_downloads: false,
            codes: true,
            seconds: 6,
            agents: Agents::Off,
            shots: true,
            muted: vec![],
        }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, save_resources: true, cs2: false, league: true, exes: vec![] }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarSettings {
    pub color: Option<u32>,
    pub visible: bool,
    pub minutes: u16,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self { color: None, visible: true, minutes: 30 }
    }
}

pub const CALENDAR_INTERVALS: [u16; 6] = [1, 5, 15, 30, 60, 180];

#[derive(Clone, PartialEq)]
pub enum CalendarSource {
    Ics(String),
    Dav(CalDav),
}

impl CalendarSource {
    /// Keep the original cache file names. Neither list order nor a password change affects preferences.
    pub fn key(&self) -> String {
        fn hash(s: &str) -> u64 {
            s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
        }
        match self {
            Self::Ics(url) => format!("{:016x}.ics", hash(url)),
            Self::Dav(a) => format!("{:016x}.xml", hash(&format!("{}\n{}", a.url, a.user))),
        }
    }
}

impl Feeds {
    pub fn sources(&self) -> impl Iterator<Item = CalendarSource> + '_ {
        self.calendars.iter().cloned().map(CalendarSource::Ics).chain(self.caldav.iter().cloned().map(CalendarSource::Dav))
    }

    pub fn settings(&self, key: &str) -> CalendarSettings {
        self.calendar_settings.get(key).copied().unwrap_or_default()
    }

    pub fn add_caldav(&mut self, mut account: CalDav) {
        if let Some(old) = self.caldav.iter_mut().find(|a| a.url == account.url && a.user == account.user) {
            account.color = account.color.or(old.color);
            if account.name.is_empty() {
                account.name.clone_from(&old.name);
            }
            *old = account;
        } else {
            self.caldav.push(account);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assistant {
    pub url: String,
    pub entities: Vec<String>,
    pub token: Vec<u8>,
}
impl Default for Feeds {
    fn default() -> Self {
        Self { assistant: None, github: String::new(), calendars: vec![], caldav: vec![], calendar_settings: BTreeMap::new(), clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, claude: true, codex: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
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
#[test]
fn pill_priorities_are_complete_and_unique() {
    let c = Config::parse(
        "[bar]
priorities=['music','music','timer']
[look]
blur=150",
    );
    assert_eq!(c.bar.priorities, [Activity::Music, Activity::Timer, Activity::Downloads, Activity::Printing]);
    assert_eq!(c.look.blur, 100);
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
        };
        c.repair();
        c
    }
    /// Does anything need the notifications of other programs? If not, nobody reads them.
    pub fn reads_notifications(&self) -> bool {
        self.home.notifications || self.alerts.in_pill || self.alerts.codes
    }
    pub fn repair(&mut self) {
        for setting in self.feeds.calendar_settings.values_mut() {
            if !CALENDAR_INTERVALS.contains(&setting.minutes) {
                setting.minutes = CalendarSettings::default().minutes;
            }
        }
        // A language this version does not have, from a newer one or a typo, follows the system.
        if crate::i18n::find(&self.general.language).is_none() {
            self.general.language = crate::i18n::AUTO.into();
        }
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        let mut order = Vec::new();
        for &item in self.bar.priorities.iter().chain(Activity::ALL) {
            if !order.contains(&item) {
                order.push(item);
            }
        }
        self.bar.priorities = order;
        self.look.blur = self.look.blur.min(100);
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
        self.bar.positions.remove(&Island::Apps);
        self.bar.positions.retain(|_, v| v.is_finite());
        for v in self.bar.positions.values_mut() {
            *v = v.clamp(0.0, 1.0);
        }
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
    fn task_view_is_visible_until_disabled() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(c.bar.task_view);
        c.bar.task_view = false;
        assert!(!Config::parse(&toml::to_string_pretty(&c).unwrap()).bar.task_view);
    }
    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::parse("[feeds]\ncalendars = ['https://example.org/a.ics']");
        assert_eq!(c.feeds.calendars, ["https://example.org/a.ics"]);
        assert!(c.feeds.caldav.is_empty());
        c.feeds.caldav.push(CalDav { color: Some(0x1862ab), name: "Home".into(), url: "https://example.org/home/".into(), user: "a".into(), sealed: "abc0".into() });
        let key = c.feeds.sources().last().unwrap().key();
        assert_eq!(c.feeds.settings(&key).minutes, 30);
        c.feeds.calendar_settings.insert(key.clone(), CalendarSettings { color: Some(0xf472b6), visible: false, minutes: 15 });
        let mut a = c.feeds.caldav[0].clone();
        a.sealed = "def0".into();
        c.feeds.add_caldav(a);
        assert_eq!(c.feeds.sources().last().unwrap().key(), key);
        assert!(!c.feeds.settings(&key).visible);
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        assert!(!c.bar.order.contains(&Island::ShowDesktop));
        c.bar.order.push(Island::ShowDesktop);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn folders_do_not_change_pin_order_or_keep_orphans() {
        let mut b = Config::default().bar;
        b.pins = Some(vec!["a".into(), "b".into(), "c".into()]);
        b.group("a", "b");
        b.group("a", "c");
        b.group("a", "missing");
        assert_eq!(b.folders[0], ["a", "b", "c"]);
        b.remove_from_folder("a");
        assert_eq!(b.folders[0], ["b", "c"]);
        b.remove_from_folder("b");
        assert!(b.folders.is_empty());
    }
    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn languages_round_trip() {
        for lang in ["auto", "en", "pl", "ru"] {
            let c = Config::parse(&format!("[general]\nlanguage = \"{lang}\"\n"));
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
            assert_eq!(c.general.language, lang);
        }
        assert_eq!(Config::parse("[general]\nlanguage = \"unknown\"\n").general.language, "auto");
    }
    #[test]
    fn printer_settings_round_trip_and_old_bars_keep_the_chart() {
        let mut cfg = Config::parse("[bar]\ngpu = true");
        assert!(cfg.bar.cpu_chart && cfg.bar.printers.is_empty());
        assert!(!cfg.bar.pawnio);
        cfg.bar.pawnio = true;
        cfg.bar.cpu_chart = false;
        let old = Config::parse("[[bar.printers]]\noctoprint = true\nsealed = [1,2]\n[[bar.printers]]\noctoprint = false");
        assert_eq!(old.bar.printers[0].protocol, PrinterProtocol::Octoprint);
        assert_eq!(old.bar.printers[0].sealed, [1, 2]);
        assert_eq!(old.bar.printers[1].protocol, PrinterProtocol::Moonraker);
        for &protocol in PrinterProtocol::ALL {
            cfg.bar.printers.push(Printer { protocol, user: "maker".into(), ..Default::default() });
        }
        cfg.bar.order.push(Island::Printers);
        cfg.bar.printers.push(Printer { name: "Workshop".into(), url: "http://printer.local".into(), sealed: vec![0, 255, 42], ..Default::default() });
        let saved = toml::to_string(&cfg).unwrap();
        assert_eq!(Config::parse(&saved).bar, cfg.bar);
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
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn pawnio_choice_survives_saves_and_restarts() {
        let path = std::env::temp_dir().join(format!("smooth-pawnio-{}.toml", std::process::id()));
        let mut cfg = Config::default();
        for enabled in [true, false] {
            cfg.bar.pawnio = enabled;
            cfg.bar.network_reader = enabled;
            cfg.save(&path).unwrap();
            cfg = Config::load(&path);
            assert_eq!(cfg.bar.pawnio, enabled);
            assert_eq!(cfg.bar.network_reader, enabled);
        }
        let _ = std::fs::remove_file(path);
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
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
    #[test]
    fn manual_island_positions_round_trip_and_repair() {
        let mut c = Config::default();
        assert!(!c.bar.free_layout && !c.bar.locked && c.bar.positions.is_empty());
        c.bar.free_layout = true;
        c.bar.locked = true;
        c.bar.positions.insert(Island::Cpu, 0.05);
        c.bar.positions.insert(Island::Pill, 0.72);
        c.bar.positions.insert(Island::ShowDesktop, 1.0);
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text), c);

        let mut bad = Config::default();
        bad.bar.positions.insert(Island::Apps, 0.2);
        bad.bar.positions.insert(Island::Cpu, -0.5);
        bad.bar.positions.insert(Island::Memory, 1.8);
        bad.bar.positions.insert(Island::Disk, f32::NAN);
        bad.bar.positions.insert(Island::Network, f32::INFINITY);
        bad.repair();
        assert!(!bad.bar.positions.contains_key(&Island::Apps));
        assert!(!bad.bar.positions.contains_key(&Island::Disk));
        assert!(!bad.bar.positions.contains_key(&Island::Network));
        assert_eq!(bad.bar.positions.get(&Island::Cpu), Some(&0.0));
        assert_eq!(bad.bar.positions.get(&Island::Memory), Some(&1.0));
    }
}
