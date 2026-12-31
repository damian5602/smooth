//! Everything the interface can show, and everything it can ask for.
use smooth_compose::Bitmap;
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Activity, Agents, AppsOn, CalDav, CalendarSource, Config, Feeds, Hide, Island};
use smooth_core::date::{countdown, minutes, Date};
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::Event;
use smooth_core::lyrics::{self, Line};
use smooth_core::release::{Memory, Release, Version};
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::Plan;
use smooth_core::Rect;
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    Calendar,
    Events(DayView),
    /// Snapshot, originating calendar and whether to return to the full day list.
    Event(Rc<Event>, DayView, bool),
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Update,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayView {
    Home,
    Calendar,
}

impl What {
    /// The bar button that opened this page, including nested pages.
    pub fn bar_target(&self) -> &What {
        match self {
            What::Quick(Quick::Sound | Quick::Power) => self,
            What::Quick(_) => &What::Quick(Quick::Main),
            What::Events(DayView::Calendar) | What::Event(_, DayView::Calendar, _) => &What::Calendar,
            What::Events(DayView::Home) | What::Event(_, DayView::Home, _) => &What::Home,
            _ => self,
        }
    }

    pub fn agenda_back(&self) -> Option<What> {
        match self {
            What::Event(_, view, true) => Some(What::Events(*view)),
            What::Events(_) | What::Event(..) => Some(self.bar_target().clone()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    Folder(String),
    Group(String),
    App(String),
    StartApp(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    System,
    Power,
    Players,
    PrinterProtocol,
    /// The languages to choose from.
    Language,
    /// The screens to change the settings for.
    Screens,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Pill,
    Motion,
    Games,
    Downloads,
    General,
    Look,
    Bar,
    Home,
    Quick,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Assistant,
    Calendars,
    Printers,
    Privacy,
    Shell,
    About,
}
impl Page {
    pub const GROUPS: [&[Page]; 7] = [
        &[Page::General, Page::Keys],
        &[Page::Bar, Page::Pill],
        &[Page::Look, Page::Motion],
        &[Page::Search, Page::Home, Page::Quick],
        &[Page::Alerts, Page::Games],
        &[Page::Feeds, Page::Calendars, Page::Printers, Page::Assistant, Page::Downloads, Page::Ai],
        &[Page::Privacy, Page::Shell, Page::About],
    ];
    pub fn all() -> impl Iterator<Item = Page> {
        Self::GROUPS.into_iter().flatten().copied()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
    /// The words of the song.
    Lyrics,
    Downloads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    SettingsSearch,
    TorrentPort,
    Search,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    HaUrl,
    HaIds,
    HaSearch,
    HaToken,
    Calendar,
    CalDavUrl,
    CalDavUser,
    CalDavPassword,
    PrinterName,
    PrinterUrl,
    PrinterUser,
    PrinterKey,
    PrinterCamera,
    /// A file or address with limits.
    Limits,
    Name,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
}

impl Field {
    pub fn secret(self) -> bool {
        matches!(self, Self::WifiPassword | Self::CalDavPassword | Self::PrinterKey | Self::HaToken)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CalendarError {
    Access,
    Missing,
    Network,
    Invalid,
}

#[derive(Default)]
pub struct CalendarData {
    pub name: String,
    pub color: Option<u32>,
    pub events: Vec<Event>,
    pub synced: Option<i64>,
    pub error: Option<CalendarError>,
}

pub struct AgendaItem<'a> {
    pub event: Cow<'a, Event>,
    pub own: Option<usize>,
}

pub struct Calendar {
    pub source: CalendarSource,
    pub key: String,
    pub data: CalendarData,
    pub pending: Option<u64>,
    pub checked: Option<Instant>,
}

impl Calendar {
    pub fn color(&self) -> Option<u32> {
        match &self.source {
            CalendarSource::Dav(a) => a.color,
            CalendarSource::Ics(_) => self.data.color,
        }
    }

    pub fn name(&self) -> &str {
        match &self.source {
            CalendarSource::Dav(a) if !a.name.is_empty() => &a.name,
            CalendarSource::Dav(a) => a.url.split('?').next().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or("CalDAV"),
            CalendarSource::Ics(_) if !self.data.name.is_empty() => &self.data.name,
            CalendarSource::Ics(url) => url.strip_prefix("https://").unwrap_or(url).split(['/', '?']).next().unwrap_or("ICS"),
        }
    }

    pub fn next(&self, feeds: &Feeds, now: Instant) -> Instant {
        self.checked.map_or(now, |at| at + Duration::from_secs(u64::from(feeds.settings(&self.key).minutes) * 60))
    }
}

pub enum Discovery {
    Idle,
    Searching(u64),
    Finished(Result<Vec<CalDav>, CalendarError>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    Blur,
    Reflections,
    GlassFps,
    DropWidth,
    DropHeight,
    NotchDelay,
    NotchHide,
    IconSize,
}

impl Slide {
    pub const THUMB: f32 = 32.;

    pub fn has_thumb(&self, glass: bool) -> bool {
        match self {
            Self::Volume | Self::Brightness(_) | Self::App(_) => true,
            Self::Seek => false,
            _ => glass,
        }
    }

    /// Range of the centre of the thumb, shared by drawing and pointer input.
    pub fn travel(&self, r: Rect, glass: bool) -> Rect {
        let inset = match self {
            Self::Seek => 0.,
            _ if self.has_thumb(glass) => Self::THUMB / 2.,
            _ => r.h / 2.,
        };
        r.inset(inset, 0.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// Which programs of Claude tell its limits. Claude Code has to be connected; the app is read as well then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Claude {
    Off,
    App,
    Code,
}

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    RevealNotch,
    FindSetting(Page, Option<Island>, f32),
    SettingsNav(Page, usize),
    SettingsGroup(Option<Page>),
    BrowserDownloads(bool),
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    /// Go to that second of the song.
    Seek(f64),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    Uninstall(String),
    HideApp(String),
    Group(String, Option<String>),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    MinimizeSettings,
    RebuildIndex,
    RefreshCalendar(usize),
    Discover(Option<usize>),
    EndDiscovery,
    Ha(crate::ha::Action),
    ShowDesktop,
    TaskView,
    RunDialog,
    Terminal(bool),
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Stopwatch,
    /// Go on for five more minutes with what is over.
    Snooze,
    /// Go to a video call.
    Join(String),
    Tab(Tab),
    /// Change the settings for this screen, or for all.
    Only(Option<String>),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    /// Copy the words in a picture.
    Words(String),
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    OpenNoticeWindow(isize, u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    CopyCode,
    Day(Date),
    Forecast(usize),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    Bluetooth(bool),
    /// Connect a paired device, or let it go.
    Device(windows::core::GUID, bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    ShellSettings(u8),
    Reveal(String),
    Copy(String),
    Town(Town),
    IslandOptions(Island),
    PrinterProtocol(smooth_core::config::PrinterProtocol),
    EditPrinter(Option<usize>),
    SelectPrinter(usize),
    OpenPrinter(usize),
    RemovePrinter(usize),
    PawnIo(bool),
    NetworkRates(bool),
    NetworkReader(bool),
    RefreshPrinters,
    ConfirmHome(bool),
    HomePrinter(usize),
    Set(Change),
    Autostart(bool),
    StrictTaskbar(bool),
    CounterStrike(bool),
    Cli(bool, bool),
    /// Write the settings into a file of the user's choice, or take them from one.
    KeepSettings,
    LoadSettings,
    Claude(Claude),
    /// Ask for a new version now.
    LookForUpdate,
    DismissUpdate(Version),
    Update(Version),
    ColorPicker,
    Quit,
    RestartExplorer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Timer {
    /// In seconds; 0 for a stopwatch.
    pub total: i64,
    /// When it ends, or for a stopwatch when it began.
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn new(secs: i64, focus: bool) -> Timer {
        Timer { total: secs, ends: Instant::now() + Duration::from_secs(secs.max(1) as u64), paused: None, focus }
    }
    /// A stopwatch that has been going for so long.
    pub fn up(gone: Duration) -> Timer {
        let now = Instant::now();
        Timer { total: 0, ends: now.checked_sub(gone).unwrap_or(now), paused: None, focus: false }
    }
    pub fn counts_up(&self) -> bool {
        self.total == 0
    }
    /// What is left, or what has passed on a stopwatch.
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| if self.counts_up() { self.ends.elapsed() } else { self.ends.saturating_duration_since(Instant::now()) })
    }
    pub fn over(&self) -> bool {
        !self.counts_up() && self.paused.is_none() && self.left().is_zero()
    }
    /// The time to show, and how much of the ring is full.
    pub fn shown(&self) -> (String, f32) {
        let left = self.left().as_secs_f32();
        if self.counts_up() {
            (countdown(left as i64), left % 60.0 / 60.0)
        } else {
            (countdown(left.ceil() as i64), left / self.total as f32)
        }
    }
    pub fn go_on(&mut self) {
        if let Some(t) = self.paused.take() {
            self.ends = if self.counts_up() { Timer::up(t).ends } else { Instant::now() + t };
        }
    }
}

/// Something the pill says for a few seconds.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    Window(isize, u32),
    Stats,
    /// A thread of T3 Code.
    Thread(String),
    Download {
        source: &'static str,
        failed: bool,
    },
    Printer {
        index: usize,
        failed: bool,
    },
    Update,
    /// A timer that is over; whether it was one to focus.
    Timer(bool),
    /// Something in the calendar, with the address if it is a video call.
    Event(Option<String>),
}

/// What is known about new versions.
#[derive(Clone, Debug, Default)]
pub struct Update {
    pub memory: Memory,
    /// The newest one, which may be the one that is running.
    pub release: Option<Release>,
    pub stage: Stage,
    /// When GitHub answered last, in local time.
    pub looked: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Rest,
    Looking,
    Fetching(f32),
    /// In place; this copy is about to end.
    Ready,
    Failed(String),
}
impl Update {
    /// A version newer than this one.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.version > Version::own())
    }
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Fetching(_) | Stage::Ready)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// The pill of one screen is pointed at while it shows music, and has keys for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub monitor: isize,
    /// How wide it was. It stays that way, or the keys would run away from the pointer with the next song.
    pub width: f32,
    /// Paused with them: the music stays, whatever else there is to show, so that it can go on.
    pub hold: bool,
}

/// Something small that has just changed: a sign, what it is, and how it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub glyph: char,
    pub what: String,
    pub how: &'static str,
    pub until: Instant,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    UpdateOffer(Version),
    Update,
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    /// Something small that has just changed.
    Hint,
    Toast,
    Shot,
    Code,
    Timer,
    Print,
    Download,
    Transfer(isize, os::tray::Progress),
    Media,
    /// Start time, title and optional calendar colour.
    Next(i64, String, Option<u32>),
    Idle,
}

pub const HISTORY: usize = 60;

pub struct State {
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub hint: Option<Hint>,
    pub notch_open: Option<isize>,
    pub notch_song: bool,
    pub keys: Option<Keys>,
    /// The words of the song that plays. None of them can be known, too; `None` means nobody has said yet.
    pub lyrics: Option<Arc<[Line]>>,
    pub track: Option<os::media::Track>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub adjusting: Option<Slide>,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub printers: crate::printers::Monitor,
    pub pill_choice: Option<(Activity, usize)>,
    pub pill_transition: Option<(Instant, f32, f32)>,
    pub setting_scroll: std::cell::Cell<Option<f32>>,
    pub settings_group: Option<Page>,
    pub settings_nav: Option<(Page, usize)>,
    pub downloads: Vec<os::downloads::Download>,
    pub local_notices: VecDeque<(String, String, To)>,
    pub download_notices: VecDeque<(os::downloads::Download, bool)>,
    pub island_options: Option<Island>,
    pub league: Option<isize>,
    pub game_monitor: Option<isize>,
    pub cs2: Option<isize>,
    pub cs2_status: os::web::cs2::Status,
    pub cs2_fx: Option<Instant>,
    pub game_status: os::web::league::Match,
    pub stats: os::stats::Stats,
    pub network_apps: Option<Vec<(String, u64)>>,
    pub rate_mode: bool,
    pub rate_busy: bool,
    pub rates: Option<Vec<os::stats::traffic::Rate>>,
    pub history: VecDeque<os::stats::Stats>,
    pub history_cursor: Option<usize>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub chat_badges: crate::chat::Badges,
    pub toast: Option<Toast>,
    pub notice_pending: Option<Pill>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    pub app_volume: Option<(String, Option<f32>)>,
    /// Width before the first wheel step on each monitor.
    pub app_volume_widths: HashMap<isize, f32>,
    pub badges: HashMap<isize, Rc<Bitmap>>,
    pub native: HashMap<isize, os::tray::Progress>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    /// The day whose hours the weather shows.
    pub forecast: usize,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub calendar_request: u64,
    pub calendars: Vec<Calendar>,
    pub discovery: Discovery,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub assistant: Option<Vec<os::web::assistant::Entity>>,
    pub lights: crate::ha::Controls,
    pub ha_query: Option<Instant>,
    pub ha_session: Option<os::web::assistant::Session>,
    pub ha: crate::ha::Setup,
    pub github: Vec<(Date, u8, u32)>,
    pub update: Update,
    pub preview: Option<Rc<Bitmap>>,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    pub calendar_month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub index: os::files::Progress,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    /// Whether Windows can read words in pictures; asked when it first matters.
    pub reads: Option<bool>,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    /// All screens with a bar.
    pub bars: Vec<isize>,
    /// All that are connected, the main one first, with a bar or without.
    pub displays: Vec<Display>,
    /// The one the settings are changed for, if not for all of them.
    pub only: Option<String>,
    pub cli: [bool; 2],
    pub claude_ready: bool,
    pub autostart: bool,
    pub pawnio_busy: bool,
}

/// A screen, as the settings list it.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub monitor: isize,
    /// Stays the same when the computer or the screen starts again.
    pub key: String,
    pub name: String,
}
impl Display {
    /// Two of the same make get a number, from left to right.
    pub fn list(all: &[os::util::Monitor], names: &HashMap<String, os::util::MonitorName>) -> Vec<Display> {
        let name = |m: &os::util::Monitor| match names.get(&m.name) {
            Some(n) if !n.label.is_empty() => n.label.clone(),
            _ => tr("Screen {}").replace("{}", m.name.trim_start_matches(|c: char| !c.is_ascii_digit())),
        };
        let path = |m: &os::util::Monitor| names.get(&m.name).map(|n| &n.path);
        let display = |m: &os::util::Monitor| {
            let label = name(m);
            let same = || all.iter().filter(|o| name(o) == label);
            let before = same().filter(|o| (o.x, o.y) < (m.x, m.y)).count();
            Display {
                monitor: m.id,
                // Some virtual screens share one path. Their names in Windows are different.
                key: path(m).filter(|p| all.iter().filter(|o| path(o) == Some(*p)).count() == 1).unwrap_or(&m.name).clone(),
                name: if same().count() > 1 { format!("{label} ({})", before + 1) } else { label },
            }
        };
        all.iter().map(display).collect()
    }
}

impl State {
    pub fn music(&self) -> Option<&os::media::Track> {
        self.track.as_ref()
    }
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = smooth_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        let mut st = State {
            pal: cfg.look.palette(true, accent),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            hint: None,
            notch_open: None,
            notch_song: false,
            keys: None,
            lyrics: None,
            track: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            adjusting: None,
            net: Default::default(),
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            in_use: Default::default(),
            printers: Default::default(),
            pill_choice: None,
            pill_transition: None,
            setting_scroll: Default::default(),
            settings_group: Some(Page::General),
            settings_nav: None,
            downloads: vec![],
            local_notices: Default::default(),
            download_notices: VecDeque::new(),
            island_options: None,
            league: None,
            game_monitor: None,
            cs2: None,
            cs2_status: Default::default(),
            cs2_fx: None,
            game_status: Default::default(),
            stats: Default::default(),
            network_apps: Some(vec![]),
            rate_mode: false,
            rate_busy: false,
            rates: Some(vec![]),
            history: Default::default(),
            history_cursor: None,
            top: vec![],
            notes: vec![],
            notes_denied: false,
            chat_badges: Default::default(),
            toast: None,
            notice_pending: None,
            code: None,
            shot: None,
            volume_until: None,
            app_volume: None,
            app_volume_widths: HashMap::new(),
            badges: HashMap::new(),
            native: HashMap::new(),
            tray: vec![],
            weather: None,
            forecast: 0,
            towns: vec![],
            events: vec![],
            calendar_request: 0,
            calendars: vec![],
            discovery: Discovery::Idle,
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            found: Default::default(),
            assistant: None,
            lights: Default::default(),
            ha_query: None,
            ha_session: None,
            ha: Default::default(),
            github: vec![],
            update: Update::default(),
            preview: None,
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            calendar_month: true,
            drafts: Default::default(),
            field: None,
            index: Default::default(),
            results: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            reads: None,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            bars: vec![],
            displays: vec![],
            only: None,
            cli: [false; 2],
            claude_ready: false,
            autostart: false,
            pawnio_busy: false,
        };
        st.update_calendars();
        st
    }

    pub fn update_calendars(&mut self) {
        let mut old = std::mem::take(&mut self.calendars);
        self.calendars = self
            .cfg
            .feeds
            .sources()
            .map(|source| {
                if let Some(i) = old.iter().position(|c| c.source == source) {
                    return old.swap_remove(i);
                }
                Calendar { key: source.key(), source, data: CalendarData::default(), pending: None, checked: None }
            })
            .collect();
        self.visible_events();
    }

    /// Waiting for an in-flight request needs no timer. Its reply schedules the next refresh.
    pub fn due_calendars(&mut self, now: Instant) -> (Vec<(u64, CalendarSource)>, Option<Instant>) {
        let mut due = Vec::new();
        let mut next = None;
        for c in &mut self.calendars {
            if c.pending.is_some() {
                continue;
            }
            let at = c.next(&self.cfg.feeds, now);
            if at <= now {
                self.calendar_request += 1;
                c.pending = Some(self.calendar_request);
                due.push((self.calendar_request, c.source.clone()));
            } else {
                next = Some(at.min(next.unwrap_or(at)));
            }
        }
        (due, next)
    }

    pub fn visible_events(&mut self) {
        self.events.clear();
        for calendar in &self.calendars {
            let pref = self.cfg.feeds.settings(&calendar.key);
            if pref.visible {
                let name: Arc<str> = calendar.name().into();
                self.events.extend(calendar.data.events.iter().cloned().map(|mut e| {
                    e.color = pref.color.or(e.color).or(calendar.color());
                    e.calendar = name.clone();
                    e
                }));
            }
        }
        self.events.sort_by_key(|e| e.start);
    }

    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use smooth_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The bar uses neither file previews nor the wallpaper chooser's thumbnails.
    pub fn trim_previews(&mut self) {
        self.icons.get_mut().retain(|k, _| !k.starts_with("preview:") && !k.starts_with("wall:"));
        self.wallpapers.clear();
    }

    pub fn update_tray(&mut self, next: Vec<os::tray::Icon>) {
        let icons = self.icons.get_mut();
        for i in next.len()..self.tray.len() {
            icons.remove(&format!("tray:{i}"));
        }
        for (i, t) in next.iter().enumerate() {
            let key = format!("tray:{i}");
            if let Some((old, new)) = self.tray.get(i).and_then(|icon| icon.image.as_ref()).zip(t.image.as_ref()) {
                if Arc::ptr_eq(old, new) && icons.get(&key).is_some_and(Option::is_some) {
                    continue;
                }
            }
            icons.insert(key, t.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone())));
        }
        self.tray = next;
    }

    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    pub fn fix_rustcord_sender(&self, n: &mut os::notify::Note) {
        use smooth_core::tasks::{rustcord_target, rustcord_update};
        if let Some(target) = rustcord_target(&n.aumid) {
            if let Some(a) = self.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&target) || a.id.eq_ignore_ascii_case(&target)) {
                n.aumid.clone_from(&a.id);
                n.app.clone_from(&a.name);
            }
        }
        if rustcord_update(&n.app) || rustcord_update(&n.aumid) {
            n.app = "RustCord".into();
        }
    }

    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn player_name(&self, app: &str) -> String {
        if let Some(a) = self.app(app) {
            return a.name.clone();
        }
        let id = app.split('_').next().unwrap_or(app).to_ascii_lowercase();
        match id.as_str() {
            "spotifyab.spotifymusic" | "spotify.exe" | "spotify" => "Spotify".into(),
            "appleinc.applemusicwin" => "Apple Music".into(),
            "microsoft.zunemusic" => "Media Player".into(),
            "vlc.exe" => "VLC".into(),
            "msedge" | "msedge.exe" => "Microsoft Edge".into(),
            "chrome.exe" => "Chrome".into(),
            "firefox.exe" => "Firefox".into(),
            _ => self.app_name(app),
        }
    }

    pub fn app_paths<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::once(id)
            .chain(self.app(id).map(|a| a.target.as_str()))
            .chain(self.wins.iter().filter(move |w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).map(|w| w.exe.as_str()))
            .filter(|s| !s.is_empty())
    }
    pub fn explorer_transfer(&self) -> Option<(isize, os::tray::Progress)> {
        self.wins.iter().filter(|w| w.exe.rsplit('\\').next().is_some_and(|s| s.eq_ignore_ascii_case("explorer.exe"))).find_map(|w| self.native.get(&w.hwnd).map(|p| (w.hwnd, *p)))
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let on = self.cfg.bar.apps_on;
        self.bars.len() > 1 && (on == AppsOn::Own || on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// Whether a window counts as being on a screen. Those on a screen without a bar are with the main one, or no bar had them.
    fn belongs(&self, w: &os::wins::Win, monitor: isize) -> bool {
        w.monitor == monitor || monitor == self.main && !self.bars.contains(&w.monitor)
    }
    /// The screens that can differ from each other. One alone follows the settings for all of them.
    pub fn choice(&self) -> &[Display] {
        if self.cfg.bar.all_screens && self.displays.len() > 1 {
            &self.displays
        } else {
            &[]
        }
    }
    pub fn only(&self) -> Option<&Display> {
        self.choice().iter().find(|d| Some(&d.key) == self.only.as_ref())
    }
    /// What the settings call a screen.
    fn key(&self, monitor: isize) -> &str {
        self.choice().iter().find(|d| d.monitor == monitor).map_or("", |d| &d.key)
    }
    pub fn notch_on(&self, monitor: isize) -> bool {
        self.cfg.bar.notch && self.game_monitor != Some(monitor)
    }
    pub fn notch_closed(&self, monitor: isize) -> bool {
        self.notch_on(monitor)
            && self.notch_open != Some(monitor)
            && match self.pill() {
                Pill::Toast | Pill::Volume | Pill::Hint | Pill::Shot | Pill::Code | Pill::Update => false,
                Pill::Media => !self.notch_song,
                _ => true,
            }
    }
    pub fn hide_on(&self, monitor: isize) -> Hide {
        self.cfg.bar.hide_on(self.key(monitor))
    }
    /// The islands of a screen, from left to right.
    pub fn islands_on(&self, monitor: isize) -> impl Iterator<Item = Island> + '_ {
        let key = self.key(monitor);
        self.cfg.bar.islands().filter(move |i| self.cfg.bar.is_on(*i, key))
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        let mut tasks = if self.own_only(monitor) {
            smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && self.belongs(w, monitor)))
        } else {
            self.tasks.clone()
        };
        if !self.own_only(monitor) || monitor == self.main {
            for group in &self.cfg.bar.folders {
                let mut members = group.iter().filter(|id| tasks.iter().any(|t| t.pinned && &t.id == *id));
                let Some(head) = members.next() else { continue };
                let mut windows = Vec::new();
                tasks.retain(|t| {
                    let inside = t.pinned && &t.id != head && group.contains(&t.id);
                    if inside {
                        windows.extend_from_slice(&t.windows);
                    }
                    !inside
                });
                if let Some(task) = tasks.iter_mut().find(|t| &t.id == head) {
                    task.windows.extend(windows);
                }
            }
        }
        tasks
    }
    pub fn folder(&self, id: &str, monitor: isize) -> Option<&Vec<String>> {
        if self.own_only(monitor) && monitor != self.main {
            return None;
        }
        self.cfg.bar.folders.iter().find(|g| {
            let mut active = g.iter().filter(|p| self.tasks.iter().any(|t| t.pinned && t.id == **p));
            active.next().is_some_and(|p| p == id) && active.next().is_some()
        })
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| self.belongs(w, monitor)).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn activities(&self) -> impl Iterator<Item = (Activity, usize)> + '_ {
        self.cfg
            .bar
            .priorities
            .iter()
            .copied()
            .filter(|a| match a {
                Activity::Timer => self.timer.is_some(),
                Activity::Downloads => !self.downloads.is_empty(),
                Activity::Music => self.track.as_ref().is_some_and(|t| t.playing || self.keys.is_some_and(|k| k.hold)),
                Activity::Printing => {
                    use os::web::printer::Phase;
                    let i = self.printers.on_bar();
                    self.cfg.bar.printers.get(i).is_some() && self.printers.reports.get(&i).is_some_and(|r| matches!(r.phase, Phase::Printing | Phase::Paused))
                }
            })
            .flat_map(|activity| {
                let count = if activity == Activity::Downloads { self.downloads.len() } else { 1 };
                (0..count).map(move |index| (activity, index))
            })
    }

    pub fn active_pill(&self) -> Option<(Activity, usize)> {
        self.pill_choice.filter(|a| self.activities().any(|b| *a == b)).or_else(|| self.activities().next())
    }

    pub fn pill_download(&self) -> usize {
        match self.pill_choice {
            Some((Activity::Downloads, i)) => i,
            _ => 0,
        }
    }

    pub fn set_downloads(&mut self, next: Vec<os::downloads::Download>) {
        let i = self.pill_download();
        let old = self.downloads.get(i);
        let same = |d: &os::downloads::Download| old.is_some_and(|o| o.source == d.source && o.name == d.name);
        let from = self.progress(i);
        if matches!(self.pill_choice, Some((Activity::Downloads, _))) && !next.get(i).is_some_and(same) {
            self.pill_choice = next.iter().position(same).map(|j| (Activity::Downloads, j));
        }
        self.pill_transition = next.get(self.pill_download()).filter(|d| same(d)).and_then(|d| {
            let to = d.percent? as f32 / 100.;
            (self.look.animations && to > from && to < 1.).then_some((Instant::now(), from, to))
        });
        self.downloads = next;
    }

    pub fn cycle_pill(&mut self, steps: i32) {
        let options: Vec<_> = self.activities().collect();
        if options.len() < 2 {
            return;
        }
        let current = options.iter().position(|a| Some(*a) == self.pill_choice).unwrap_or_default();
        self.pill_choice = Some(options[(current as i32 - steps).rem_euclid(options.len() as i32) as usize]);
        self.pill_transition = None;
    }

    pub fn progress(&self, index: usize) -> f32 {
        if let Some((since, start, end)) = self.pill_transition.filter(|_| index == self.pill_download()) {
            let t = (since.elapsed().as_secs_f32() / 0.42).min(1.);
            return start + (end - start) * t * t * (3. - 2. * t);
        }
        self.downloads.get(index).and_then(|d| d.percent).unwrap_or(0.) as f32 / 100.
    }

    pub fn local_preview(&mut self) {
        if self.preview.is_none() && self.update.newer().is_none() {
            if let Ok(p) = os::image::decode(include_bytes!(concat!("../../../docs/releases/", env!("CARGO_PKG_VERSION"), "/preview.png")), 1200) {
                self.preview = Some(Bitmap::new(p.w, p.h, p.bgra));
            }
        }
    }
    pub fn quiet(&self) -> bool {
        self.cfg.alerts.do_not_disturb || self.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }

    pub fn show_game_notice(&self, recent_code: bool) -> bool {
        self.cfg.alerts.in_pill
            && !self.quiet()
            && match self.pill() {
                Pill::Toast => true,
                Pill::Code => recent_code,
                _ => false,
            }
    }

    pub fn update_offer(&self) -> Option<Version> {
        if !self.cfg.general.updates || self.update.busy() || self.quiet() {
            return None;
        }
        let version = self.update.newer()?.version;
        self.update.memory.offers(version).then_some(version)
    }

    /// The number of the line that is being sung.
    pub fn line(&self) -> Option<usize> {
        lyrics::line_at(self.lyrics.as_ref()?, self.music()?.now())
    }
    /// Consume once for all monitors, even if volume feedback briefly covers the message.
    pub fn take_notice(&mut self) -> bool {
        let Some(pending) = &self.notice_pending else { return false };
        if self.quiet()
            || match pending {
                Pill::Toast => self.toast.is_none(),
                Pill::Code => self.code.is_none(),
                _ => true,
            }
        {
            self.notice_pending = None;
            return false;
        }
        if self.pill() != *pending {
            return false;
        }
        self.notice_pending = None;
        true
    }

    pub fn pill(&self) -> Pill {
        if self.update.busy() {
            return Pill::Update;
        }
        let now = Instant::now();
        let toast = self.toast.as_ref().map(|t| t.until).filter(|t| *t > now);
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if self.hint.as_ref().is_some_and(|h| h.until > now) {
            Pill::Hint
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Pill::Shot
        } else if toast.is_some() {
            Pill::Toast
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if let Some(version) = self.update_offer() {
            Pill::UpdateOffer(version)
        } else if let Some((h, p)) = self.explorer_transfer() {
            Pill::Transfer(h, p)
        } else if let Some((active, _)) = self.active_pill() {
            match active {
                Activity::Timer => Pill::Timer,
                Activity::Downloads => Pill::Download,
                Activity::Music => Pill::Media,
                Activity::Printing => Pill::Print,
            }
        } else if let Some((start, title, color)) = self.next_event() {
            Pill::Next(start, title.into(), color)
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str, Option<u32>)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str(), e.color));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str(), None));
        events.chain(own).filter(|e| (self.now - 300..=self.now + 3600).contains(&e.0)).min_by_key(|e| e.0)
    }
    /// The address of the video call that starts then, once it is time to go there.
    pub fn call(&self, start: i64) -> Option<&String> {
        self.events.iter().filter(|e| e.start == start && start - self.now <= 600).find_map(|e| e.link.as_ref())
    }
    /// Keep the real start and end for details, including events spanning several days.
    pub fn agenda(&self, day: Date) -> Vec<AgendaItem<'_>> {
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self.events.iter().filter(|e| e.start < b && e.end.max(e.start + 1) > a).map(|e| AgendaItem { event: Cow::Borrowed(e), own: None }).collect();
        v.extend(
            self.own
                .iter()
                .enumerate()
                .filter(|(_, e)| e.start >= a && e.start < b)
                .map(|(i, e)| AgendaItem { event: Cow::Owned(Event { title: e.title.clone(), start: e.start, end: e.start, all_day: e.start == a, ..Event::default() }), own: Some(i) }),
        );
        v.sort_by(|x, y| {
            let time = |e: &Event| if e.all_day { a } else { e.start };
            time(&x.event).cmp(&time(&y.event)).then(x.event.title.cmp(&y.event.title))
        });
        v
    }
    pub fn unread(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
pub mod tests {
    pub fn track(app: &str, playing: bool) -> os::media::Track {
        let (title, artist) = ("Northern Lights".into(), "The Quiet Hours".into());
        os::media::Track {
            app: app.into(),
            title,
            artist,
            cover: None,
            playing,
            position: 0.0,
            duration: 200.0,
            at: Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            can_play_pause: true,
            picked: None,
        }
    }
    use super::*;
    #[test]
    fn idle_trim_keeps_bar_icons_and_tray_updates_reuse_pixels() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let mut icon = os::tray::Icon::default();
        icon.image = Some(Arc::new(Pixels { w: 1, h: 1, bgra: vec![0; 4] }));
        st.update_tray(vec![icon.clone(), icon.clone()]);
        let bitmap = st.icon("tray:0").unwrap();
        st.icons.get_mut().insert("wall:demo".into(), Some(bitmap.clone()));
        st.icons.get_mut().insert("preview:demo".into(), Some(bitmap.clone()));
        st.trim_previews();
        st.update_tray(vec![icon]);
        assert_eq!(st.icons.borrow().len(), 1);
        assert!(Rc::ptr_eq(&bitmap, &st.icon("tray:0").unwrap()));
    }

    #[test]
    fn rustcord_balloon_and_notification_use_the_installed_app() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let exe = r"C:\Apps\RustCord\rustcord.exe";
        st.apps.push(os::apps::App { id: exe.into(), name: "RustCord".into(), ..Default::default() });
        let mut n = os::notify::Note { id: 1, app: "rustcord.old".into(), aumid: r"C:\Apps\RustCord\rustcord.old2".into(), title: "hello".into(), body: String::new(), at: 0, face: None, click: None };
        st.fix_rustcord_sender(&mut n);
        assert_eq!((n.aumid.as_str(), n.app.as_str(), n.title.as_str()), (exe, "RustCord", "hello"));
        assert_eq!(st.sender(&n), exe);
    }

    #[test]
    fn folders_keep_windows_and_restore_the_underlying_order() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.cfg.bar.pins = Some(vec!["first".into(), "second".into()]);
        st.tasks = vec![Task { id: "first".into(), pinned: true, windows: vec![10] }, Task { id: "second".into(), pinned: true, windows: vec![11, 12] }];
        st.cfg.bar.group("first", "second");
        let shown = st.tasks_on(1);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].windows, [10, 11, 12]);
        assert_eq!(st.folder("first", 1).unwrap().len(), 2);
        st.cfg.bar.remove_from_folder("first");
        assert_eq!(st.tasks_on(1).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    }
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        (st.main, st.bars) = (1, vec![1, 2]);
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // Nor may a window on a screen without a bar go missing.
        st.wins.push(os::wins::Win { hwnd: 13, title: "x".into(), aumid: "c".into(), exe: String::new(), pid: 1, minimized: false, monitor: 3 });
        st.owner.insert(13, "c".into());
        st.tasks.push(task("c", &[13], false));
        assert_eq!((shown(&st, 1), shown(&st, 2), windows(&st, "c", 1)), ("pin0 a1 b1 c1".into(), "a1".into(), vec![13]));
        // With a single bar nothing is left out.
        st.bars = vec![1];
        assert_eq!(shown(&st, 1), "pin0 a2 b1 c1");
    }
    #[test]
    fn screens_are_told_apart() {
        let m = |id, n: u8, x| os::util::Monitor { id, name: format!(r"\\.\DISPLAY{n}"), x, y: 0, w: 1920, h: 1080, scale: 1.0, primary: id == 1 };
        let all = [m(1, 1, 0), m(2, 2, -1920), m(3, 3, 1920), m(4, 4, 3840), m(5, 5, 5760)];
        let name = |n: u8, path: &str, label: &str| (format!(r"\\.\DISPLAY{n}"), os::util::MonitorName { path: path.into(), label: label.into() });
        let names = HashMap::from([name(1, "p1", "Desk"), name(2, "p2", "Desk"), name(3, "p3", ""), name(4, "twin", "Glasses"), name(5, "twin", "Remote")]);
        let v = Display::list(&all, &names);
        assert_eq!(v.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Desk (2)", "Desk (1)", "Screen 3", "Glasses", "Remote"]);
        assert_eq!(v.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["p1", "p2", "p3", r"\\.\DISPLAY4", r"\\.\DISPLAY5"]);
    }
    #[test]
    fn what_is_said_of_one_screen_counts_beside_others() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let display = |monitor, key: &str| Display { monitor, key: key.into(), name: key.into() };
        st.displays = vec![display(1, "desk"), display(2, "tv")];
        st.cfg.bar.on_screen("tv", |s| (s.hide, s.without) = (Some(Hide::Always), vec![Island::Status]));
        st.only = Some("tv".into());
        assert_eq!((st.hide_on(1), st.hide_on(2), st.only().map(|d| d.monitor)), (Hide::Never, Hide::Always, Some(2)));
        assert_eq!((st.islands_on(1).count(), st.islands_on(2).count()), (7, 6));
        // Alone, a screen without a clock would be the only one there is.
        st.displays.remove(0);
        assert_eq!((st.hide_on(2), st.islands_on(2).count(), st.only()), (Hide::Never, 7, None));
    }
    #[test]
    fn calendar_visibility_and_intervals_are_independent() {
        let mut cfg = Config::default();
        cfg.feeds.calendars = vec!["https://example.org/a".into(), "https://example.org/b".into()];
        let mut st = State::new(cfg, os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let at = Instant::now();
        let day = st.today();
        for (i, c) in st.calendars.iter_mut().enumerate() {
            c.checked = Some(at);
            c.data.events.push(Event { title: format!("event {i}"), start: st.now, end: st.now + 600, ..Event::default() });
        }
        let key = st.calendars[0].key.clone();
        let pref = st.cfg.feeds.calendar_settings.entry(key.clone()).or_default();
        pref.visible = false;
        pref.minutes = 5;
        st.visible_events();
        assert_eq!(st.agenda(day).len(), 1);
        assert_eq!(st.next_event().unwrap().1, "event 1");
        let first = at + Duration::from_secs(300);
        let second = at + Duration::from_secs(1800);
        let (due, next) = st.due_calendars(at);
        assert!(due.is_empty());
        assert_eq!(next, Some(first));
        let (due, next) = st.due_calendars(first);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1.key(), key);
        assert_eq!(next, Some(second));
        assert!(st.due_calendars(first).0.is_empty());
        st.calendars[1].checked = None;
        let (due, next) = st.due_calendars(first);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1.key(), st.calendars[1].key);
        assert!(next.is_none());
        st.cfg.feeds.calendars.remove(1);
        st.update_calendars();
        assert!(st.next_event().is_none());
        st.cfg.feeds.calendar_settings.get_mut(&key).unwrap().visible = true;
        st.visible_events();
        assert_eq!(st.agenda(day)[0].event.title, "event 0");
        st.calendars[0].data.color = Some(0x33bbcc);
        st.visible_events();
        assert_eq!(st.agenda(day)[0].event.color, Some(0x33bbcc));
        st.calendars[0].data.events[0].color = Some(0x12ab56);
        st.visible_events();
        assert_eq!(st.agenda(day)[0].event.color, Some(0x12ab56));
        st.cfg.feeds.calendar_settings.get_mut(&key).unwrap().color = Some(0xff8844);
        st.visible_events();
        assert_eq!(st.agenda(day)[0].event.color, Some(0xff8844));
        st.cfg.feeds.calendar_settings.get_mut(&key).unwrap().color = None;
        st.visible_events();
        assert_eq!(st.agenda(day)[0].event.color, Some(0x12ab56));
    }

    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), start: d.at(0), end: d.add(2).at(0), all_day: true, ..Event::default() }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].event.start, v[0].event.end), (1, d.at(0), d.add(2).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    #[test]
    fn a_stopwatch_counts_up_and_never_ends() {
        let mut t = Timer::up(Duration::from_secs(75));
        assert_eq!((t.shown().0.as_str(), t.over()), ("1:15", false));
        t.paused = Some(Duration::from_secs(90));
        t.go_on();
        assert_eq!((t.shown().0.as_str(), t.paused), ("1:30", None));
        assert!(Timer { ends: Instant::now(), ..Timer::new(60, false) }.over());
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into(), None));
        st.events = vec![Event { title: "Call".into(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), color: Some(0x12ab56), ..Event::default() }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into(), Some(0x12ab56)));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
    }
}
