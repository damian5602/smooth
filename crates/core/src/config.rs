//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::{Color, Palette};
use crate::feeds::Town;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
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

/// A tile of quick settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tile {
    Network,
    Bluetooth,
    Sound,
    Power,
    Quiet,
    Focus,
    Theme,
    Screenshot,
    ColourPicker,
    NightLight,
    Cast,
    Accessibility,
}

impl Tile {
    pub const ALL: &'static [Tile] =
        &[Tile::Network, Tile::Bluetooth, Tile::Sound, Tile::Power, Tile::Quiet, Tile::Focus, Tile::Theme, Tile::Screenshot, Tile::ColourPicker, Tile::NightLight, Tile::Cast, Tile::Accessibility];
    /// The wide ones come first, and also say how things stand.
    pub fn wide(self) -> bool {
        matches!(self, Tile::Network | Tile::Bluetooth | Tile::Sound | Tile::Power)
    }
}

/// A list without the names that this version does not know. They come from a newer one, or are typos.
fn known<'a, D: Deserializer<'a>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<toml::Value>::deserialize(d)?.into_iter().filter_map(|v| v.try_into().ok()).collect())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub quick: QuickCfg,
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
    pub strict_taskbar: bool,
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
    pub glass_theme: bool,
    pub live_refraction: bool,
    pub recording_glass: bool,
    pub glass_accent: bool,
    pub glass_fps: u16,
    pub reflections: u8,
    pub glass: Glass,
    /// 0.0 (clear) – 0.95 (nearly solid).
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
    /// What is different on single screens, by a name that stays the same when the computer starts again.
    pub screens: BTreeMap<String, OnScreen>,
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
    pub notch: bool,
    pub notch_delay_ms: u16,
    pub notch_hide_ms: u16,
    pub notch_motion: bool,
    pub drop_width: u16,
    pub drop_height: u16,
    pub drop_dot: bool,
    pub drop_shadow: bool,
    pub pill_shadow: bool,
    pub wheel_desktops: bool,
    pub wheel_volume: bool,
    /// Caps Lock, Num Lock and another sound output show for a moment.
    pub changes: bool,
    /// Keys for the music while it is pointed at.
    pub keys: bool,
    /// A line that shows how far the song is.
    pub progress: bool,
    /// The words of the song, line by line. They come from the internet.
    pub lyrics: bool,
    pub priorities: Vec<Activity>,
    pub low_battery: bool,
    pub show_status: bool,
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

/// Where a screen differs from the others. What is not said here follows the settings for all of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnScreen {
    /// There is no bar on it.
    pub off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<Hide>,
    /// Islands that are left out there.
    pub without: Vec<Island>,
}

impl Bar {
    /// Which of the screens have a bar, by their place in the list; the main one comes first in it. There is always a
    /// bar, for without any nobody could get to the settings, and which screens are connected changes.
    pub fn bars(&self, all: &[&str]) -> Vec<usize> {
        let on = |k: &str| self.all_screens && self.screens.get(k).is_none_or(|s| !s.off);
        let v: Vec<usize> = (0..all.len()).filter(|n| on(all[*n])).collect();
        if v.is_empty() {
            (0..all.len().min(1)).collect()
        } else {
            v
        }
    }
    /// Give a screen a bar or take it away. The last one stays.
    pub fn toggle_screen(&mut self, screen: &str, all: &[&str]) {
        let on = self.bars(all);
        // One that only stood in for the others has a bar of its own from here on.
        for n in &on {
            self.on_screen(all[*n], |s| s.off = false);
        }
        let has = on.iter().any(|n| all[*n] == screen);
        self.on_screen(screen, |s| s.off = has && on.len() > 1);
    }
    /// Change what is different on one screen. Nothing is kept of a screen that is like all the others.
    pub fn on_screen(&mut self, screen: &str, f: impl FnOnce(&mut OnScreen)) {
        let mut s = self.screens.remove(screen).unwrap_or_default();
        f(&mut s);
        if s != OnScreen::default() {
            self.screens.insert(screen.to_owned(), s);
        }
    }
    pub fn hide_on(&self, screen: &str) -> Hide {
        self.screens.get(screen).and_then(|s| s.hide).unwrap_or(self.hide)
    }
    /// Whether an island that is on the bar is on that of this screen too.
    pub fn islands(&self) -> impl Iterator<Item = Island> + '_ {
        self.order.iter().copied().filter(|i| self.show_status || *i != Island::Status)
    }
    pub fn is_on(&self, i: Island, screen: &str) -> bool {
        self.screens.get(screen).is_none_or(|s| !s.without.contains(&i))
    }
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickCfg {
    /// Those that are shown, in their order.
    #[serde(deserialize_with = "known")]
    pub tiles: Vec<Tile>,
    /// The brightness slider sets every screen, and not only the one it is on.
    pub all_screens: bool,
}

