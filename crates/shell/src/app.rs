//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg, StatsAsk};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot};
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::ui::g;
use crate::update::Answer;
use crate::views::topic;
use crate::win::{self, Call, Ev};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::Color;
use smooth_core::config::{Agents, Config, DiskShows, Edge, Glass, Hide, Island, MotionSpeed, MotionStyle, Seat, Theme};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::lyrics::{self, Song};
use smooth_core::release::{News, Version};
use smooth_core::stash::StashKind;
use smooth_core::store::{self, KeptTimer};
use smooth_core::tray_menu::{self, Foreground, MenuFocus};
use smooth_core::usage::{self, Turn};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform as os;
use smooth_platform::{audio, keys, media, net, notify, power, taskbar, tray, util, wins};
use std::cell::LazyCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Milliseconds until the computer is measured again; `None` when nobody would see it. `looks`: how often it was since somebody could see it.
fn measure_every(on_bar: bool, opened: bool, game: bool, looks: u32) -> Option<u64> {
    match () {
        _ if !on_bar && !opened => None,
        // What is there may be old. The processor's load needs two looks.
        _ if looks == 0 => Some(0),
        _ if looks == 1 => Some(250),
        _ if opened => Some(1000),
        // A game needs the computer more than the bar does.
        _ if game => Some(5000),
        _ => Some(2000),
    }
}

fn heat_crossing(hot: &mut bool, t: f32, limit: f32) -> bool {
    let was = *hot;
    if t >= limit {
        *hot = true;
    } else if t <= limit - 5. {
        *hot = false;
    }
    !was && *hot
}
#[test]
fn heat_alert_rearms_only_after_cooling() {
    let mut hot = false;
    assert_eq!([90., 91., 89., 90., 85., 90.].map(|t| heat_crossing(&mut hot, t, 90.)), [true, false, false, false, false, true]);
}
/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    NotchOpen,
    NotchClose,
    NotchSong,
    CacheBar,
    StartTray,
    BombFx,
    Minute,
    Second,
    Stats,
    /// Something the pill shows has run out.
    Pill,
    Windows,
    /// Is anything covering a screen?
    Look,
    Cover,
    Tip,
    /// The pointer has rested on the music in the pill.
    Keys,
    /// The next line of the song.
    Line,
    /// Ask for the words of what has been playing for a moment.
    Lyrics,
    /// The pointer left a preview.
    Unhover,
    /// Nothing has come of what was started.
    Passing,
    Slider,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    Apps,
    Files,
    Towns,
    Rescan,
    Weather,
    Calendars,
    Github,
    Assistant,
    Printers,
    Downloads,
    Limits,
    Agents,
    /// Is there a new version?
    Update,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    WallBlur,
    DownloadFrame,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Give a tray app time to take focus or finish exiting.
    TrayMenu,
}

struct TrayMenu {
    window: isize,
    pid: u32,
    input: isize,
    focus: MenuFocus,
}

/// After this many failures the taskbar comes back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 6 * 60 * 60_000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. Windows lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    /// While something needs them.
    pub notes: Option<Sender<notify::Cmd>>,
    pub light: Sender<power::Cmd>,
    pub power: Sender<power::Pick>,
    pub stats: Sender<StatsAsk>,
    pub downloads: Option<Sender<jobs::LauncherTitles>>,
    cs2: Option<Sender<()>>,
    league: Option<Sender<()>>,
    pub clips: Sender<()>,
    pub loader: Loader,
    pub index: Option<os::files::Index>,
}
impl Services {
    fn start(link: Link, notes: bool) -> Self {
        Self {
            audio: audio::start(link.post(Msg::Sound), link.post(Msg::AppVolume)),
            media: media::start(link.post(Msg::Track), link.post(Msg::Players)),
            net: net::start(link.post(Msg::Net)),
            notes: notes.then(|| notify::start(link.post(Msg::Notes))),
            light: power::brightness(link.post(Msg::Screens)),
            power: power::schemes(link.post(Msg::Schemes)),
            stats: jobs::stats(&link),
            downloads: None,
            cs2: None,
            league: None,
            clips: jobs::clips(&link),
            loader: Loader::new(&link),
            index: None,
        }
    }
    pub fn notes(&self, c: notify::Cmd) {
        if let Some(to) = &self.notes {
            let _ = to.send(c);
        }
    }
}

/// How it was started.
#[derive(Clone, Copy, Default)]
pub struct Run {
    /// Beside the Windows taskbar: no keys taken, nothing hidden.
    pub trial: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    host: isize,
    pub to: LazyCell<Services, Box<dyn FnOnce() -> Services>>,
    startup: crate::startup::Timing,
    pub screens: Vec<Overlay>,
    pub shown: Shown,
    pub dirty: u32,
    /// How many times something of the network was switched on or off.
    pub switched: u32,
    timers: Vec<(Tick, Instant)>,
    pub unsaved: Unsaved,
    lister: wins::Lister,
    walls: HashMap<isize, Rc<Bitmap>>,
    /// How full each limit was at the last look: account, limit, length.
    used_up: HashMap<(String, String, i64), f32>,
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// Another program's file or text hangs on it, over our windows.
    pub dropping: bool,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub last: (i32, i32),
    /// Cursor position when the switcher opened; hover selection waits until it moves.
    pub switch_cursor: Option<(i32, i32)>,
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// What the place with the focus is called.
    pub focus_name: String,
    /// The last key pressed what has the focus, so the letter it makes is not for the field.
    pub key_used: bool,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// Whose keyboard it was before a panel took it.
    pub before: isize,
    active: bool,
    tray_menu: Option<TrayMenu>,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    task_view: Option<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    pub game: bool,
    saving: bool,
    hot: [bool; 2],
    last_spike: Option<Instant>,
    visible: bool,
    /// How often the computer was measured since the numbers came into view.
    looks: u32,
    /// The player whose sound moves the bars.
    listening: Option<String>,
    /// Songs whose words were asked for, `None` until there is an answer.
    songs: HashMap<String, Option<Vec<Song>>>,
    /// The song to ask for next.
    wish: String,
    /// Whether somebody can see the words.
    sings: bool,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    /// How many times in a row the screens could not be set up.
    failed: u32,
    pub tray_click: Option<(usize, Instant)>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    pub switch_all: Vec<isize>,
    // What was copied; see `clips`.
    pub clip_sequence: u32,
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    pub shots: smooth_core::stash::ShotOffers,
    /// What Windows shows the volume in, and whether the pill does it instead.
    bubble: (isize, smooth_core::bubble::Bubble),
    /// Where the sound went when it was last heard of.
    output: String,
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    apps_at: Option<Instant>,
    /// How long to wait before each further look at them, the next one last.
    apps_again: Vec<u64>,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    quit: bool,
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

fn power_source_changed(before: Option<power::Battery>, after: Option<power::Battery>) -> bool {
    before.map(|b| (b.plugged, b.saver)) != after.map(|b| (b.plugged, b.saver))
}
/// What a song is remembered by.
fn song_key(t: &media::Track) -> String {
    format!("{}\n{}", t.title, t.artist)
}

impl App {
    pub fn new(run: Run, since: Instant) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let cfg = Config::load(&file("config.toml"));
        let look = util::system_look();
        win::register()?;
        let host = win::host()?;
        let (link, rx) = Link::new(host);
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        let mut st = State::new(cfg, look);
        st.user = util::user_name();
        let to: LazyCell<Services, Box<dyn FnOnce() -> Services>> = {
            let link = link.clone();
            let notes = st.cfg.reads_notifications();
            LazyCell::new(Box::new(move || Services::start(link, notes)))
        };
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run,
            link,
            rx,
            host,
            to,
            startup: crate::startup::Timing::new(since),
            screens: vec![],
            shown: Shown::default(),
            dirty: topic::ALL,
            switched: 0,
            timers: vec![],
            unsaved: Unsaved::default(),
            lister: wins::Lister::default(),
            walls: HashMap::new(),
            used_up: HashMap::new(),
            agents_at: None,
            hover: None,
            pointer: None,
            last: (0, 0),
            switch_cursor: None,
            key_used: false,
            dropping: false,
            turned: 0,
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            focus_name: String::new(),
            soft: false,
            before: 0,
            passing: None,
            active: false,
            tray_menu: None,
            covered: vec![],
            reached: vec![],
            task_view: None,
            revealed: None,
            game: false,
            saving: false,
            hot: [false; 2],
            last_spike: None,
            visible: true,
            looks: 0,
            listening: None,
            songs: HashMap::new(),
            wish: String::new(),
            sings: false,
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            failed: 0,
            tray_click: None,
            starting: vec![],
            switch_all: vec![],
            clip_sequence: os::clipboard::sequence(),
            pasting: None,
            flight: None,
            shots: Default::default(),
            bubble: Default::default(),
            output: String::new(),
            sketch: None,
            taking: None,
            reveal: false,
            apps_at: None,
            apps_again: vec![],
            pins_were: vec![],
            quit: false,
        };
        a.look();
        a.build()?;
        a.startup.cached_icons = crate::startup::restore(&mut a.st);
        a.pins_were.clone_from(&a.st.taskbar_pins);
        a.covered.extend(wins::fullscreen(wins::foreground()));
        a.aside();
        // Start in place. Subsequent reveals keep the normal slide and fade.
        a.paint(topic::ALL, Motion { reduced: true, ..a.motion });
        Ok(a)
    }

    fn start_services(&mut self) {
        let run = self.run;
        let early = self.st.cfg.general.strict_taskbar && !run.trial;
        if early {
            self.take_over();
        }
        LazyCell::force(&self.to);
        self.refresh_power();
        self.refresh_apps();
        self.st.wanted.borrow_mut().clear();
        self.st.update.memory = store::load(&crate::update::memory_file());
        self.st.todos = store::load(&file("todos.json"));
        self.st.own = store::load(&file("events.json"));
        self.st.stash = store::load_with(&file("stash.json"), os::vault::unseal);
        self.st.screen = store::load(&file("screen.json"));
        self.tidy();
        if self.st.stash.forget_codes() {
            self.unsaved.stash = true;
            self.after(Tick::Save, 1000);
        }
        self.windows();
        crate::startup::reload_icons(&self.st, &self.to.loader);
        // take_over reserves space after asking Explorer to hide its bar. Reserving it
        // in build would queue a strip helper per screen ahead of that request.
        if !early {
            self.take_over();
        }
        // Everything else arrives while the bar is already there.
        wins::watch(self.link.post(Msg::Windows));
        os::privacy::watch(self.link.post(Msg::InUse));
        os::apps::watch(self.link.post(|()| Msg::AppsChanged));
        self.rebuild_index(false);
        self.wallpaper();
        self.power();
        let now = Instant::now();
        for t in [Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Assistant, Tick::Limits, Tick::Agents, Tick::Downloads, Tick::Look] {
            self.at(t, now);
        }
        self.arrived();
        if self.st.cfg.bar.pawnio && !run.trial && !run.hands_off {
            self.set_pawnio(true, false);
        }
        if !self.st.cfg.general.welcomed && !run.hands_off {
            self.open(What::Welcome(0), None, None);
        }
    }

    /// Only aggregate sizes leave the process. Report CPU-side buffers separately from Windows process counters.
    fn memory_report(&mut self, index: serde_json::Value) {
        use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
        let st = &self.st;
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        if let Err(e) = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) } {
            self.say(tr("That did not work"), &e.to_string());
            return;
        }
        let pixels = |b: &Rc<Bitmap>| b.bgra.capacity();
        let icons = st.icons.borrow().values().flatten().map(pixels).sum::<usize>();
        let wallpaper = self.walls.values().map(pixels).sum::<usize>() + st.wallpaper.as_ref().map_or(0, pixels);
        let cover = st.cover.as_ref().map_or(0, |(source, bitmap, _)| source.bgra.capacity() + pixels(bitmap));
        let apps = st.apps.capacity() * size_of::<os::apps::App>() + st.apps.iter().map(|a| a.id.capacity() + a.name.capacity() + a.target.capacity() + a.place.capacity()).sum::<usize>();
        let windows = st.wins.capacity() * size_of::<os::wins::Win>() + st.wins.iter().map(|w| w.title.capacity() + w.exe.capacity() + w.aumid.capacity()).sum::<usize>();
        let events = std::iter::once(&st.events)
            .chain(st.calendars.iter().map(|c| &c.data.events))
            .map(|events| events.capacity() * size_of::<smooth_core::ics::Event>() + events.iter().map(|e| e.title.capacity() + e.place.capacity()).sum::<usize>())
            .sum::<usize>();
        let notes = st.notes.capacity() * size_of::<os::notify::Note>() + st.notes.iter().map(|n| n.title.capacity() + n.body.capacity() + n.app.capacity() + n.aumid.capacity()).sum::<usize>();
        let history = st.history.capacity() * size_of::<os::stats::Stats>() + st.history.iter().map(|h| h.disks.capacity() * size_of::<os::stats::Disk>()).sum::<usize>();
        let report = serde_json::json!({
            "pid": std::process::id(), "time_unix": util::now(),
            "process_bytes":{"working_set":m.WorkingSetSize,"private":m.PrivateUsage,"peak_working_set":m.PeakWorkingSetSize},
            "index_scanning":st.index.scanning, "index":index,
            "startup":self.startup.report(),
            "live_thread_cpu_ms":os::stats::worker_ms(),
            "strict_taskbar": !self.run.trial && st.cfg.general.strict_taskbar,
            "glass_hdr": self.screens.iter().map(|s|s.hdr).collect::<Vec<_>>(),
            "glass_frames": self.screens.iter().map(|s|s.glass_frames()).collect::<Vec<_>>(),
            "glass_islands": self.screens.iter().map(|s|s.glass_islands()).collect::<Vec<_>>(),
            "glass_module_windows": self.screens.iter().map(|s|s.glass_module_count()).collect::<Vec<_>>(),
            "glass_recording": self.st.cfg.look.recording_glass,
            "glass_border_required": self.screens.iter().map(|s|s.glass_border_required()).collect::<Vec<_>>(),
            "cs2":st.cs2.map(|_|match st.cs2_status{
                os::web::cs2::Status::Connecting=>"connecting",os::web::cs2::Status::Disconnected=>"disconnected",
                os::web::cs2::Status::Menu=>"menu",os::web::cs2::Status::Match(_)=>"match",
            }),
            "buffer_bytes":{"icons":icons,
                "task_badges":st.badges.values().map(pixels).sum::<usize>(),
                "printer_thumbnails":st.printers.models.values().map(pixels).sum::<usize>(),
                "printer_history":st.printers.temperatures.values().map(|q|q.capacity()*size_of::<[Option<f64>;2]>()).sum::<usize>(),
                "downloads":st.downloads.capacity()*size_of::<os::downloads::Download>()+st.downloads.iter().map(|d|d.name.capacity()).sum::<usize>(),
                "process_list":st.top.capacity()*size_of::<os::stats::Process>()+st.top.iter().map(|p|p.exe.capacity()).sum::<usize>(),
                "home_assistant":st.assistant.iter().flatten().map(|e|e.name.capacity()+e.id.capacity()+e.value.capacity()).sum::<usize>(),"wallpaper":wallpaper,"album_cover":cover,
                "camera":st.printers.image.as_ref().map_or(0,pixels),"release_image":st.preview.as_ref().map_or(0,pixels),
                "apps":apps,"windows":windows,"calendar_events":events,"notifications":notes,"stats_history":history}
        });
        if let Err(e) = store::save(&file("memory.json"), &report) {
            self.say(tr("That did not work"), &e.to_string());
        }
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }

    pub fn main_loop(&mut self) {
        // Keep pumping composition messages. A hidden bar or lost device must
        // never leave the rest of the shell waiting for a frame.
        let deadline = Instant::now() + Duration::from_millis(100);
        let mut starting = true;
        while !self.quit {
            if starting && (!self.startup.pending() || Instant::now() >= deadline) {
                self.start_services();
                starting = false;
            }
            let next = if starting { Some(deadline) } else { self.settle() };
            // The compositor sends what was changed from inside `GetMessageW`. Waiting in any
            // other way, however similar, leaves its changes lying around until something else happens.
            unsafe {
                let mut m = MSG::default();
                let due = next.is_some_and(|t| t <= Instant::now());
                if !due {
                    let ms = next.map_or(60_000, |t| t.saturating_duration_since(Instant::now()).as_millis().min(60_000) as u32 + 1);
                    SetTimer(Some(util::hwnd(self.host)), 1, ms, None);
                    if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                        self.quit = true;
                    }
                    // Without this the key that wakes us up types nothing.
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        self.quit = true;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            if starting {
                if self.quit {
                    return;
                }
                continue;
            }
            while let Some(e) = win::next() {
                self.event(e);
            }
            self.link.awake();
            while let Ok(m) = self.rx.try_recv() {
                self.message(m);
            }
            let now = Instant::now();
            let due: Vec<Tick> = self.timers.iter().filter(|t| t.1 <= now).map(|t| t.0).collect();
            for t in due {
                self.cancel(t);
                self.tick(t);
            }
        }
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    fn settle(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.dirty != 0 || self.screens.iter().any(|s| s.capture_deadline().is_some_and(|at| at <= now)) {
            self.aside();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.timers.iter().map(|t| t.1).chain(next).min()
    }

    fn paint(&mut self, dirty: u32, motion: Motion) {
        let mut failed = false;
        for s in &mut self.screens {
            let settings = self.shown.settings.as_ref().is_some_and(|p| p.monitor == s.m.id);
            failed |= s.sync_capture(&self.st, motion, self.visible, settings).is_err();
            failed |= s.refresh(&self.st, motion, &self.shown, dirty).is_err();
        }
        win::glass_mode(self.host, self.screens.iter().find_map(|s| s.glass_mode()).unwrap_or(0));
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if failed && self.gfx.recover() {
            for s in &mut self.screens {
                s.recover_thumbs();
            }
            self.restyle();
            for s in &mut self.screens {
                let _ = s.refresh(&self.st, self.motion, &self.shown, topic::ALL);
            }
        }
        if !failed && self.screens.iter().any(|s| s.side == Side::Here && !s.bar.is_empty()) {
            self.startup.observe(&self.gfx, self.host);
        }
    }

    fn refresh(&mut self, dirty: u32) {
        self.paint(dirty, self.motion);
        if self.st.take_notice() {
            if self.st.game_monitor.is_none() && !self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Timer(_))) {
                audio::chime();
            }
            for screen in self.screens.iter().filter(|s| s.side.shows(Island::Pill)) {
                if let Some(pill) = screen.surface(Slot::Bar(Island::Pill)).filter(|s| s.what == What::Island(Island::Pill)) {
                    if !self.st.notch_on(screen.m.id) || self.st.cfg.bar.notch_motion {
                        let _ = pill.glass.pulse(self.motion.hop());
                    }
                }
            }
        }
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                let window = self.st.tasks.iter().find(|t| t.id == k).and_then(|t| t.windows.first().copied());
                self.to.loader.load(k, window);
            }
        }
        self.check_focus();
        if self.st.pill_choice.is_some() && self.st.active_pill() != self.st.pill_choice {
            self.st.pill_choice = None;
        }
        self.demand();
        crate::uia::publish(self);
    }

    /// Can the whole bar be seen on some screen? Next to a game it can, on another one.
    fn on_show(&self) -> bool {
        self.visible && self.screens.iter().any(|s| s.side == Side::Here)
    }
    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        self.printer_demand(self.on_show());
        self.notch_pointer();
        self.media_keys();
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Disk | Island::Network);
        let on_bar = self.on_show() && self.st.cfg.bar.order.iter().any(measured);
        let opened = widget.is_some_and(|i| measured(&i));
        if let Some(mut ms) = measure_every(on_bar, opened, self.saving, self.looks) {
            if ms == 2000 {
                let s = &self.st.stats;
                if s.cpu > 0.8 || s.gpu.unwrap_or_default() > 0.8 || self.hot.contains(&true) {
                    ms = 1000;
                } else if self.st.history.len() >= 4 && self.st.history.iter().rev().take(4).all(|s| s.cpu < 0.12 && s.gpu.unwrap_or_default() < 0.15 && s.down + s.up < 65536.) {
                    ms = 5000;
                }
            }
            if opened || !self.waiting(Tick::Stats) {
                self.after(Tick::Stats, ms);
            }
        } else {
            self.cancel(Tick::Stats);
            self.looks = 0;
        }
        let sings = self.sings();
        if sings && !self.sings {
            self.later(Tick::Line, 0);
        } else if let Some(ms) = self.next_line().filter(|_| sings) {
            self.later(Tick::Line, ms);
        } else {
            self.cancel(Tick::Line);
        }
        self.sings = sings;
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64;
            let up = self.st.timer.as_ref().is_some_and(|t| t.counts_up());
            self.after(
                Tick::Second,
                if up {
                    1002 - ms
                } else if ms > 988 || left.is_zero() {
                    1
                } else {
                    ms + 2
                },
            );
        } else if (home || self.progress()) && playing {
            self.after(Tick::Second, 1000);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let game_code = self.st.game_monitor.and(self.st.code.as_ref()).map(|c| c.until - CODE + Duration::from_secs(self.st.cfg.alerts.seconds as u64));
        let ends =
            [game_code, self.st.volume_until, self.st.hint.as_ref().map(|h| h.until), self.st.toast.as_ref().map(|t| t.until), self.st.code.as_ref().map(|c| c.until), self.st.shot.map(|s| s.until)];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        let player = self.st.track.as_ref().filter(|_| dance).map(|t| t.app.clone());
        if player != self.listening {
            self.listening = player.clone();
            if let Some(app) = player {
                audio::listen(app, self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                self.st.levels = [0.0; os::audio::BANDS];
                let time = if self.motion.reduced { Duration::from_millis(1) } else { Duration::from_millis(250) };
                for s in &self.screens {
                    s.levels(&[0.0; 5], time);
                }
            }
        }
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::BombFx => {
                self.dirty |= topic::APPS;
                if self.st.cs2_fx.is_some_and(|t| t.elapsed() < Duration::from_millis(850)) {
                    self.after(Tick::BombFx, 16);
                } else {
                    self.st.cs2_fx = None;
                }
            }
            Tick::Minute => {
                if keys::TASK_MANAGER.load(Relaxed) != (!self.run.trial && os::shell_modules::argus_shortcut())
                    || keys::TASK_VIEW.load(Relaxed) != (!self.run.trial && os::shell_modules::task_view_shortcut())
                {
                    self.take_keys();
                }
                let was = std::mem::replace(&mut self.st.now, util::local_now());
                self.remind(was);
                // Also runs at startup and after wake. Never request elevation here.
                if self.st.cfg.bar.network_reader && self.st.rates.is_some() {
                    self.network_reader(true, false);
                }
                self.dirty |= topic::CLOCK | topic::AGENDA;
                self.power();
                self.screen_time();
                if (self.st.cfg.bar.low_battery || self.st.cfg.bar.order.contains(&Island::Batteries)) && self.panel() != Some(&What::Widget(Island::Batteries)) {
                    let _ = self.to.net.send(net::Cmd::Batteries);
                }
                self.expire_clips();
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::Second => {
                if self.st.timer.as_ref().is_some_and(|t| t.over()) {
                    self.timer_done();
                }
                let song = self.progress() || self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
                self.dirty |= topic::TIMER | if song { topic::MEDIA } else { 0 };
            }
            Tick::Stats => {
                self.looks = self.looks.saturating_add(1);
                let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Widget(i)) => Some(*i),
                    _ => None,
                };
                let bar = self.on_show();
                let disk_bar = bar && self.st.cfg.bar.order.contains(&Island::Disk);
                let cpu = widget == Some(Island::Cpu) || bar && self.st.cfg.bar.order.contains(&Island::Cpu);
                win::SAMPLE_CPU.set(cpu && win::SENSOR.get() != 0);
                let ask = StatsAsk {
                    spikes: !self.saving
                        && self.st.cfg.alerts.spikes
                        && self.st.cfg.alerts.in_pill
                        && !self.quiet()
                        && (cpu || widget == Some(Island::Memory) || bar && self.st.cfg.bar.order.contains(&Island::Memory)),
                    network: widget == Some(Island::Network) && !self.st.rate_mode,
                    rates: win::SAMPLE_NETWORK.take(),
                    cpu,
                    gpu: cpu && self.st.cfg.bar.gpu,
                    disks: widget == Some(Island::Disk) || disk_bar,
                    disk_activity: widget == Some(Island::Disk) || disk_bar && self.st.cfg.bar.disk == DiskShows::Activity,
                    top: match widget {
                        Some(Island::Memory) => Some(true),
                        Some(Island::Cpu) => Some(false),
                        _ => None,
                    },
                };
                let _ = self.to.stats.send(ask);
            }
            Tick::NotchOpen => {
                if let Some(id) = self.over_notch() {
                    self.st.notch_open = Some(id);
                    self.dirty |= topic::PILL;
                }
            }
            Tick::NotchClose => {
                if self.over_notch().is_none() {
                    self.st.notch_open = None;
                    self.dirty |= topic::PILL;
                }
            }
            Tick::NotchSong => {
                self.st.notch_song = false;
                self.dirty |= topic::PILL;
            }
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                self.next_notice();
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => self.land(),
            Tick::Level => self.level(),
            Tick::Windows => {
                self.windows();
                self.look_around();
            }
            Tick::Slider => self.slide_frame(),
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Look => {
                self.look_around();
                self.after(Tick::Look, 2000);
            }
            Tick::StartTray => tray::start(self.link.post(Msg::Tray)),
            Tick::Cover => taskbar::cover_again(),
            Tick::Tip => self.show_tip(),
            Tick::Line => self.dirty |= topic::MEDIA,
            Tick::Lyrics => self.ask_lyrics(),
            // Nothing may change between press and release.
            Tick::Keys if !matches!(self.grab, crate::input::Grab::None) => self.after(Tick::Keys, 140),
            Tick::Keys => {
                if let Some((monitor, width)) = self.over_music() {
                    self.st.keys = Some(Keys { monitor, width, hold: false });
                    self.dirty |= topic::PILL;
                }
            }
            Tick::Unhover => {
                if self.soft {
                    self.close(false);
                }
            }
            Tick::Reveal => {
                if let Some(s) = self.screens.iter().find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.at_edge(s)) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::Apps => {
                self.apps_at = None;
                self.refresh_apps();
                if let Some(ms) = self.apps_again.pop() {
                    self.after(Tick::Apps, ms);
                }
            }
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q, self.to.index.as_ref());
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                let cmd = match self.panel() {
                    Some(What::Quick(Quick::Wifi)) => net::Cmd::Scan,
                    Some(What::Quick(Quick::Bluetooth)) => net::Cmd::Devices,
                    Some(What::Widget(Island::Batteries)) => net::Cmd::Batteries,
                    _ => return,
                };
                let _ = self.to.net.send(cmd);
                self.after(Tick::Rescan, 10_000);
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t, self.st.cfg.weather.air);
                    self.after(Tick::Weather, 30 * 60_000);
                }
            }
            Tick::Calendars => {
                let (due, next) = self.st.due_calendars(Instant::now());
                if let Some(at) = next {
                    self.at(Tick::Calendars, at);
                }
                if !due.is_empty() {
                    jobs::calendars(&self.link, due);
                    self.dirty |= topic::VIEW;
                }
            }
            Tick::Printers => self.poll_printers(),
            Tick::Downloads => {
                if self.st.cfg.alerts.downloads {
                    let titles = self
                        .st
                        .wins
                        .iter()
                        .filter_map(|w| {
                            if !w.title.contains('%') {
                                return None;
                            }
                            Some((os::downloads::launcher(&w.exe)?, w.title.clone()))
                        })
                        .collect();
                    let alerts = &self.st.cfg.alerts;
                    let browsers = os::downloads::Browsers { extension: alerts.browser_downloads, firefox: alerts.firefox_downloads, chromium: alerts.chromium_downloads };
                    let _ = self.to.downloads.get_or_insert_with(|| jobs::downloads(&self.link)).send((titles, alerts.torrent_port, browsers));
                }
            }
            Tick::Assistant => {
                if let Some(cfg) = self.st.cfg.feeds.assistant.clone() {
                    let open = self.panel() == Some(&What::Widget(Island::Assistant));
                    if self.st.ha_query.is_none()
                        && !self.st.ha_session.as_ref().is_some_and(|s| s.denied())
                        && (open || self.st.cfg.bar.order.contains(&Island::Assistant) || self.shown.settings.is_some())
                    {
                        let token = Instant::now();
                        self.st.ha_query = Some(token);
                        self.dirty |= topic::VIEW | topic::GITHUB;
                        let link = self.link.clone();
                        let mut session = self.st.ha_session.take().unwrap_or_else(|| os::web::assistant::Session::new(cfg));
                        let command = self.st.lights.next_command();
                        util::thread("home-assistant", move || {
                            if let Some((id, target)) = command {
                                let result = session.set_light(&id, target);
                                link.send(Msg::Light(token, session, result));
                            } else {
                                let data = session.states().ok();
                                link.send(Msg::Assistant(token, session, data));
                            }
                        });
                    }
                    self.after(Tick::Assistant, if open { 1_000 } else { 10_000 });
                }
            }
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Limits => {
                jobs::limits(&self.link, &self.st.cfg.ai);
                self.after(Tick::Limits, if self.st.cfg.bar.order.contains(&Island::Ai) { 60_000 } else { 600_000 });
            }
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                let now = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, if self.saving { 8000 } else { 2000 });
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates && !self.st.update.busy() {
                    crate::update::look(&self.link);
                }
                self.after(Tick::Update, LOOK);
            }
            Tick::Clean if self.st.update.busy() => {}
            Tick::Clean => crate::update::clean(),
            Tick::CacheBar => crate::startup::save(&self.st, false),
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::WallBlur => self.wallpaper(),
            Tick::DownloadFrame => {
                self.dirty |= topic::PILL;
                if self.st.pill_transition.is_some_and(|(start, ..)| start.elapsed().as_millis() < 420) && self.on_show() && (self.st.pill() == Pill::Download || self.panel() == Some(&What::Home)) {
                    self.after(Tick::DownloadFrame, 25);
                } else {
                    self.st.pill_transition = None;
                }
            }
            Tick::Display => self.rebuild(),
            Tick::Trim => {
                if self.shown.panel.is_none() {
                    self.thin_out();
                    self.st.trim_previews();
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::TrayClick => {
                self.tray_click = None;
                let ours = self.screens.iter().any(|s| s.input == wins::foreground());
                if !ours && !self.soft && self.tray_menu.is_none() && self.panel().is_some_and(|p| matches!(p, What::Quick(_))) {
                    self.close(false);
                }
            }
            Tick::TrayMenu => self.tray_foreground(true),
        }
    }

    // What the system says.

    fn event(&mut self, e: Ev) {
        match e {
            Ev::ShellShortcuts => self.take_keys(),
            Ev::DesktopClick => {
                // Smooth Desktop deliberately never takes foreground focus.
                os::shell_modules::dismiss_task_view();
                if self.panel().is_some_and(in_the_middle) {
                    self.close_menu();
                } else {
                    self.close(false);
                }
            }
            Ev::ModuleGlass(h) => {
                for screen in &self.screens {
                    screen.module_glass(h);
                }
            }
            Ev::SettingsMoved(h, x, y) => {
                if let Some(s) = self.screens.iter_mut().find(|s| s.settings_hwnd() == Some(h)) {
                    s.settings_moved(x, y);
                    self.dirty |= topic::VIEW;
                }
            }
            Ev::CloseSettings(h) => {
                if self.screens.iter().any(|s| s.settings_hwnd() == Some(h)) {
                    self.close_settings();
                }
            }
            Ev::Active(h, on) if self.screens.iter().any(|s| s.settings_hwnd() == Some(h)) => {
                if !on && self.shown.panel.is_none() {
                    self.set_field(None);
                    self.show_focus(None);
                    self.close_menu();
                }
            }
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                if self.tray_menu.is_some() {
                    self.tray_foreground(false);
                    return;
                }
                // The first click on an icon may bring its program forward; the second one still needs the icon.
                if !on && self.tray_click.is_some() {
                    return;
                }
                // Clicking anywhere else closes what is open. If it is on another screen, the keyboard has only gone there.
                let here = |p: &Option<Panel>| p.as_ref().is_some_and(|p| self.screen(p.monitor).is_none_or(|s| s.input == h));
                // What is in the middle of the screen is a window of its own, and stays next to the others.
                if !on && !self.soft && here(&self.shown.panel) && !self.panel().is_some_and(in_the_middle) {
                    self.close(false);
                } else if !on {
                    if here(&self.shown.menu) {
                        self.close_menu();
                    }
                    if matches!(self.panel(), Some(What::Welcome(_))) {
                        // What is typed now goes elsewhere.
                        self.set_field(None);
                    }
                }
            }
            Ev::Shell(code, h) => self.shell(code, h),
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard {
                    self.clip_sequence = os::clipboard::sequence();
                    let _ = self.to.clips.send(());
                }
            }
            Ev::Settings(what) => {
                // SPI_SETDESKWALLPAPER
                if what == 0x14 {
                    self.wallpaper();
                }
                let look = util::system_look();
                if look != self.st.look {
                    self.st.look = look;
                    self.look();
                    self.restyle();
                    self.wallpaper();
                }
                self.after(Tick::Display, 400);
            }
            Ev::SensorFailed => {
                self.say("PawnIO", tr("That did not work"));
                self.dirty |= topic::VIEW;
            }
            Ev::Display => self.after(Tick::Display, 400),
            Ev::Resumed => {
                for screen in &mut self.screens {
                    screen.reset_capture();
                }
                self.dirty |= topic::CLOCK;
                self.st.printers.mode = Default::default();
                self.after(Tick::Display, 800);
                self.after(Tick::Minute, 0);
                for calendar in &mut self.st.calendars {
                    calendar.checked = None;
                }
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
                self.power();
                self.refresh_power();
            }
            Ev::Visible(on) => {
                self.screen_time();
                self.visible = on;
                self.dirty |= topic::CLOCK;
            }
            Ev::Power => {
                if self.power() {
                    self.refresh_power();
                }
            }
            Ev::Explorer => {
                // A new taskbar knows nothing about the old one, nor about our strips.
                if !self.run.trial {
                    taskbar::cover_again();
                }
                for s in &mut self.screens {
                    s.forget_strip();
                }
                self.reserve();
                self.after(Tick::Cover, 1500);
            }
            Ev::Strip => {
                for s in &mut self.screens {
                    s.check_strip(&self.st);
                }
            }
            Ev::Ending => {
                self.screen_time();
                self.save();
            }
            Ev::Call(Call::Quit, _) => self.quit(),
            Ev::Call(Call::Diagnostics, _) => match &self.to.index {
                Some(index) => index.memory(self.link.post(Msg::IndexMemory)),
                None => self.memory_report(serde_json::Value::Null),
            },
            Ev::Call(Call::Show, _) => self.open(What::Settings(Page::General), None, None),
            Ev::Call(c, target) => {
                if !self.quiet() && self.st.cfg.alerts.in_pill {
                    let client = if matches!(c, Call::CodexDone | Call::CodexApproval) { "Codex CLI" } else { "Claude Code" };
                    let msg = match c {
                        Call::ClaudeIdle => tr("Waiting for your answer"),
                        Call::CodexDone | Call::ClaudeDone => tr("Finished"),
                        _ => tr("Waiting for your permission"),
                    };
                    if self.st.local_notices.len() < 16 {
                        self.st.local_notices.push_back((client.into(), msg.into(), To::Window(target, wins::pid(util::hwnd(target)))));
                        self.next_notice();
                    }
                }
            }
            Ev::Drop(h, load, at, files, text) => self.dropped(h, load, at, files, text),
            Ev::Drag(h, load, at) => self.dragged(h, load, at),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            e => self.input(e),
        }
    }

    fn shell(&mut self, code: u32, h: isize) {
        const ACTIVATED: [u32; 2] = [4, 0x8004];
        const FLASH: u32 = 0x8006;
        if code == FLASH && self.pass_to(h) {
            return;
        }
        if code == FLASH {
            if self.st.owner.get(&h).and_then(|id| crate::chat::client(id)).is_some() {
                self.to.notes(notify::Cmd::Changed);
            }
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        if ACTIVATED.contains(&code) {
            self.activated();
            for s in &self.screens {
                // A tray app's own popup must be free to appear over Quick settings.
                if !self.tray_menu.as_ref().is_some_and(|menu| menu.input == s.input) {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, 40);
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| s.page.poke(cx, id, p));
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Another window came to the front.
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            return;
        }
        if self.st.active != h {
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            if let Some(w) = self.st.wins.iter().find(|w| w.hwnd == h) {
                self.st.chat_badges.opened(&w.exe);
            }
            if let Some(id) = self.st.owner.get(&h) {
                self.st.chat_badges.opened(id);
            }
            self.dirty |= topic::APPS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Key(k) => self.key(k),
            Msg::TaskViewShown(h) => {
                if wins::foreground() == h {
                    self.task_view = Some(h);
                    self.aside();
                }
            }
            Msg::TaskViewUnavailable => self.say(tr("Task view"), tr("That did not work")),
            Msg::Players(players) => {
                st.players = players;
                self.dirty |= topic::PLAYERS;
            }
            Msg::Track(mut t) => {
                if let Some(track) = t.as_mut().filter(|t| t.title.is_empty()) {
                    track.title = st.player_name(&track.app);
                }
                let new = t.as_ref().and_then(|t| t.cover.clone());
                match new {
                    Some(p) => {
                        if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                            let tint = smooth_core::color::accent(&p.rgba());
                            st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                        }
                    }
                    None => st.cover = None,
                }
                let announce = st.cfg.bar.notch
                    && t.as_ref().is_some_and(|next| {
                        next.playing
                            && st.track.as_ref().is_none_or(|old| (old.title.as_str(), old.artist.as_str(), old.app.as_str()) != (next.title.as_str(), next.artist.as_str(), next.app.as_str()))
                    });
                st.track = t;
                if announce {
                    st.notch_song = true;
                    self.later(Tick::NotchSong, 3000);
                }
                self.lyrics();
                self.dirty |= topic::MEDIA;
            }
            Msg::Songs(key, found) => {
                if found.is_some() {
                    self.songs.insert(key, found);
                } else {
                    self.songs.remove(&key);
                    if self.st.music().is_some_and(|t| song_key(t) == key) {
                        // Not at once, or a server in trouble would hear from us all the time.
                        self.wish = key;
                        self.later(Tick::Lyrics, 60_000);
                    }
                }
                self.lyrics();
            }
            Msg::Levels(v) => {
                let playing = st.track.as_ref().is_some_and(|t| t.playing);
                let Some(v) = active_levels(self.listening.is_some(), playing, v) else { return };
                st.levels = v;
                let flat = v == [0.0; os::audio::BANDS];
                for s in self.screens.iter().filter(|s| flat || s.has_wave()) {
                    s.levels(&v, Duration::from_millis(60));
                }
            }
            Msg::AppVolume(result) => {
                // Repeated steps must keep the original footprint, even if a toast expires.
                if st.app_volume.is_none() || st.pill() != Pill::Volume {
                    st.app_volume_widths.clear();
                    for screen in self.screens.iter().filter(|s| s.island(Island::Apps).is_some()) {
                        if let Some(pill) = screen.surface(Slot::Bar(Island::Pill)).filter(|s| s.what == What::Island(Island::Pill)) {
                            st.app_volume_widths.insert(screen.m.id, pill.rect.w);
                        }
                    }
                }
                self.volume_shown();
                self.st.app_volume = Some(result);
            }
            Msg::Sound(s) => {
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    let turned = st.sound.device == s.device && (st.sound.volume, st.sound.muted) != (s.volume, s.muted);
                    st.sound = s;
                    self.dirty |= topic::SOUND;
                    // The first news only says how things are.
                    let there = std::mem::replace(&mut self.output, self.st.sound.device.clone());
                    if let Some(d) = self.st.sound.devices.iter().find(|d| !there.is_empty() && d.id != there && d.id == self.st.sound.device) {
                        let (glyph, name) = (if d.headphones { g::HEADPHONES } else { g::SPEAKER }, d.name.clone());
                        self.hint(glyph, &name, "");
                    }
                    if turned && self.bubble.1.volume(Instant::now()) {
                        self.instead_of_bubble();
                    }
                }
            }
            Msg::Net(mut n) => {
                if n.switched != self.switched {
                    n.keep_switches(&st.net);
                }
                if st.net != n {
                    let low = if st.cfg.bar.low_battery && st.cfg.bar.order.contains(&Island::Batteries) && st.cfg.alerts.in_pill && st.toast.is_none() {
                        n.batteries
                            .iter()
                            .filter(|b| b.low() && !st.net.batteries.iter().any(|old| old.name == b.name && old.low()))
                            .map(|b| format!("{} · {}", b.name, crate::views::bar::device_level(b)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    } else {
                        String::new()
                    };
                    st.net = n;
                    self.dirty |= topic::NET;
                    if !low.is_empty() && !self.quiet() {
                        self.say(tr("Low battery"), &low);
                    }
                }
            }
            Msg::Screens(v) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_), ..)) {
                    st.screens = v;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Schemes((mode, plans, ok)) => {
                if (st.mode, &st.plans) != (mode, &plans) {
                    (st.mode, st.plans) = (mode, plans);
                    self.dirty |= topic::POWER;
                }
                if !ok {
                    self.say(tr("Power"), tr("That did not work"));
                }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::Unheard(id) => self.show(&id),
            Msg::TrayReady => {
                if self.waiting(Tick::StartTray) {
                    self.cancel(Tick::StartTray);
                    self.tick(Tick::StartTray);
                }
            }
            Msg::Tray(e) => self.tray(e),
            Msg::Windows(wins::Change::List) => self.after(Tick::Windows, 40),
            Msg::Windows(wins::Change::Hidden(h)) => {
                if self.st.wins.iter().any(|w| w.hwnd == h) {
                    self.after(Tick::Windows, 40);
                }
            }
            Msg::Windows(wins::Change::Foreground(h)) => {
                self.tray_foreground(false);
                self.task_view_changed(h);
                if self.game || smooth_platform::shell_modules::session() {
                    self.after(Tick::Windows, 40);
                }
            }
            Msg::Windows(wins::Change::Moved) => self.after(Tick::Look, 60),
            Msg::Windows(wins::Change::Bubble(h)) => {
                self.bubble.0 = h;
                if self.bubble.1.window(Instant::now()) {
                    self.instead_of_bubble();
                }
            }
            Msg::Windows(wins::Change::Taskbar) => {
                if !self.run.trial {
                    taskbar::cover();
                    self.after(Tick::Cover, 300);
                }
            }
            Msg::Downloads(report) => {
                if st.cfg.alerts.downloads {
                    if st.downloads != report.active {
                        st.set_downloads(report.active);
                        if st.pill_transition.is_some() {
                            self.after(Tick::DownloadFrame, 25);
                        }
                        self.dirty |= topic::PILL | topic::DOWNLOADS;
                    }
                    if self.saving && self.st.downloads.is_empty() {
                        self.after(Tick::Downloads, 10000);
                    } else {
                        self.at(Tick::Downloads, report.next_poll);
                    }
                    if !self.quiet() && self.st.cfg.alerts.in_pill {
                        self.st.download_notices.extend(report.notices);
                        self.next_notice();
                    }
                }
            }
            Msg::Printer(i, token, report) => {
                if st.printers.accept(i, token, report) {
                    self.next_notice();
                    self.preview_printer(i, token);
                    self.dirty |= topic::PRINTERS;
                }
            }
            Msg::PrinterHome(i, token, result) => {
                if st.printers.homing == Some((i, token)) {
                    st.printers.homing = None;
                    let message = match result {
                        Ok(()) => tr("Homing requested"),
                        Err(os::web::printer::Phase::Denied) => tr("Access denied"),
                        Err(_) => tr("Check the printer before retrying"),
                    };
                    st.printers.feedback = Some((i, message));
                    self.dirty |= topic::PRINTERS;
                    self.later(Tick::Printers, 0);
                }
            }
            Msg::PrinterImage(i, token, pixels) => {
                if st.printers.frame(i, token, pixels) {
                    self.dirty |= topic::PRINTERS;
                }
            }
            Msg::NetworkReader { enabled, configured, ok } => {
                st.rate_busy = false;
                if !ok {
                    st.rates = None;
                    win::network(false);
                }
                if configured || !enabled && ok {
                    self.set(|c| c.bar.network_reader = configured);
                }
                if !ok && (!enabled || !self.st.rate_mode) {
                    self.say(tr("Live app speeds"), tr("That did not work"));
                }
                self.dirty |= topic::STATS | topic::VIEW;
            }
            Msg::Rates(rows) => {
                if st.cfg.bar.network_reader && win::network_fresh() {
                    st.rates = Some(rows);
                    if st.rate_mode && matches!(self.shown.panel.as_ref().map(|p| &p.what), Some(What::Widget(Island::Network))) {
                        self.dirty |= topic::STATS;
                    }
                }
            }
            Msg::NetworkApps(apps) => {
                if matches!(self.shown.panel.as_ref().map(|p| &p.what), Some(What::Widget(Island::Network))) {
                    st.network_apps = apps;
                    self.dirty |= topic::STATS;
                }
            }
            Msg::PawnIoStarted { configured, connected } => {
                st.pawnio_busy = false;
                // Keep the switch available for removing the task even if the sensor failed.
                if configured {
                    self.set(|c| c.bar.pawnio = true);
                }
                if !connected {
                    win::SENSOR.set(0);
                    win::TCTL.set(None);
                    self.say("PawnIO", if configured { tr("That did not work") } else { tr("Set up the reader in CPU settings") });
                }
                self.dirty |= topic::VIEW;
            }
            Msg::PawnIoStopped(ok) => {
                st.pawnio_busy = false;
                if ok {
                    win::SENSOR.set(0);
                    win::TCTL.set(None);
                    self.set(|c| c.bar.pawnio = false);
                } else {
                    self.say("PawnIO", tr("That did not work"));
                }
                self.dirty |= topic::VIEW;
            }
            Msg::PawnIoDriver(ok) => {
                if ok {
                    self.set_pawnio(true, true);
                } else {
                    self.say("PawnIO", tr("That did not work"));
                }
            }
            Msg::Stats(mut s, top, spike) => {
                if let Some((_, t, power)) = win::TCTL.get().filter(|(at, ..)| at.elapsed().as_secs() < 8) {
                    s.temperature = Some(t);
                    s.cpu_watts = power;
                }
                if st.history.back().is_some_and(|last| s.at.abs_diff(last.at) > 10) {
                    st.history.clear();
                }
                st.history.push_back(os::stats::Stats {
                    cpu: s.cpu,
                    temperature: s.temperature,
                    gpu: s.gpu,
                    gpu_temperature: s.gpu_temperature,
                    cpu_watts: s.cpu_watts,
                    gpu_watts: s.gpu_watts,
                    at: s.at,
                    down: s.down,
                    up: s.up,
                    ..Default::default()
                });
                if st.history.len() > HISTORY {
                    st.history.pop_front();
                }
                let notify = st.cfg.alerts.in_pill && !st.quiet();
                for (i, (name, temp, limit)) in [("CPU", s.temperature, 90.), ("GPU", s.gpu_temperature, 85.)].into_iter().enumerate() {
                    if let Some(t) = temp {
                        if heat_crossing(&mut self.hot[i], t, limit) && notify && st.cfg.alerts.heat {
                            st.local_notices.push_back((tr("High temperature").into(), format!("{name} · {t:.0} °C"), To::Stats));
                        }
                    }
                }
                if let Some(info) = spike.filter(|_| notify && st.cfg.alerts.spikes && self.last_spike.is_none_or(|t| t.elapsed().as_secs() >= 60)) {
                    self.last_spike = Some(Instant::now());
                    st.local_notices.push_back((tr("Resource spikes").into(), info, To::Stats));
                }
                st.stats = s;
                if let Some(t) = top {
                    st.top = t;
                }
                self.dirty |= topic::STATS;
                if !st.local_notices.is_empty() {
                    self.next_notice();
                }
            }
            Msg::Copied(c) => self.copied(c),
            Msg::Dragged => self.drag_on(),
            Msg::Taken(yes) => self.taken(yes),
            Msg::NotOpened(name) => self.say(tr("That did not work"), &name),
            Msg::Dropped(all, after) => self.pin_dropped(&all, after.as_deref()),
            Msg::Icon(k, p) => {
                // Whatever is still in use will be asked for again.
                if st.icons.borrow().len() > 500 {
                    st.icons.borrow_mut().retain(|key, _| key == &k || key.starts_with("tray:"));
                }
                if let Some(slot) = st.icons.borrow_mut().get_mut(&k) {
                    *slot = p.map(|p| Bitmap::new(p.w, p.h, p.bgra));
                }
                if st.tasks.iter().any(|t| st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id) == &k) {
                    self.later(Tick::CacheBar, 1500);
                }
                self.dirty |= topic::ICONS;
            }
            Msg::Apps(v) => {
                if st.apps == v {
                    return;
                }
                let gone: Vec<String> = st.apps.iter().map(|a| a.id.clone()).filter(|id| !v.iter().any(|a| a.id == *id)).collect();
                if !gone.is_empty() {
                    let mut icons = st.icons.borrow_mut();
                    for id in &gone {
                        icons.remove(id);
                    }
                    self.dirty |= topic::ICONS;
                }
                st.apps = v;
                self.mend_pins();
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::AppsChanged => {
                self.apps_changed(1200);
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                st.apps.retain(|a| a.id != id);
                st.icons.borrow_mut().remove(&id);
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let without = |v: Vec<String>| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>();
                    let (start, bar) = (start.map(without), bar.map(without));
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH | topic::ICONS;
                // Its shortcut may go a moment later, so rescan once it has settled.
                self.apps_changed(2000);
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.id.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.names.insert(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Recent(v) => {
                st.recent = v;
                self.dirty |= topic::SEARCH;
            }
            Msg::IndexMemory(index) => self.memory_report(index),
            Msg::IndexChanged => {
                if let Some(index) = &self.to.index {
                    let progress = index.progress();
                    st.index = progress;
                    if self.shown.settings.as_ref().is_some_and(|p| p.what == What::Settings(Page::Search)) {
                        self.dirty |= topic::VIEW;
                    }
                    if self.shown.panel.as_ref().is_some_and(|p| p.what == What::Start) && st.draft(Field::Search).trim().chars().count() >= 2 {
                        self.after(Tick::Files, 120);
                    }
                }
            }
            Msg::Files(q, v) => {
                if st.cfg.search.files && st.draft(Field::Search).trim() == q {
                    st.results.retain(|h| !matches!(h.icon, IconRef::File(_)));
                    st.results.extend(v.iter().map(crate::search::file_hit));
                    crate::search::sort(&mut st.results);
                    if matches!(self.shown.panel.as_ref().map(|p| &p.what), Some(What::Start)) {
                        st.selected = st.selected.min(st.results.len().saturating_sub(1));
                    }
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Reads(yes) => {
                st.reads = Some(yes);
                self.dirty |= topic::LISTS;
            }
            Msg::Words(found) => self.words(found),
            Msg::Weather(w) => match w {
                Some(w) => {
                    st.weather = Some(w);
                    self.dirty |= topic::WEATHER;
                }
                // Perhaps there is no network yet.
                None => self.later(Tick::Weather, 60_000),
            },
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(request, data) => {
                if let Some(c) = st.calendars.iter_mut().find(|c| c.pending == Some(request)) {
                    c.pending = None;
                    c.checked = Some(Instant::now());
                    if let smooth_core::config::CalendarSource::Dav(a) = &mut c.source {
                        if a.color != data.color {
                            a.color = data.color;
                            if let Some(saved) = st.cfg.feeds.caldav.iter_mut().find(|x| x.url == a.url && x.user == a.user) {
                                saved.color = a.color;
                                self.unsaved.config = true;
                            }
                        }
                    }
                    c.data = data;
                    let next = c.next(&st.cfg.feeds, Instant::now());
                    st.visible_events();
                    self.at(Tick::Calendars, next);
                    if self.unsaved.config {
                        self.after(Tick::Save, 400);
                    }
                    self.dirty |= topic::AGENDA | topic::VIEW;
                }
            }
            Msg::Discovered(request, result) => {
                if matches!(st.discovery, Discovery::Searching(id) if id == request) {
                    st.discovery = Discovery::Finished(result);
                    self.dirty |= topic::VIEW;
                }
            }
            Msg::CounterStrike(h, result) => {
                if st.cs2 == Some(h) {
                    match result {
                        Ok(status) => {
                            use os::web::cs2::Status;
                            let bomb = |s| if let Status::Match(score) = s { score.bomb } else { None };
                            let changed = bomb(status) != bomb(st.cs2_status);
                            let announce = status.next_round() && !st.cs2_status.next_round() && st.cfg.alerts.in_pill && !st.quiet();
                            st.cs2_status = status;
                            if changed {
                                st.cs2_fx = bomb(status).filter(|_| !self.motion.reduced).map(|_| Instant::now());
                                if st.cs2_fx.is_some() {
                                    self.after(Tick::BombFx, 16);
                                }
                            }
                            if announce {
                                self.say("Counter-Strike 2", tr("Next round"));
                                if let Some(t) = &mut self.st.toast {
                                    t.to = To::Window(h, wins::pid(util::hwnd(h)));
                                    t.until = t.until.min(Instant::now() + Duration::from_secs(4));
                                }
                            }
                        }
                        Err(e) => {
                            st.cs2_status = os::web::cs2::Status::Disconnected;
                            self.say("Counter-Strike 2", &e);
                        }
                    }
                    self.dirty |= topic::APPS | topic::VIEW;
                }
            }
            Msg::League(h, value) => {
                if st.league == Some(h) && st.game_status != value.unwrap_or_default() {
                    st.game_status = value.unwrap_or_default();
                    self.dirty |= topic::APPS;
                }
            }
            Msg::HaSetup(job, result) => self.ha_result(job, result),
            Msg::Light(token, session, result) => self.light_result(token, session, result),
            Msg::Assistant(token, session, data) => {
                if st.ha_query == Some(token) {
                    st.ha_query = None;
                    st.ha_session = Some(session);
                    st.assistant = data;
                    self.dirty |= topic::GITHUB | topic::VIEW;
                    if st.assistant.is_none() {
                        st.lights = Default::default();
                    } else if st.lights.waiting() {
                        self.after(Tick::Assistant, 0);
                    }
                }
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Limits(accounts, found) => {
                if st.found.codex_since != found.codex_since {
                    // A new account's lower usage is not a reset of the previous plan.
                    self.used_up.retain(|(id, _, _), _| id != "codex");
                }
                if st.accounts != accounts || st.found != found {
                    (st.accounts, st.found) = (accounts, found);
                    self.dirty |= topic::LIMITS;
                }
                self.limits();
            }
            Msg::Release(a) => self.newest(a),
            Msg::Preview(v, p) => {
                if st.update.newer().is_some_and(|r| r.version == v) {
                    st.preview = Some(Bitmap::new(p.w, p.h, p.bgra));
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Fetched(v) => {
                if st.update.busy() {
                    st.update.stage = Stage::Fetching(v);
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Updated(Ok(())) => {
                st.update.stage = Stage::Ready;
                self.dirty |= topic::UPDATE;
                self.keep_timer();
                self.quit();
            }
            Msg::Updated(Err(e)) => {
                if !self.shown.settings.as_ref().is_some_and(|p| p.what == What::Update) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.update.stage = Stage::Failed(e);
                self.dirty |= topic::UPDATE;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(small, accent, blurred) => {
                st.wallpaper = Some(Bitmap::new(small.w, small.h, small.bgra));
                self.walls = blurred.into_iter().map(|(id, p)| (id, Bitmap::new(p.w, p.h, p.bgra))).collect();
                let accent = accent.unwrap_or(smooth_core::color::rgb(0x7aa2f7));
                let glass = !self.walls.is_empty();
                if accent != st.accent || glass {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                }
                self.dirty |= topic::WALL;
            }
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::Kept(Ok(())) => self.say(tr("The settings are saved"), ""),
            Msg::Kept(Err(e)) => self.say(tr("That did not work"), &e),
            Msg::Loaded(None) => self.say(tr("That did not work"), tr("This file does not hold settings of Smooth")),
            Msg::Loaded(Some(mut new)) => {
                new.use_local(&self.st.cfg);
                self.set(|c| *c = *new);
                self.say(tr("The settings are loaded"), "");
            }
            Msg::Picked(p) => self.picked(p),
        }
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, sys.language));
        smooth_core::i18n::set_typed(&util::typed_languages());
        self.gfx.shared.set_locale(smooth_core::i18n::tag());
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| smooth_core::color::readable(smooth_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        self.st.pal = cfg.look.palette(dark, accent);
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper || (self.st.cfg.look.glass == Glass::Live && !util::win11())
    }
    pub fn restyle(&mut self) {
        let solid = self.solid();
        let use_wall = self.wallpaper_glass();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| use_wall);
            let _ = s.restyle(&self.st, self.motion, solid, wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&self) {
        let v = if self.wallpaper_glass() { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v, self.st.cfg.look.blur, self.st.cfg.look.glass_theme);
    }

    /// The screens that get a bar. Notes on the way which ones there are to choose from.
    fn monitors(&mut self) -> Vec<util::Monitor> {
        let all = util::monitors();
        let displays = Display::list(&all, &util::monitor_names());
        if self.st.displays != displays {
            self.st.displays = displays;
            self.dirty = topic::ALL;
        }
        match self.run.screens {
            0 => self.with_bar(&self.st.cfg).into_iter().map(|n| all[n].clone()).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn with_bar(&self, c: &Config) -> Vec<usize> {
        c.bar.bars(&self.st.displays.iter().map(|d| d.key.as_str()).collect::<Vec<_>>())
    }
    fn build(&mut self) -> Result<()> {
        self.screens.clear();
        for m in self.monitors() {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        self.st.bars = self.screens.iter().map(|s| s.m.id).collect();
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        Ok(())
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        let same = {
            let now = self.monitors();
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            let recovered = self.gfx.recover();
            let mut restyle = recovered;
            for s in &mut self.screens {
                if recovered {
                    s.recover_thumbs();
                } else {
                    s.check_thumbs();
                }
                restyle |= s.check_hdr();
                s.check_strip(&self.st);
            }
            if restyle {
                self.restyle();
            }
            return;
        }
        self.start_over();
    }
    pub fn start_over(&mut self) {
        let foreground = wins::foreground();
        let passive_settings = self.run.hands_off || !self.screens.iter().any(|s| s.settings_hwnd() == Some(foreground));
        self.shown = Shown { settings: self.shown.settings.take(), passive_settings, ..Default::default() };
        (self.hover, self.pointer, self.focus, self.switch_cursor) = (None, None, None, None);
        self.st.keys = None;
        self.st.notch_open = None;
        self.grab = crate::input::Grab::None;
        self.gfx.recover();
        if self.build().is_ok() {
            self.refresh_power();
            if let Some(p) = &mut self.shown.settings {
                if !self.screens.iter().any(|s| s.m.id == p.monitor) {
                    p.monitor = self.st.main;
                }
            }
            if self.failed >= GIVE_BACK {
                self.take_over();
            } else {
                self.reserve();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// The words that go with what is playing, as far as they are known. Who skips through a list wants none of them, so
    /// nobody is asked before a song has played for a moment.
    fn lyrics(&mut self) {
        let song = self.st.music().filter(|t| self.st.cfg.bar.lyrics && t.duration > 0.0);
        let found = song.and_then(|t| Some((self.songs.get(&song_key(t))?, t.duration)));
        let lines = found.and_then(|(all, length)| Some(lyrics::pick(all.as_ref()?, length).map_or_else(|| [].into(), |s| s.lines.clone())));
        let wish = song.filter(|t| found.is_none() && t.playing && !self.run.hands_off).map(song_key).unwrap_or_default();
        if wish != self.wish {
            self.cancel(Tick::Lyrics);
            if !wish.is_empty() {
                self.after(Tick::Lyrics, 1200);
            }
            self.wish = wish;
        }
        if lines != self.st.lyrics {
            self.st.lyrics = lines;
            self.dirty |= topic::MEDIA;
        }
    }
    /// Once for each song.
    fn ask_lyrics(&mut self) {
        let key = std::mem::take(&mut self.wish);
        let Some(t) = self.st.music().filter(|t| song_key(t) == key) else { return };
        let url = lyrics::address(&t.title, &t.artist, t.duration);
        if self.songs.len() > 200 {
            self.songs.clear();
        }
        self.songs.insert(key.clone(), if url.is_some() { None } else { Some(vec![]) });
        if let Some(url) = url {
            jobs::songs(&self.link, key, url);
        }
        self.lyrics();
    }
    fn sings(&self) -> bool {
        let read = self.panel() == Some(&What::Home) && self.st.tab == Tab::Lyrics;
        let shown = self.sees_pill() && self.st.pill() == Pill::Media && crate::views::singing(&self.st);
        (read || shown) && self.st.music().is_some_and(|t| t.playing)
    }
    fn next_line(&self) -> Option<u64> {
        let now = self.st.music()?.now();
        let next = self.st.lyrics.as_ref()?.iter().find(|l| l.at > now)?;
        Some(((next.at - now) * 1000.0) as u64 + 5)
    }
    /// Can the pill be seen on some screen? Next to a game it can, on another one.
    fn sees_pill(&self) -> bool {
        self.visible && self.screens.iter().any(|s| s.side.shows(Island::Pill) && !self.st.notch_closed(s.m.id))
    }
    /// Whether somebody can see in the pill how far the song is.
    fn progress(&self) -> bool {
        self.st.cfg.bar.progress && self.sees_pill() && self.st.pill() == Pill::Media
    }
    fn over_notch(&self) -> Option<isize> {
        let (win, Slot::Bar(Island::Pill), _) = self.hover? else { return None };
        let s = self.screens.iter().find(|s| s.input == win)?;
        (self.st.notch_on(s.m.id) && s.side.shows(Island::Pill) && s.surface(Slot::Bar(Island::Pill)).is_some_and(|f| f.what == What::Island(Island::Pill))).then_some(s.m.id)
    }

    pub fn notch_pointer(&mut self) {
        if !self.st.cfg.bar.notch {
            return;
        }
        if let Some(id) = self.over_notch() {
            self.cancel(Tick::NotchClose);
            if self.st.notch_open != Some(id) {
                let ms = if self.st.notch_closed(id) { self.st.cfg.bar.notch_delay_ms } else { 0 };
                self.after(Tick::NotchOpen, ms.into());
            }
        } else {
            self.cancel(Tick::NotchOpen);
            if self.st.notch_open.is_some() {
                self.after(Tick::NotchClose, self.st.cfg.bar.notch_hide_ms.into());
            }
        }
    }

    /// The screen where the pointer is on music in the pill, and how wide that is.
    fn over_music(&self) -> Option<(isize, f32)> {
        let (win, slot @ Slot::Bar(Island::Pill), _) = self.hover? else { return None };
        let s = self.screens.iter().find(|s| s.input == win)?;
        let f = s.surface(slot).filter(|f| f.what == What::Island(Island::Pill))?;
        // Resting on the top edge reveals the song. Moving onto the player reveals its keys.
        if self.st.notch_on(s.m.id) && !self.pointer.is_some_and(|(_, x, y)| y >= crate::layout::MARGIN && f.rect.contains(x, y)) {
            return None;
        }
        (self.st.cfg.bar.keys && !self.st.notch_closed(s.m.id) && self.st.pill() == Pill::Media).then_some((s.m.id, f.rect.w))
    }
    /// Its keys come when the pointer rests there, not when it passes by, and go with it.
    pub fn media_keys(&mut self) {
        match (self.over_music(), self.st.keys) {
            (Some(o), Some(k)) if o.0 == k.monitor => {}
            (None, None) => self.cancel(Tick::Keys),
            (_, Some(_)) => {
                self.st.keys = None;
                self.dirty |= topic::PILL;
            }
            (Some(_), None) if !self.waiting(Tick::Keys) => self.after(Tick::Keys, 140),
            _ => {}
        }
    }
    /// Show for a moment that something small has changed.
    pub fn hint(&mut self, glyph: char, what: &str, how: &'static str) {
        if self.st.cfg.bar.changes {
            self.st.volume_until = None;
            self.st.hint = Some(Hint { glyph, what: what.into(), how, until: Instant::now() + Duration::from_millis(1800) });
            self.dirty |= topic::PILL;
        }
    }
    /// Something other than the keys has changed the volume, and Windows is about to say so.
    fn instead_of_bubble(&mut self) {
        // Whoever leaves the volume keys to Windows wants its bubble, and in a game nothing of ours is in the way.
        if keys::VOLUME.load(Relaxed) && !self.game {
            wins::hide_bubble(self.bubble.0);
            self.volume_shown();
        }
    }
    fn take_keys(&self) {
        let g = &self.st.cfg.general;
        let on = !self.run.trial && !self.game;
        let win_only = !self.run.trial && self.game && g.win_key;
        keys::WIN_ONLY.store(win_only, Relaxed);
        let task_manager = !self.run.trial && os::shell_modules::argus_shortcut();
        keys::TASK_MANAGER.store(task_manager, Relaxed);
        let task_view = !self.run.trial && os::shell_modules::task_view_shortcut();
        keys::TASK_VIEW.store(task_view, Relaxed);
        keys::WIN.store(on && g.win_key, Relaxed);
        let alt_tab = !self.run.trial && g.alt_tab;
        keys::ALT_TAB.store(alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips, Relaxed);
        keys::NOTES.store(on && self.st.cfg.home.notifications, Relaxed);
        let locks = self.st.cfg.bar.changes;
        keys::LOCKS.store(on && locks, Relaxed);
        if task_manager || task_view || win_only || alt_tab || on && (g.win_key || g.media_keys || clips || locks) {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
    }
    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        self.take_keys();
        let g = &self.st.cfg.general;
        let on = !self.run.trial;
        if on && g.replace_taskbar {
            // Let Explorer hide first. A slow Explorer must not block input or the tray.
            let link = self.link.clone();
            taskbar::hide(g.strict_taskbar, move || link.send(Msg::TrayReady));
            self.after(Tick::StartTray, 300);
            self.after(Tick::Cover, 500);
        } else if on {
            self.cancel(Tick::Cover);
            self.cancel(Tick::StartTray);
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
            self.st.native.clear();
            self.st.badges.clear();
        }
        self.reserve();
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        let c = &self.st.cfg;
        wins::FOLLOW.store(self.screens.iter().any(|s| self.st.hide_on(s.m.id) == Hide::Covered), Relaxed);
        let on = c.bar.reserve_space && c.general.replace_taskbar && !self.run.trial;
        for s in &mut self.screens {
            s.reserve(&self.st, on && self.st.hide_on(s.m.id) == Hide::Never);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: Windows takes some seconds to put a new shortcut into its own
    /// list, or to drop one, and does not say when it has.
    fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    fn refresh_search(&mut self) {
        if self.panel() != Some(&What::Start) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.st.selected = self.st.selected.min(self.st.results.len().saturating_sub(1));
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| smooth_core::tasks::mend(v, &st.shortcuts, &apps);
        let (bar, start) = (st.cfg.bar.pins.as_deref().map(mend), st.cfg.bar.start_pins.as_deref().map(mend));
        st.taskbar_pins = mend(&st.taskbar_pins);
        let muted = st
            .cfg
            .alerts
            .muted
            .iter()
            .map(|id| {
                if smooth_core::tasks::rustcord_update(id) {
                    if let Some(i) = smooth_core::tasks::match_app("", id, &apps) {
                        return apps[i].0.to_owned();
                    }
                }
                id.clone()
            })
            .collect();
        self.set(|c| (c.bar.pins, c.bar.start_pins, c.alerts.muted) = (bar, start, muted));
    }

    /// Pin what was dropped between the apps to that place.
    fn pin_dropped(&mut self, all: &[smooth_core::tasks::Shortcut], after: Option<&str>) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut ids: Vec<String> = vec![];
        for id in all.iter().map(|s| smooth_core::tasks::stands_for(s, &apps)) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        smooth_core::tasks::put(&mut st.order, &ids, after);
        let pins = st.order.iter().filter(|o| ids.contains(o) || st.pins().contains(o)).cloned().collect();
        self.set(|c| {
            c.bar.pins = Some(pins);
            c.bar.hidden_apps.retain(|h| !ids.contains(h));
        });
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        for w in &list {
            let own = smooth_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || smooth_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            let id = own.or_else(app).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            smooth_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        for t in smooth_core::tasks::opened(&st.tasks, &tasks).filter(|t| t.id.contains(":\\") && st.icons.borrow().contains_key(&t.id)) {
            // Its picture was looked for while there was no window to ask.
            self.to.loader.load(t.id.clone(), t.windows.first().copied());
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        let game =
            |name: &str| list.iter().find(|w| w.exe.rsplit(['/', '\\']).next().is_some_and(|s| s.eq_ignore_ascii_case(name)) && tasks.iter().any(|t| t.windows.contains(&w.hwnd))).map(|w| w.hwnd);
        let league = game("League of Legends.exe").filter(|_| st.cfg.games.league);
        let cs2 = game("cs2.exe").filter(|_| st.cfg.games.cs2);
        let changed = !st.tasks.iter().map(|t| (&t.id, t.pinned)).eq(tasks.iter().map(|t| (&t.id, t.pinned)));
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        if st.cs2 != cs2 {
            st.cs2 = cs2;
            st.cs2_status = Default::default();
            st.cs2_fx = None;
            self.to.cs2 = cs2.map(|h| {
                let (tx, rx) = std::sync::mpsc::channel();
                let link = self.link.clone();
                util::thread("cs2", move || {
                    if let Err(e) = os::web::cs2::listen(rx, |score| link.send(Msg::CounterStrike(h, Ok(score)))) {
                        link.send(Msg::CounterStrike(h, Err(e.to_string())));
                    }
                });
                tx
            });
        }
        if st.league != league {
            st.league = league;
            st.game_status = Default::default();
            self.to.league = league.map(|h| {
                let (tx, rx) = std::sync::mpsc::channel();
                let link = self.link.clone();
                util::thread("league", move || {
                    let mut last = None;
                    loop {
                        let value = os::web::league::current();
                        if last != value {
                            link.send(Msg::League(h, value));
                            last = value;
                        }
                        let delay = if value.is_none() { 4000 } else { 950 };
                        if !matches!(rx.recv_timeout(Duration::from_millis(delay)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                            break;
                        }
                    }
                });
                tx
            });
        }
        if changed {
            self.later(Tick::CacheBar, 1500);
        }
        self.activated();
        // The last window of the app that is being looked at is gone, so there is nothing to look at.
        if matches!(self.panel(), Some(What::Windows(id)) if !self.st.owner.values().any(|o| o == id)) {
            self.close(!self.soft);
        }
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Both the Task View button and Win+Tab give the same Explorer window the foreground.
    fn task_view_changed(&mut self, h: isize) {
        if self.task_view == Some(h) {
            return;
        }
        if self.task_view.take().is_some() {
            self.aside();
        }
        if self.game || self.run.trial || !self.st.cfg.general.replace_taskbar || !wins::explorer_island(h) {
            return;
        }
        let top = self.st.cfg.bar.edge == Edge::Top;
        let screens: Vec<_> = self.screens.iter().map(|s| (s.m.clone(), (crate::layout::STRIP * s.scale).round() as i32)).collect();
        let link = self.link.clone();
        util::thread("task-view-layout", move || {
            if taskbar::fit_task_view(h, &screens, top).unwrap_or(false) {
                link.send(Msg::TaskViewShown(h));
            }
        });
    }

    /// Step aside on screens where something covers everything; respect the Start and switcher preferences in games.
    pub fn look_around(&mut self) {
        let foreground = wins::foreground();
        self.task_view = self.task_view.filter(|h| *h == foreground);
        // Start takes focus from the game. Keep checking the window it will return to.
        let front = if self.game && self.panel().is_some() && self.before != 0 && self.screens.iter().any(|s| s.input == foreground) { self.before } else { foreground };
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.hide_on(s.m.id) == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if [Some(front), top].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        let front_is_game = !covered.is_empty() && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            let known = exe.contains("\\steamapps\\common\\") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase())) || wins::listed_game(&exe);
            wins::fullscreen(front).is_some() && known || wins::game_running()
        };
        let front_is_shell_overlay = (self.game || self.saving) && !front_is_game && wins::shell_overlay(front);
        self.saving = step_aside_game(self.st.cfg.games.save_resources, self.saving, !covered.is_empty(), front_is_game, front_is_shell_overlay);
        let game = step_aside_game(self.st.cfg.games.step_aside, self.game, !covered.is_empty(), front_is_game, front_is_shell_overlay);
        let monitor = if (game || self.saving) && front_is_game && front == foreground { wins::fullscreen(foreground) } else { None };
        if self.st.game_monitor != monitor {
            self.st.game_monitor = monitor;
            self.dirty |= topic::PILL;
        }
        if game != self.game {
            self.game = game;
            if game {
                self.close(false);
                self.take_keys();
            } else {
                self.take_over();
            }
            for s in &self.screens {
                s.vanish(game);
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None) || self.in_tray_menu();
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        self.covered = covered;
        self.aside();
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.task_view.is_none() && (self.covered.contains(&id) || self.game && self.covered.is_empty());
            self.screens[n].keep_off(&self.st, full);
            let s = &self.screens[n];
            let away = self.task_view.is_none() && (full || self.st.hide_on(id) == Hide::Always || self.reached.contains(&id));
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what));
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = !full && s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let side = Side::of(Scene {
                away,
                revealed: self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu,
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id),
                news: (!full && self.st.notch_on(id)) || pointed || shot || self.news(full, id),
            });
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    /// Full-screen video only gets volume feedback. Games also get a silent notification.
    fn news(&self, full: bool, monitor: isize) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        if full && st.game_monitor == Some(monitor) {
            return st.show_game_notice(code);
        }
        let shot = st.shot.is_some_and(|s| s.until > now) || st.hint.as_ref().is_some_and(|h| h.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code || st.update_offer().is_some() || st.update.busy())
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then_some(if self.st.cfg.bar.edge == Edge::Bottom { s.m.y + s.m.h - y } else { y - s.m.y })
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.point(x - s.m.x, 0).0)
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    fn power(&mut self) -> bool {
        let before = self.st.battery;
        let b = power::battery();
        if b != before {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
        power_source_changed(before, b)
    }
    fn refresh_power(&mut self) {
        let _ = self.to.power.send(power::Pick::Refresh);
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// Open a panel. `from`: what it belongs to; found out when not given.
    pub fn open(&mut self, what: What, monitor: Option<isize>, from: Option<Rect>) {
        self.clear_tray_menu();
        self.close_menu();
        self.cancel(Tick::Unhover);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        if matches!(what, What::Settings(_) | What::Update) {
            if let What::Settings(page) = what {
                self.st.settings_group = Some(page);
                self.st.settings_nav = None;
            }
            self.st.drafts.remove(&Field::SettingsSearch);
            self.close(false);
            self.set_field(None);
            self.show_focus(None);
            let existing = self.shown.settings.as_ref();
            let monitor = existing.map_or(monitor, |p| p.monitor);
            if existing.is_some_and(|p| p.what == What::Settings(Page::Assistant) && p.what != what) {
                self.ha_clear();
            } else if existing.is_some_and(|p| p.what == What::Settings(Page::Printers) && p.what != what) {
                self.edit_printer(None);
            } else if existing.is_some_and(|p| p.what == What::Settings(Page::Calendars) && p.what != what) {
                self.forget_calendar_password();
            }
            if self.shown.settings.as_ref().is_none_or(|p| p.what != what) {
                self.prepare(&what);
            }
            self.shown.settings = Some(Panel { what, monitor, from: Default::default() });
            self.shown.passive_settings = self.run.hands_off;
            if !self.run.hands_off {
                if let Some(h) = self.screen(monitor).and_then(Overlay::settings_hwnd) {
                    win::restore_settings(h);
                }
            }
            self.dirty |= topic::VIEW;
            return;
        }
        let island = match &what {
            What::Windows(_) | What::Widget(Island::Apps) => Island::Apps,
            _ => crate::overlay::panel_owner(&what).unwrap_or(Island::Pill),
        };
        let from = from.or_else(|| {
            let s = self.screen(monitor)?;
            if !self.st.cfg.bar.floating_panels || crate::overlay::panel_owner(&what).is_none() {
                return s.island(island).or_else(|| s.island(Island::Pill));
            }
            let target = what.bar_target();
            let bar = s.surface(Slot::Bar(island)).or_else(|| s.surface(Slot::Bar(Island::Pill)))?;
            let button = bar.page.out.spots.iter().find(|b| matches!(&b.act, Act::Toggle(w) if w == target));
            Some(button.map_or(bar.rect, |b| b.r.offset(bar.rect.x, bar.rect.y)))
        });
        let back_to_day = matches!(what, What::Home | What::Calendar) && self.panel().and_then(What::agenda_back).as_ref() == Some(&what);
        if self.game && matches!(what, What::Start | What::Switcher) {
            if let Some(screen) = self.screen(monitor) {
                screen.vanish(false);
            }
        }
        let fresh = self.panel() != Some(&what);
        let was = std::mem::take(&mut self.soft);
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.shown.tip = None;
        self.st.monitor = monitor;
        self.focus = None;
        self.set_field(None);
        if fresh {
            self.switch_cursor = matches!(what, What::Switcher).then(|| self.pointer());
        }
        if (fresh || was) && !back_to_day {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        // A game can keep recentering the pointer until it loses foreground focus.
        let switcher = what == What::Switcher;
        if !self.run.hands_off && (!switcher || self.game || wins::fullscreen(wins::foreground()).is_some() || win::cursor_confined()) {
            if let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) {
                let h = self.screens[n].input;
                let front = wins::foreground();
                if front != h {
                    if !self.screens.iter().any(|s| s.input == front) {
                        self.before = front;
                    }
                    win::focus(h);
                }
                if fresh && what == What::Start && self.st.game_monitor == Some(monitor) && wins::foreground() == h {
                    // Render Start with the desktop tint before the delayed foreground event arrives.
                    self.st.game_monitor = None;
                    self.dirty |= topic::PILL;
                    self.screens[n].start_from_game = self.st.cfg.look.glass_theme;
                }
                if switcher && wins::foreground() == h {
                    win::release_cursor();
                    self.switch_cursor = Some(self.pointer());
                }
            }
        }
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn pill_target(&mut self) {
        if self.st.pill() == Pill::Download {
            self.st.tab = Tab::Downloads;
        }
        if self.st.pill() == Pill::Print {
            let i = self.st.printers.on_bar();
            self.st.printers.select(i);
        }
    }

    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        self.shown.panel = Some(Panel { what, monitor, from });
        self.shown.tip = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        self.st.mixer = false;
        if self.st.reads.is_none() && matches!(w, What::Clips | What::Shot | What::Home) {
            jobs::reads(&self.link);
        }
        if matches!(w, What::Quick(Quick::Main | Quick::Tray) | What::Widget(Island::Tray)) {
            tray::ask_again();
        }
        let watch = matches!(w, What::Quick(Quick::Sound));
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
                if self.st.cfg.search.recent {
                    jobs::recent(&self.link);
                }
            }
            What::Widget(Island::Batteries) => self.later(Tick::Rescan, 0),
            What::Welcome(2) => self.st.autostart = crate::install::autostart(),
            What::Clips => self.open_clips(),
            What::Home | What::Calendar => {
                self.st.now = util::local_now();
                self.st.day = self.st.today();
            }
            What::Quick(q) => {
                let _ = self.to.power.send(power::Pick::Refresh);
                let _ = self.to.light.send(power::Cmd::Refresh);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                        // The tile names the one that is connected.
                        let _ = self.to.net.send(net::Cmd::Devices);
                    }
                    _ => {}
                }
            }
            What::Update => {
                if self.st.update.release.is_none() {
                    self.st.update.release = Some(crate::update::bundled());
                }
                self.update_preview();
            }
            What::Weather => self.st.forecast = 0,
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::Assistant) => self.later(Tick::Assistant, 0),
            What::Widget(Island::Ai) => self.after(Tick::Limits, 0),
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Disk | Island::Network) => {
                self.st.top.clear();
                if *w == What::Widget(Island::Network) && self.st.rate_mode && self.st.cfg.bar.network_reader {
                    self.network_reader(true, false);
                }
                self.later(Tick::Stats, 0);
            }
            What::Settings(_) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::Name, &c.general.name), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.st.drafts.insert(Field::TorrentPort, TextBox::new(&c.alerts.torrent_port.to_string()));
                self.st.autostart = crate::install::autostart();
                self.st.claude_ready = crate::install::claude_ready();
                self.st.cli = [true, false].map(crate::install::cli::ready);
                if *w == What::Settings(Page::Assistant) {
                    self.ha_action(crate::ha::Action::Start);
                }
            }
            _ => {}
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.clear_tray_menu();
        self.close_menu();
        self.shown.tip = None;
        let Some(p) = self.shown.panel.take() else { return };
        if p.what == What::Switcher {
            self.clear_switch();
        }
        self.commit_field();
        self.set_field(None);
        self.forget_password();
        self.st.only = None;
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed {
            self.set(|c| c.general.welcomed = true);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.focus = None;
        self.soft = false;
        self.switch_cursor = None;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 5000);
        let mine = wins::foreground();
        if back && self.before != 0 && self.screens.iter().any(|s| s.input == mine) {
            // The window that was in front may be the one that was just closed.
            let next = Some(self.before).filter(|w| wins::exists(*w)).or_else(|| self.st.wins.iter().find(|w| !w.minimized && wins::exists(w.hwnd)).map(|w| w.hwnd));
            if let Some(w) = next {
                wins::activate(w);
            }
        }
        self.before = 0;
        if self.game {
            if let Some(screen) = self.screen(p.monitor) {
                screen.vanish(true);
            }
        }
    }
    pub fn close_settings(&mut self) {
        if self.shown.panel.is_none() {
            self.set_field(None);
            self.show_focus(None);
            self.close_menu();
        }
        self.st.drafts.remove(&Field::SettingsSearch);
        self.shown.settings = None;
        self.st.settings_nav = None;
        if self.st.update.newer().is_none() {
            self.st.preview = None;
        }
        self.later(Tick::Trim, 5000);
        self.edit_printer(None);
        self.ha_clear();
        self.forget_calendar_password();
        self.dirty |= topic::VIEW;
    }

    pub fn forget_password(&mut self) {
        self.st.wifi_ask = None;
        self.st.drafts.remove(&Field::WifiPassword);
    }

    pub fn forget_calendar_password(&mut self) {
        self.st.drafts.remove(&Field::CalDavPassword);
        self.st.discovery = Discovery::Idle;
    }
    pub fn close_menu(&mut self) {
        if self.shown.menu.take().is_some() {
            self.focus = None;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.clear_tray_menu();
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.focus = None;
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        let front = wins::foreground();
        if !self.run.hands_off && !self.screens.iter().any(|s| s.settings_hwnd() == Some(front)) {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if front != h {
                    self.before = front;
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, including its subpages.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && p.what.bar_target() == w.bar_target())
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        if self.to.notes.is_none() {
            // Read before they were switched off.
            return;
        }
        match e {
            notify::Event::Denied => {
                self.st.notes_denied = true;
                self.st.notes.clear();
                self.st.chat_badges = Default::default();
            }
            notify::Event::All(mut v, mut new) => {
                for n in &mut v {
                    self.st.fix_rustcord_sender(n);
                }
                self.st.notes_denied = false;
                self.st.chat_badges.sync(&self.st.notes, &v, &mut new);
                self.st.notes = v;
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                for n in fresh.into_iter().rev() {
                    self.toast(n);
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.quiet()
    }
    /// Let the pill say something.
    pub fn toast(&mut self, n: notify::Note) {
        // The same thing said twice: by a program and by the phone, or as a balloon that Windows
        // turns into a notification.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        // The chat badge already paired tray copies. Distinct Windows alerts can have identical text.
        let chat = n.id != 0 && crate::chat::client(&n.aumid).or_else(|| crate::chat::client(&n.app)).is_some();
        if (again && !chat) || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        if self.st.cfg.alerts.codes {
            if let Some(d) = smooth_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                if self.st.cfg.alerts.in_pill {
                    self.st.notice_pending = Some(Pill::Code);
                }
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        if self.st.cfg.alerts.in_pill && !self.quiet() {
            self.st.notice_pending = Some(Pill::Toast);
            self.st.toast = Some(Toast { note: n, until: Instant::now() + secs, to: To::Sender });
            self.dirty |= topic::NOTES;
        }
    }
    pub fn next_notice(&mut self) {
        if self.st.toast.as_ref().is_some_and(|t| t.until > Instant::now()) {
            return;
        }
        let Some((i, phase, detail)) = self.st.printers.notices.pop_front() else {
            if self.quiet() || !self.st.cfg.alerts.in_pill {
                self.st.download_notices.clear();
                self.st.local_notices.clear();
            }
            if let Some((title, body, to)) = self.st.local_notices.pop_front() {
                self.say(&title, &body);
                if let Some(t) = self.st.toast.as_mut() {
                    t.to = to;
                }
                return;
            }
            if let Some((item, failed)) = self.st.download_notices.pop_front() {
                let body = if item.name.is_empty() { item.source.into() } else { format!("{} · {}", item.source, item.name) };
                self.say(if failed { tr("Download failed") } else { tr("Download finished") }, &body);
                if let Some(t) = &mut self.st.toast {
                    t.to = To::Download { source: item.source, failed };
                }
            }
            return;
        };
        let name = &self.st.cfg.bar.printers[i].name;
        let body = if detail.is_empty() { name.clone() } else { format!("{name} · {detail}") };
        let failed = phase == os::web::printer::Phase::Fault;
        self.say(
            if failed {
                tr("Print failed")
            } else if phase == os::web::printer::Phase::Printing {
                tr("3D printers")
            } else {
                tr("Print finished")
            },
            &if phase == os::web::printer::Phase::Finished { format!("{body} · 100%") } else { body },
        );
        if let Some(t) = &mut self.st.toast {
            t.to = To::Printer { index: i, failed };
        }
    }

    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, app: smooth_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None, click: None };
        self.st.notice_pending = Some(Pill::Toast);
        self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    /// Whether the tray icons are shown in a panel, which has the keyboard. On the bar they leave it where it is.
    fn tray_in_panel(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Main))
    }
    /// A tray app can only take focus for its menu if the foreground app grants it. Until the menu is gone the bar stays
    /// below it.
    pub fn begin_tray_menu(&mut self, input: isize, window: isize, pid: u32) {
        if pid == 0 || self.run.hands_off {
            return;
        }
        let panel = self.tray_in_panel();
        if panel && wins::foreground() != input {
            win::focus(input);
        }
        self.tray_menu = Some(TrayMenu { window, pid, input, focus: MenuFocus::Waiting });
        // On the bar nothing waits to be closed, so a slow program may take its time.
        self.later(Tick::TrayMenu, if panel { 500 } else { 3000 });
    }

    pub fn resume_tray_input(&mut self, input: isize) {
        if !self.run.hands_off && self.tray_in_panel() && self.tray_menu.as_ref().is_some_and(|menu| menu.input == input) && wins::foreground() != input {
            win::focus(input);
        }
    }

    /// Is the menu of a tray icon open, or about to be? The bar does not leave from under it.
    fn in_tray_menu(&self) -> bool {
        self.tray_menu.as_ref().is_some_and(|m| matches!(m.focus, MenuFocus::Waiting) || wins::menu_of(m.pid, |h| self.st.wins.iter().any(|w| w.hwnd == h)))
    }
    fn clear_tray_menu(&mut self) {
        self.tray_menu = None;
        self.cancel(Tick::TrayMenu);
    }

    fn tray_foreground(&mut self, settled: bool) {
        let Some(menu) = &mut self.tray_menu else { return };
        let front = wins::foreground();
        let foreground = if front == menu.input {
            Foreground::Panel
        } else if wins::pid(util::hwnd(front)) == menu.pid {
            Foreground::Owner
        } else {
            Foreground::Elsewhere
        };
        match menu.focus.change(foreground, settled, wins::exists(menu.window)) {
            tray_menu::Action::KeepWaiting => {}
            tray_menu::Action::TrackOwner => {
                menu.focus = MenuFocus::App;
                self.cancel(Tick::TrayMenu);
            }
            tray_menu::Action::WaitForExit => self.later(Tick::TrayMenu, 120),
            tray_menu::Action::Clear => self.clear_tray_menu(),
            tray_menu::Action::Close => self.close(false),
            tray_menu::Action::Restore => {
                let input = menu.input;
                self.clear_tray_menu();
                if self.tray_in_panel() {
                    win::focus(input);
                }
            }
        }
    }

    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Badges(all) => {
                self.st.badges = all.into_iter().map(|(h, p)| (h, Bitmap::new(p.w, p.h, p.bgra.clone()))).collect();
                self.dirty |= topic::APPS;
            }
            tray::Event::Progress(all) => {
                self.st.native = all;
                self.dirty |= topic::PILL | topic::DOWNLOADS;
            }
            tray::Event::Icons(v) => {
                self.st.update_tray(v);
                self.dirty |= topic::TRAY;
            }
            tray::Event::Balloon { hwnd, title, body } => {
                // A balloon can arrive with the very first registration of its icon.
                let exe = util::process_path(wins::pid(util::hwnd(hwnd))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| !exe.is_empty() && a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                let mut n = notify::Note { id: 0, app: self.st.app_name(&id), aumid: id, title, body, at: util::now(), face: None, click: None };
                self.st.fix_rustcord_sender(&mut n);
                if self.to.notes.is_some() && self.st.chat_badges.balloon(&n) {
                    self.dirty |= topic::APPS;
                }
                if !self.st.cfg.alerts.muted.contains(&n.aumid) {
                    self.toast(n);
                }
            }
        }
    }
    /// Say when a limit is nearly used up, and when it is back.
    fn limits(&mut self) {
        let now = util::now();
        let seats = usage::seats(&self.st.cfg.ai, &self.st.accounts);
        let mut news = vec![];
        for (p, seat) in self.st.accounts.iter().zip(seats) {
            for w in &p.windows {
                let is = w.current(now);
                let was = self.used_up.insert((p.id.clone(), w.label.clone(), w.length), is.used);
                if let Some(t) = was.and_then(|was| usage::turn(was, is.used)).filter(|_| seat != Seat::Hidden) {
                    news.push((p.name.clone(), t, is));
                }
            }
        }
        if self.st.cfg.ai.warn && !self.quiet() {
            for (name, t, w) in news {
                let what = crate::views::widgets::window_name(&w);
                let limit = |used| crate::views::bar::limit(&self.st.cfg.ai, used);
                match t {
                    Turn::NearlyOut if w.resets_at > now => self.say(
                        &format!("{name}: {}", tr("limit nearly used up")),
                        &format!("{what}: {}, {}", limit(w.used), tr("resets in {}").replace("{}", &smooth_core::i18n::span(w.resets_at - now))),
                    ),
                    Turn::NearlyOut => self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}", limit(w.used))),
                    Turn::Fresh => self.say(&format!("{name}: {}", tr("limit is back")), &what),
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = smooth_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.say(&a.title, &body);
        if let Some(t) = &mut self.st.toast {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    // New versions.

    /// The first moments of this copy. If it is an update, or one that had to be taken back, that is worth a word.
    fn arrived(&mut self) {
        let kept = file("timer.json");
        if kept.exists() {
            let t: KeptTimer = store::load(&kept);
            let _ = std::fs::remove_file(kept);
            if let Some(ms) = t.now(util::now()) {
                let left = Duration::from_millis(ms as u64);
                let mut timer = Timer { total: t.total, ends: Instant::now(), paused: Some(left), focus: t.focus };
                if !t.paused {
                    timer.go_on();
                }
                self.st.timer = Some(timer);
            }
        }
        let memory = &mut self.st.update.memory;
        let was = memory.clone();
        let own = Version::own();
        let news = memory.begin(own);
        if *memory != was {
            crate::install::refresh();
            let _ = store::save(&crate::update::memory_file(), memory);
        }
        // Whoever has just updated may ask at once what is new. Otherwise there is no hurry, and maybe no network yet.
        self.after(Tick::Update, if news == Some(News::Updated) { 1000 } else { 40_000 });
        // By then the old copy has seen that this one is well.
        self.after(Tick::Clean, 40_000);
        let own = own.to_string();
        match news {
            Some(News::Updated) => self.say_update(&format!("Smooth {own} installed"), "Click to see what's new"),
            Some(News::Failed(v)) => self.say_update(&tr("Smooth {} did not start").replace("{}", &v), &tr("So this is {} again").replace("{}", &own)),
            None => {}
        }
    }
    /// A word about a version; a click on it shows more.
    fn say_update(&mut self, title: &str, body: &str) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            t.to = To::Update;
            t.until += Duration::from_secs(6);
        }
    }
    pub fn begin_update(&mut self, version: Version) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let Some(r) = u.newer().filter(|r| r.version == version).cloned() else { return };
        u.stage = Stage::Fetching(0.);
        self.dirty |= topic::UPDATE;
        crate::update::fetch(&self.link, r, self.run.trial);
    }

    pub fn dismiss_update(&mut self, version: Version) {
        let u = &mut self.st.update;
        if u.busy() || u.newer().is_none_or(|r| r.version != version) {
            return;
        }
        u.memory.dismissed = version.to_string();
        if let Err(e) = store::save(&crate::update::memory_file(), &u.memory) {
            self.say(tr("That did not work"), &e.to_string());
        }
        self.dirty |= topic::UPDATE;
    }

    pub fn look_for_update(&mut self) {
        if !self.st.update.busy() {
            self.st.update.stage = Stage::Looking;
            self.dirty |= topic::UPDATE;
            crate::update::look(&self.link);
        }
    }
    fn newest(&mut self, a: Answer) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let asked = u.stage == Stage::Looking;
        u.stage = Stage::Rest;
        match a {
            Answer::Newest(r) => {
                if u.release.as_ref().is_some_and(|old| old.version != r.version) {
                    self.st.preview = None;
                }
                (u.release, u.looked) = (Some(r), Some(util::local_now()));
            }
            Answer::Nothing => {
                u.looked = Some(util::local_now());
                u.release = None;
                self.st.preview = None;
            }
            Answer::Silence => {
                if asked {
                    u.stage = Stage::Failed(tr("GitHub does not answer").into());
                }
                self.later(Tick::Update, 30 * 60_000);
            }
        }
        self.dirty |= topic::UPDATE;
        if self.shown.settings.as_ref().is_some_and(|p| p.what == What::Update) {
            self.update_preview();
        }
    }

    fn update_preview(&mut self) {
        if self.st.preview.is_some() {
            return;
        }
        if let Some(r) = self.st.update.newer() {
            if let Some(sum) = &r.preview {
                crate::update::preview(&self.link, r.version, sum.clone());
            }
        } else {
            self.st.local_preview();
        }
    }

    /// A timer goes on in the next copy.
    fn keep_timer(&self) {
        if let Some(t) = &self.st.timer {
            let t = KeptTimer { total: t.total, left: t.left().as_millis() as i64, at: util::now(), paused: t.paused.is_some(), focus: t.focus };
            let _ = store::save(&file("timer.json"), &t);
        }
    }

    /// Tell about what will begin, for whoever wants that.
    fn remind(&mut self, last: i64) {
        let (st, before) = (&self.st, self.st.cfg.home.remind_minutes * 60);
        if before == 0 || self.quiet() {
            return;
        }
        let events = st.events.iter().filter(|e| !e.all_day).map(|e| (e.start, &e.title, e.place.as_str(), &e.link));
        // Without a time they are kept at midnight.
        let own = st.own.iter().filter(|e| smooth_core::date::minutes(e.start) != 0).map(|e| (e.start, &e.title, "", &None));
        let due = events.chain(own).filter(|e| smooth_core::date::soon(e.0, before, last, st.now)).min_by_key(|e| e.0);
        let Some((title, link, when)) = due.map(|(start, title, place, link)| (title.clone(), link.clone(), [&st.clock(smooth_core::date::minutes(start)), place].join("  "))) else { return };
        self.say_long(&title, when.trim_end(), To::Event(link));
    }
    /// Say something that somebody who has just left the desk should still find.
    fn say_long(&mut self, title: &str, body: &str, to: To) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            (t.to, t.until) = (to, t.until.max(Instant::now() + Duration::from_secs(20)));
        }
    }
    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        if self.st.game_monitor.is_none() {
            if self.st.cfg.home.ring {
                audio::ring(true)
            } else {
                audio::chime();
            }
        }
        let rest = if t.focus { self.st.cfg.home.break_minutes * 60 } else { 0 };
        if rest > 0 {
            self.st.timer = Some(Timer::new(rest, false));
            self.say_long(tr("Focus is over"), &format!("{}: {}", tr("Break"), smooth_core::i18n::exact(rest)), To::Timer(true));
        } else {
            self.say_long(if t.focus { tr("Focus is over") } else { tr("Time is up") }, &smooth_core::i18n::exact(t.total), To::Timer(t.focus));
        }
        self.dirty |= topic::TIMER;
    }

    // Settings and files.

    pub fn rebuild_index(&mut self, refresh: bool) {
        jobs::cancel_files();
        self.st.results.retain(|h| !matches!(h.icon, IconRef::File(_)));
        let search = &self.st.cfg.search;
        let enabled = search.files && search.builtin_index;
        if let Some(old) = self.to.index.take() {
            if !enabled {
                old.forget();
            }
        }
        self.to.index = enabled.then(|| os::files::Index::start(self.link.post(|()| Msg::IndexChanged), refresh));
        self.st.index = self.to.index.as_ref().map_or_else(Default::default, os::files::Index::progress);
        self.dirty |= topic::PILL | topic::VIEW | topic::SEARCH;
    }

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        let mut previous_look = was.look.clone();
        previous_look.glass_fps = now.look.glass_fps;
        if previous_look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            self.look();
            if was.look.glass != now.look.glass || (was.look.glass_theme != now.look.glass_theme && self.wallpaper_glass()) {
                self.wallpaper();
            } else if was.look.blur != now.look.blur && self.wallpaper_glass() {
                self.later(Tick::WallBlur, 120);
            }
            self.after(Tick::Restyle, 25);
        }
        if was.general.size != now.general.size || was.bar.edge != now.bar.edge || self.with_bar(&was) != self.with_bar(&now) {
            let open = self.shown.panel.clone();
            self.start_over();
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        }
        let g = |c: &Config| {
            let g = &c.general;
            let hides: Vec<Hide> = self.st.displays.iter().map(|d| c.bar.hide_on(&d.key)).collect();
            (hides, g.replace_taskbar, g.strict_taskbar, g.win_key, g.alt_tab, g.media_keys, g.clips_key && c.feeds.clipboard, c.home.notifications, c.bar.reserve_space, c.bar.hide)
        };
        if g(&was) != g(&now) {
            self.take_over();
            self.look_around();
        } else if was.bar.changes != now.bar.changes {
            self.take_keys();
        }
        if was.feeds.clipboard != now.feeds.clipboard {
            self.clip_sequence = os::clipboard::sequence();
        }
        if !now.alerts.shots || !now.feeds.clipboard {
            self.drop_shot();
        }
        if (was.search.files, was.search.builtin_index) != (now.search.files, now.search.builtin_index) {
            self.rebuild_index(false);
        }
        if !(was.bar.low_battery || was.bar.order.contains(&Island::Batteries)) && (now.bar.low_battery || now.bar.order.contains(&Island::Batteries)) {
            let _ = self.to.net.send(net::Cmd::Batteries);
        }
        if was.bar.lyrics != now.bar.lyrics {
            self.lyrics();
        }
        if was.weather.town != now.weather.town || was.weather.air != now.weather.air {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.weather.air != now.weather.air {
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars || was.feeds.caldav != now.feeds.caldav {
            self.st.update_calendars();
            self.later(Tick::Calendars, 0);
        } else if was.feeds.calendar_settings != now.feeds.calendar_settings {
            self.st.visible_events();
            self.later(Tick::Calendars, 0);
        }
        if now.reads_notifications() != self.to.notes.is_some() {
            self.to.notes(notify::Cmd::Stop);
            self.to.notes = now.reads_notifications().then(|| notify::start(self.link.post(Msg::Notes)));
            self.st.notes.clear();
            self.st.chat_badges = Default::default();
            self.dirty |= topic::NOTES;
            self.st.notes_denied = false;
        }
        if was.alerts.downloads != now.alerts.downloads {
            self.to.downloads = None;
            self.st.set_downloads(Vec::new());
            self.st.download_notices.clear();
            if self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Download { .. })) {
                self.st.toast = None;
            }
            self.later(Tick::Downloads, 0);
            self.dirty |= topic::PILL;
        } else if was.alerts.firefox_downloads != now.alerts.firefox_downloads || was.alerts.chromium_downloads != now.alerts.chromium_downloads {
            self.later(Tick::Downloads, 0);
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.ai != now.ai {
            self.after(Tick::Limits, 0);
        }
        if now.general.updates && !was.general.updates {
            self.look_for_update();
        }
        if was.bar.printers != now.bar.printers {
            self.st.printers = Default::default();
            if self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Printer { .. })) {
                self.st.toast = None;
                self.dirty |= topic::NOTES;
            }
        }
        if was.bar.notch != now.bar.notch {
            self.st.notch_open = None;
            self.st.notch_song = false;
            self.st.keys = None;
            self.cancel(Tick::NotchOpen);
            self.cancel(Tick::NotchClose);
            self.cancel(Tick::NotchSong);
        }
        if was.feeds.assistant != now.feeds.assistant {
            self.st.ha_query = None;
            self.st.ha_session = None;
            self.st.lights = Default::default();
            self.st.assistant = None;
            self.later(Tick::Assistant, 0);
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        let bar_pins_changed = was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps;
        if was.games != now.games {
            self.look_around();
        }
        if bar_pins_changed || was.games != now.games {
            self.windows();
        }
        if bar_pins_changed || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        if was.bar.gpu != now.bar.gpu || was.bar.order != now.bar.order || was.bar.disk != now.bar.disk && now.bar.order.contains(&Island::Disk) {
            self.later(Tick::Stats, 0);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify || was.bar.icon_size != now.bar.icon_size {
            self.after(Tick::Restyle, 0);
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            ok &= st.cfg.save(&file("config.toml")).is_ok();
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= serde_json::to_vec(&st.stash).is_ok_and(|b| os::vault::seal(b).and_then(|bytes| store::write_atomic(&file("stash.json"), &bytes)).is_ok());
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        if self.waiting(Tick::CacheBar) {
            crate::startup::save(&self.st, true);
        }
        self.screen_time();
        self.save();
        win::network(false);
        audio::stop_listening();
        keys::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial {
            taskbar::give_back(Duration::from_secs(2));
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
}

/// Whether Smooth should step aside for a game.
/// While already stepped aside, keep hands off as long as a native Windows shell overlay (Start
/// menu, Search, Task View) holds foreground focus so a second `Win` press closes the native menu
/// instead of opening Smooth's bar and Start menu underneath it.
fn step_aside_game(enabled: bool, was_game: bool, covered: bool, front_is_game: bool, front_is_shell_overlay: bool) -> bool {
    enabled && (covered && front_is_game || was_game && front_is_shell_overlay)
}

/// Start the interface and stay in it until the end.
pub fn start(run: Run, since: Instant) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    // Animations need it for as long as the thread runs.
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    // For dragging things onto the bar.
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    App::new(run, since)?.main_loop();
    Ok(())
}

fn active_levels(listening: bool, playing: bool, incoming: [f32; os::audio::BANDS]) -> Option<[f32; os::audio::BANDS]> {
    (listening && playing).then_some(incoming)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_next_to_a_game_is_still_measured() {
        assert_eq!(measure_every(true, false, true, 30), Some(5000));
        assert_eq!(measure_every(true, false, false, 30), Some(2000));
        assert_eq!(measure_every(false, true, true, 30), Some(1000));
        assert_eq!(measure_every(false, false, true, 30), None);
    }
    /// Such as when Win brings the bar back over a game.
    #[test]
    fn old_numbers_are_replaced_at_once() {
        assert_eq!(measure_every(true, false, true, 0), Some(0));
        assert_eq!(measure_every(true, false, true, 1), Some(250));
        assert_eq!(measure_every(true, false, true, 2), Some(5000));
    }

    #[test]
    fn step_aside_survives_native_start_menu_until_focus_leaves() {
        // Enter game mode when a fullscreen game covers a screen.
        assert!(step_aside_game(true, false, true, true, false));
        // Native Start opens over a borderless fullscreen game (still covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, true, false, true));
        // Native Start opens after an exclusive fullscreen game minimizes (not covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, false, false, true));
        // Focus leaves native Start for the desktop or a regular app -> exit game mode.
        assert!(!step_aside_game(true, true, false, false, false));
        assert!(!step_aside_game(true, true, true, false, false));
        // Native Start opened outside a game (or over a non-game fullscreen video) -> never enter game mode.
        assert!(!step_aside_game(true, false, false, false, true));
        assert!(!step_aside_game(true, false, true, false, true));
        // Disabling the setting exits game mode immediately even while native Start is open.
        assert!(!step_aside_game(false, true, true, true, false));
        assert!(!step_aside_game(false, true, true, false, true));
    }
    #[test]
    fn stale_levels_after_pause_are_ignored() {
        let live = [0.7, 0.5, 0.9, 0.4, 0.6];
        assert_eq!(active_levels(true, true, live), Some(live));
        assert_eq!(active_levels(false, false, live), None);
        assert_eq!(active_levels(true, false, live), None);
        assert_eq!(active_levels(false, true, live), None);
    }
    fn bat(percent: u8, charging: bool, plugged: bool, saver: bool, minutes: Option<u32>) -> power::Battery {
        power::Battery { percent, charging, plugged, saver, minutes }
    }

    #[test]
    fn power_source_changed_tracks_ac_saver_and_presence() {
        let dc = Some(bat(80, false, false, false, Some(240)));
        let ac = Some(bat(80, false, true, false, Some(240)));
        assert!(power_source_changed(dc, ac));
        assert!(power_source_changed(ac, dc));

        let dc_saver = Some(bat(80, false, false, true, Some(240)));
        assert!(power_source_changed(dc, dc_saver));
        assert!(power_source_changed(dc_saver, dc));

        assert!(power_source_changed(None, dc));
        assert!(power_source_changed(dc, None));
    }

    #[test]
    fn power_source_changed_ignores_level_charging_or_none() {
        let base = Some(bat(80, false, false, false, Some(240)));
        assert!(!power_source_changed(base, Some(bat(79, false, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(80, false, false, false, Some(230)))));
        assert!(!power_source_changed(base, Some(bat(80, true, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(81, true, false, false, None))));
        assert!(!power_source_changed(None, None));
    }
}