impl QuickCfg {
    pub fn toggle(&mut self, t: Tile) {
        if self.tiles.contains(&t) {
            self.tiles.retain(|x| *x != t);
        } else {
            self.tiles.push(t);
        }
    }
    /// Change places with the one before or after it. Wide ones and small ones stand apart.
    pub fn step(&mut self, t: Tile, back: bool) {
        let alike: Vec<usize> = (0..self.tiles.len()).filter(|i| self.tiles[*i].wide() == t.wide()).collect();
        let Some(n) = alike.iter().position(|i| self.tiles[*i] == t) else { return };
        if let Some(to) = if back { n.checked_sub(1) } else { Some(n + 1) }.and_then(|m| alike.get(m)) {
            self.tiles.swap(alike[n], *to);
        }
    }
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
    /// The break that starts by itself afterwards; 0 for none.
    pub break_minutes: i64,
    /// Minutes on the two buttons for a timer.
    pub timers: [i64; 2],
    /// So many minutes before an event the pill tells; 0 for never.
    pub remind_minutes: i64,
    /// Ring when a timer ends, instead of a short sound.
    pub ring: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
    /// How clean the air is, too.
    pub air: bool,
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
    /// Days after which it is forgotten, except for what is kept; 0 for never.
    pub forget_days: u32,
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
            strict_taskbar: false,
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
impl Look {
    pub fn max_glass_fps(&self) -> u16 {
        if self.recording_glass {
            60
        } else {
            265
        }
    }

    pub fn palette(&self, dark: bool, accent: Color) -> Palette {
        let mut p = Palette::new(dark, accent, self.tint);
        if !self.glass_theme {
            return p;
        }
        let k = self.reflections.min(100) as f32 / 100.;
        p.reflections = k;
        let white = Color::WHITE;
        if self.live_refraction && self.glass == Glass::Live && !self.glass_accent {
            // The base gradient also inherits the accent hue.
            for stop in [&mut p.tint.0, &mut p.tint.1] {
                *stop = Color::from_hsl(0., 0., stop.hsl().2).alpha(stop.a);
            }
        } else if dark {
            p.tint.0 = p.tint.0.mix(accent, 0.12).alpha(p.tint.0.a);
            p.tint.1 = p.tint.1.mix(accent, 0.055).alpha(p.tint.1.a);
        } else {
            p.tint.1 = p.tint.1.mix(p.accent, 0.075).alpha(p.tint.1.a);
        }
        if dark {
            p.dim = white.alpha(0.78);
            p.card = white.alpha(0.088);
            p.track = white.alpha(0.165);
            p.rim = white.alpha(0.16 + 0.34 * k);
            p.tint.0 = p.tint.0.mix(white, 0.13 * k).alpha(p.tint.0.a);
        } else {
            p.card = white.alpha(0.56);
            p.dim = Color::BLACK.alpha(0.72);
            p.rim = white.alpha(0.7 + 0.3 * k);
            p.tint.0 = p.tint.0.mix(white, 0.55 * k).alpha(p.tint.0.a);
        }
        p.glow = p.glow.alpha(p.glow.a + 0.04 * k);
        p
    }
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass_theme: false,
            live_refraction: false,
            recording_glass: false,
            glass_accent: true,
            glass_fps: 60,
            reflections: 60,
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
            screens: BTreeMap::new(),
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
            keys: true,
            changes: false,
            progress: false,
            lyrics: false,
            wheel_desktops: false,
            wheel_volume: false,
            pill_hover: true,
            notch: false,
            notch_delay_ms: 200,
            notch_hide_ms: 450,
            notch_motion: true,
            drop_width: 40,
            drop_height: 15,
            drop_dot: true,
            drop_shadow: true,
            pill_shadow: true,
            priorities: Activity::ALL.to_vec(),
            low_battery: true,
            show_status: true,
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
impl Default for QuickCfg {
    fn default() -> Self {
        use Tile::*;
        Self { all_screens: false, tiles: vec![Network, Bluetooth, Sound, Power, Quiet, Focus, Theme, Screenshot, ColourPicker, NightLight, Cast, Accessibility] }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25, break_minutes: 0, timers: [5, 15], remind_minutes: 0, ring: false }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius, air: false }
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
        Self { assistant: None, github: String::new(), calendars: vec![], caldav: vec![], calendar_settings: BTreeMap::new(), clipboard: true, forget_days: 0 }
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
            // Drop the keys that do not parse, keep the rest. A list only loses the entries that do not.
            let one = |k: &str, v: &toml::Value| toml::Value::Table(toml::Table::from_iter([(k.to_string(), v.clone())]));
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let fits = |v: &toml::Value| one(key, v).try_into::<T>().is_ok();
                let mut val = val.clone();
                if !fits(&val) {
                    match &mut val {
                        toml::Value::Array(a) => a.retain(|x| fits(&toml::Value::Array(vec![x.clone()]))),
                        toml::Value::Table(t) => t.retain(|k, x| fits(&one(k, x))),
                        _ => continue,
                    }
                    // With nothing left it says nothing.
                    if val.as_array().is_some_and(|a| a.is_empty()) || !fits(&val) {
                        continue;
                    }
                }
                good.insert(key.clone(), val);
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            quick: section(&t, "quick"),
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
        self.general.strict_taskbar &= self.general.replace_taskbar;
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
        self.bar.drop_width = self.bar.drop_width.clamp(30, 120);
        self.bar.drop_height = self.bar.drop_height.clamp(8, 24);
        self.bar.notch_delay_ms = self.bar.notch_delay_ms.min(600);
        self.bar.notch_hide_ms = self.bar.notch_hide_ms.clamp(100, 1500);
        self.look.glass_fps = self.look.glass_fps.clamp(30, 265);
        self.look.reflections = self.look.reflections.min(100);
        let mut seen = std::collections::HashSet::new();
        self.quick.tiles.retain(|t| seen.insert(*t));
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0., Palette::MAX_TINT) } else { 0.62 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
        self.home.break_minutes = self.home.break_minutes.clamp(0, 60);
        self.home.remind_minutes = self.home.remind_minutes.clamp(0, 24 * 60);
        self.home.timers = self.home.timers.map(|m| m.clamp(1, 180));
        for s in self.bar.screens.values_mut() {
            // The pill is what comes out when the rest of the bar is hidden.
            s.without.retain(|i| *i != Island::Pill);
        }
        self.bar.screens.retain(|_, s| *s != OnScreen::default());
        self.bar.positions.remove(&Island::Apps);
        self.bar.positions.retain(|_, v| v.is_finite());
        for v in self.bar.positions.values_mut() {
            *v = v.clamp(0.0, 1.0);
        }
    }
    /// Settings from a file that the user picked. `None` if there are none in it, so that a wrong file does not reset everything.
    pub fn given(text: &str) -> Option<Config> {
        let t: toml::Table = text.trim_start_matches('\u{feff}').parse().ok()?;
        let ours = toml::Table::try_from(Config::default()).ok()?;
        if !t.iter().any(|(k, v)| v.as_table().is_some_and(|fields| fields.keys().any(|f| ours.get(k).and_then(|s| s.get(f)).is_some()))) {
            return None;
        }
        let mut cfg: Config = t.try_into().ok()?;
        cfg.repair();
        Some(cfg)
    }

    /// Keep account data, private URLs and machine-specific permissions out of settings transfers.
    pub fn use_local(&mut self, local: &Self) {
        self.general.welcomed = local.general.welcomed;
        self.general.strict_taskbar = self.general.replace_taskbar && local.general.strict_taskbar;
        self.look.live_refraction = local.look.live_refraction;
        self.look.recording_glass = local.look.recording_glass;
        self.bar.printers.clone_from(&local.bar.printers);
        self.bar.pawnio = local.bar.pawnio;
        self.bar.network_reader = local.bar.network_reader;
        self.ai.sources.clone_from(&local.ai.sources);
        self.ai.accounts.clone_from(&local.ai.accounts);
        self.feeds = Feeds { clipboard: self.feeds.clipboard, forget_days: self.feeds.forget_days, ..local.feeds.clone() };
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
    fn strict_taskbar_is_local_and_requires_replacement() {
        let mut c = Config::parse("[general]\nreplace_taskbar = true");
        assert!(!c.general.strict_taskbar);
        c.general.strict_taskbar = true;
        let mut saved = Config::parse(&toml::to_string(&c).unwrap());
        assert!(saved.general.strict_taskbar);
        saved.use_local(&Config::default());
        assert!(!saved.general.strict_taskbar);
        c.general.replace_taskbar = false;
        c.repair();
        assert!(!c.general.strict_taskbar);
    }
    #[test]
    fn notch_is_opt_in_and_delays_are_bounded() {
        let c = Config::parse("[bar]\npill_hover = false");
        assert!(!c.bar.notch);
        assert!(c.bar.drop_shadow && c.bar.pill_shadow && c.bar.drop_dot);
        assert_eq!((c.bar.drop_width, c.bar.drop_height), (40, 15));
        assert_eq!(Config::parse("[bar]\ndrop_width = 1").bar.drop_width, 30);
        assert_eq!(Config::parse("[bar]\ndrop_height = 0").bar.drop_height, 8);
        assert_eq!((c.bar.notch_delay_ms, c.bar.notch_hide_ms), (200, 450));
        let c = Config::parse("[bar]\nnotch = true\ndrop_dot = false\ndrop_width = 999\ndrop_height = 999\ndrop_shadow = false\nnotch_delay_ms = 64000\nnotch_hide_ms = 0");
        assert!(c.bar.notch);
        assert!(!c.bar.drop_shadow && c.bar.pill_shadow && !c.bar.drop_dot);
        assert_eq!((c.bar.drop_width, c.bar.drop_height), (120, 24));
        assert_eq!((c.bar.notch_delay_ms, c.bar.notch_hide_ms), (600, 100));
    }

    #[test]
    fn glass_preserves_the_colour_mode_accent_and_existing_transparency() {
        let mut c = Config::parse("[look]\ntheme='light'\naccent='#4ade80'\ntint=0.47\nreflections=150");
        assert!(!c.look.glass_theme);
        assert_eq!(c.look.glass_fps, 60);
        assert!(!c.look.recording_glass);
        assert_eq!(Config::parse("[look]\nglass_fps = 0").look.glass_fps, 30);
        assert_eq!(Config::parse("[look]\nglass_fps = 500").look.glass_fps, 265);
        let accent = Color::parse(&c.look.accent).unwrap();
        assert_eq!(c.look.palette(true, accent).reflections, 0.);
        c.look.glass_theme = true;
        let look = Config::parse(&toml::to_string(&c).unwrap()).look;
        assert_eq!(look, c.look);
        assert_eq!(look.reflections, 100);
        for dark in [true, false] {
            let p = look.palette(dark, accent);
            let classic = Palette::new(dark, accent, look.tint);
            assert_eq!(p.accent, classic.accent);
            assert_eq!((p.tint.0.a, p.tint.1.a), (classic.tint.0.a, classic.tint.1.a));
            assert_eq!(p.reflections, 1.);
            assert!(p.rim.a > classic.rim.a);
            assert!(p.text.contrast(p.solid) >= 4.5);
        }
    }

    #[test]
    fn hiding_status_preserves_its_position() {
        let mut cfg = Config::parse("[bar]\nshow_status = false");
        let order = cfg.bar.order.clone();
        assert!(order.contains(&Island::Status) && !cfg.bar.islands().any(|i| i == Island::Status));
        cfg.bar.show_status = true;
        assert_eq!(cfg.bar.islands().collect::<Vec<_>>(), order);
    }

    #[test]
    fn neutral_gpu_glass_keeps_controls_and_opacity() {
        let mut cfg = Config::parse("[look]\nglass_theme = true\nlive_refraction = true");
        assert!(cfg.look.glass_accent);
        let green = Color::parse("#4ade80").unwrap();
        for dark in [true, false] {
            cfg.look.glass_accent = true;
            let on = cfg.look.palette(dark, green);
            cfg.look.glass_accent = false;
            let mut look = Config::parse(&toml::to_string(&cfg).unwrap()).look;
            let off = look.palette(dark, green);
            assert_eq!(on.accent, off.accent);
            assert_eq!(on.reflections, off.reflections);
            for (a, b) in [(on.tint.0, off.tint.0), (on.tint.1, off.tint.1)] {
                assert_ne!(a.r, a.g);
                assert_eq!((b.r, b.g, b.a), (b.b, b.b, a.a));
            }
            look.glass = Glass::Wallpaper;
            assert_eq!(look.palette(dark, green).tint, on.tint);
            look.glass = Glass::Live;
            look.live_refraction = false;
            assert_eq!(look.palette(dark, green).tint, on.tint);
        }
    }

    #[test]
    fn high_transparency_survives_reload_and_clears_both_gradient_stops() {
        let mut c = Config::default();
        for tint in [0.3, 0.1, 0.] {
            c.look.tint = tint;
            let mut look = Config::parse(&toml::to_string_pretty(&c).unwrap()).look;
            assert_eq!(look.tint, tint);
            for glass in [false, true] {
                look.glass_theme = glass;
                for dark in [false, true] {
                    let (top, bottom) = look.palette(dark, Color::BLACK).tint;
                    let scale = tint / 0.3;
                    let (a, b) = if dark { (0.3, 0.38) } else { (0.566, 0.626) };
                    assert!((top.a - a * scale).abs() < 1e-6);
                    assert!((bottom.a - b * scale).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn task_view_is_visible_until_disabled() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(c.bar.task_view);
        c.bar.task_view = false;
        assert!(!Config::parse(&toml::to_string_pretty(&c).unwrap()).bar.task_view);
    }
    #[test]
    fn timers_of_ones_own_stay_sensible() {
        let c = Config::parse("[home]\nbreak_minutes = 999\ntimers = [0, 45]\n");
        assert_eq!((c.home.break_minutes, c.home.timers, c.home.focus_minutes), (60, [1, 45], 25));
    }
    #[test]
    fn tiles_from_another_version_do_not_take_the_others_along() {
        use Tile::*;
        let c = Config::parse("[quick]\ntiles = [\"sound\", \"teleport\", \"night-light\", 7, \"sound\"]");
        assert_eq!(c.quick.tiles, [Sound, NightLight]);
        assert_eq!(Config::parse("[quick]\ntiles = []").quick.tiles, []);
        assert_eq!(Config::parse("[quick]\ntiles = 3").quick, QuickCfg::default());
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn transfers_exclude_connections_and_keep_local_accounts() {
        let mut current = Config::default();
        current.feeds.calendars.push("private".into());
        current.ai.sources.push("private".into());
        current.bar.pawnio = true;
        current.look.live_refraction = true;
        current.look.recording_glass = true;
        let mut copy = current.clone();
        copy.use_local(&Config::default());
        assert!(!copy.look.live_refraction && !copy.look.recording_glass);
        let serialized = toml::to_string(&copy).unwrap();
        assert!(!serialized.contains("private"));
        let mut imported = Config::given(&serialized).unwrap();
        imported.use_local(&current);
        assert_eq!(current, imported);
    }
    #[test]
    fn a_file_of_another_program_holds_no_settings() {
        for t in ["", "[package]\nname = \"smooth\"", "bar = 3", "[bar", "[bar]\nother=true", "[bar]\nhide=0"] {
            assert_eq!(Config::given(t), None, "{t:?}");
        }
        assert_eq!(Config::given("[bar]\nhide = \"always\"").unwrap().bar.hide, Hide::Always);
    }

    #[test]
    fn a_bar_on_some_screens() {
        let all = ["main", "left", "strip"];
        let mut b = Config::parse("[bar]\nmagnify = false").bar;
        assert_eq!(b.bars(&all), [0, 1, 2], "as before there was a choice");
        b.toggle_screen("strip", &all);
        assert_eq!((b.bars(&all), b.bars(&["main", "strip", "new"])), (vec![0, 1], vec![0, 2]));
        b.toggle_screen("main", &all);
        b.toggle_screen("left", &all);
        assert_eq!(b.bars(&all), [1], "the last one stays");
        // The only one with a bar is unplugged, so the main one stands in, until another is chosen beside it.
        assert_eq!(b.bars(&["main", "strip"]), [0]);
        b.toggle_screen("strip", &["main", "strip"]);
        assert_eq!((b.bars(&["main", "strip"]), b.screens.len()), (vec![0, 1], 0));
        b.all_screens = false;
        assert_eq!(b.bars(&all), [0]);
        assert!(b.bars(&[]).is_empty());
    }
    #[test]
    fn a_screen_differs_only_where_it_was_told_to() {
        let mut c = Config::parse("[bar]\nhide = 'covered'");
        c.bar.on_screen("tv", |s| s.hide = Some(Hide::Always));
        c.bar.on_screen("desk", |s| s.without = vec![Island::Disk, Island::Pill]);
        c.repair();
        let mut c = Config::parse(&toml::to_string_pretty(&c).unwrap());
        c.bar.hide = Hide::Never;
        assert_eq!((c.bar.hide_on("tv"), c.bar.hide_on("desk"), c.bar.hide_on("new")), (Hide::Always, Hide::Never, Hide::Never));
        assert_eq!((c.bar.is_on(Island::Disk, "desk"), c.bar.is_on(Island::Pill, "desk"), c.bar.is_on(Island::Disk, "tv")), (false, true, true));
        c.bar.on_screen("tv", |s| s.hide = None);
        assert!(!c.bar.screens.contains_key("tv"));
        c.bar.on_screen("desk", |s| s.without.clear());
        c.repair();
        assert!(c.bar.screens.is_empty());
        // One value of a newer version does not lose the others.
        assert!(Config::parse("[bar]\nedge = 'top'\n[bar.screens.tv]\nhide = 'later'").bar.edge == Edge::Top);
    }
    #[test]
    fn a_tile_changes_places_only_with_its_like() {
        use Tile::*;
        let mut q = QuickCfg { all_screens: false, tiles: vec![Network, Quiet, Sound, Focus] };
        q.step(Sound, true);
        assert_eq!(q.tiles, [Sound, Quiet, Network, Focus]);
        q.step(Quiet, false);
        assert_eq!(q.tiles, [Sound, Focus, Network, Quiet]);
        // The first and the last have nobody there, and one that is not shown has no place.
        for (t, back) in [(Sound, true), (Network, false), (Quiet, false), (Cast, true)] {
            q.step(t, back);
            assert_eq!(q.tiles, [Sound, Focus, Network, Quiet]);
        }
        q.toggle(Focus);
        q.toggle(Cast);
        assert_eq!(q.tiles, [Sound, Network, Quiet, Cast]);
    }
    #[test]
    fn wheel_volume_is_opt_in_and_independent_of_desktops() {
        let mut c = Config::parse("[bar]\nwheel_desktops = true");
        assert!(!c.bar.wheel_volume);
        c.bar.wheel_volume = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.wheel_volume && saved.bar.wheel_desktops);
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
    fn one_unknown_entry_does_not_cost_the_list() {
        // An island of a newer version, after going back to this one.
        let c = Config::parse("[bar]\norder = [\"tray\", \"status\", \"from-tomorrow\", \"apps\", \"pill\"]\npins = [\"a\", 7, \"b\"]\n");
        assert_eq!(c.bar.order, [Island::Tray, Island::Status, Island::Apps, Island::Pill]);
        assert_eq!(c.bar.pins, Some(vec!["a".into(), "b".into()]));
        let c = Config::parse("[ai.accounts]\nclaude = \"hidden\"\ncodex = \"somewhere\"\n");
        assert_eq!(c.ai.accounts, BTreeMap::from([("claude".into(), Seat::Hidden)]));
        // Nothing in it makes sense, or it is only whole with all its parts.
        assert_eq!(Config::parse("[bar]\norder = [\"x\", 1]\n").bar.order, Bar::default().order);
        assert_eq!(Config::parse("[weather.town]\nname = \"Rome\"\nregion = \"\"\nlat = \"x\"\nlon = 1.0\n").weather.town, None);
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
        assert_eq!(Config::parse("[look]\ntint = -1.0").look.tint, 0.);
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
