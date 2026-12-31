//! Draws any view into a file, without touching the screen: `smooth --render home out.png`.
//! Used to look at the interface while working on it, and for the pictures in the docs.
use crate::state::*;
use crate::ui::*;
use crate::{layout, views};
use smooth_compose::{Bitmap, Gfx, Painter};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{rgb, Color};
use smooth_core::config::{Agents, Config, Island};
use smooth_core::date::{minutes, Date};
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Day, Hour, Sky, Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::Event;
use smooth_core::release::{Note, Release, Version};
use smooth_core::removal::{Entry, Remove};
use smooth_core::stash::{Picture, Sort, StashKind};
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::{Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;

/// `what out.png [light] [en|pl|ru|…] [scale=1.5] [wall=picture.jpg] [accent=#rrggbb] [theme=glass|liquid] [neutral] [notch] [recording]`
/// With an accent the picture is used as it is, so that several views can be put back into one scene.
pub fn run(args: &[String]) -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let has = |f: &str| args.iter().any(|a| a == f);
        let val = |f: &str| args.iter().find_map(|a| a.strip_prefix(f)?.strip_prefix('='));
        smooth_core::i18n::set_language(args.iter().find(|a| smooth_core::i18n::find(a).is_some()).map_or("en", |a| a.as_str()));
        let gfx = Gfx::new()?;
        gfx.shared.set_locale(smooth_core::i18n::tag());
        let scale: f32 = val("scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let make = |wall| {
            let mut st = demo(!has("light"), wall, val("accent").and_then(Color::parse));
            st.cfg.bar.notch = has("notch");
            st.notch_open = st.cfg.bar.notch.then_some(1);
            if matches!(val("theme"), Some("glass" | "liquid")) {
                st.cfg.look.live_refraction = val("theme") == Some("liquid");
                st.cfg.look.recording_glass = has("recording");
                st.cfg.look.glass_theme = true;
                st.cfg.look.glass_accent = !has("neutral");
                st.pal = st.cfg.look.palette(st.pal.dark, st.accent);
            }
            st
        };
        let mut st = make(val("wall"));
        let name = args.first().map_or("bar", |s| s.as_str());
        if has("top") {
            st.cfg.bar.edge = smooth_core::config::Edge::Top;
        }
        if has("floating") {
            st.cfg.bar.floating_panels = true;
        }
        if name == "layers" {
            let dir = std::path::PathBuf::from(args.get(1).map_or(".", |s| s.as_str()));
            let names: Vec<_> =
                args[2.min(args.len())..].iter().filter(|a| !matches!(a.as_str(), "light" | "neutral" | "notch" | "recording") && smooth_core::i18n::find(a).is_none() && !a.contains('=')).collect();
            // Sharp enough to be seen from up close.
            crate::icons::SIZE.store(256, std::sync::atomic::Ordering::Relaxed);
            let picture = |f: &str| val(f).and_then(|p| os::image::load(p, 512).ok()).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            let mut icons = std::collections::HashMap::from([("Notes".to_string(), picture("icon"))]);
            icons.insert(format!("{}{}", crate::icons::FACE, val("face").unwrap_or("")), picture("face"));
            let staged = || {
                let mut st = make(None);
                st.notes[0].face = val("face").map(|f| smooth_core::toast::Face { path: f.into(), round: true });
                if let Some(p) = val("cover").and_then(|p| os::image::load(p, 640).ok()) {
                    let tint = smooth_core::color::accent(&p.rgba());
                    st.cover = Some((Arc::new(p.clone()), Bitmap::new(p.w, p.h, p.bgra), tint));
                }
                st
            };
            return layers(&gfx, staged, icons, &dir, &names, scale);
        }
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            std::process::exit(2);
        };
        if let Some(What::Settings(p)) = list.first() {
            st.settings_group = Some(*p);
        }
        if name == "widget-printers" {
            st.printers.image = val("camera").and_then(|path| os::image::load(path, 1024).ok()).map(|p| Bitmap::new(p.w, p.h, p.bgra));
        }
        size_player(&mut st, &gfx.shared);
        let out = args.get(1).cloned().unwrap_or("out.png".into());
        // The first pass finds out which pictures are needed.
        for _ in 0..2 {
            gfx.shared.cut();
            let (w, h, px) = paint(&gfx, &st, &list, scale)?;
            let wanted: Vec<String> = st.wanted.borrow_mut().drain().collect();
            for k in wanted {
                let i = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                st.icons.borrow_mut().insert(k, i);
            }
            os::image::save_png(std::path::Path::new(&out), &Pixels { w, h, bgra: px })?;
        }
        for s in gfx.shared.cut() {
            eprintln!("does not fit: {s}");
        }
        Ok(())
    }
}

// Hover controls keep the width of the player before the pointer arrived.
fn size_player(st: &mut State, sh: &smooth_compose::painter::Shared) {
    if let Some(k) = st.keys.take() {
        let ctx = Ctx { apps: 0, monitor: k.monitor, w: 1920.0, h: 1080.0 };
        st.keys = Some(Keys { width: views::bar::size(st, sh, ctx, Island::Pill).0, ..k });
    }
}

/// Words made up for the picture.
fn sing(st: &mut State) {
    let words = ["Lamps along the harbour", "Swaying in the rain", "", "Somebody is humming", "Waiting for a train", "All the windows glowing", "Someone waves goodbye"];
    st.lyrics = Some(words.iter().enumerate().map(|(i, w)| smooth_core::lyrics::Line { at: 70.0 + 6.0 * i as f64, text: w.to_string() }).collect());
    st.cfg.bar.lyrics = true;
    if let Some(t) = &mut st.track {
        t.position = 89.0;
    }
}
/// What a timer says at its end.
fn over(st: &State) -> Toast {
    let note = os::notify::Note { app: smooth_core::APP.into(), aumid: String::new(), title: tr("Time is up").into(), body: smooth_core::i18n::exact(600), ..st.notes[0].clone() };
    Toast { note, until: Instant::now() + Duration::from_secs(60), to: To::Timer(false) }
}

fn pick(st: &mut State, name: &str) -> Option<Vec<What>> {
    let page = |s: &str| Page::all().find(|p| format!("{p:?}").to_lowercase() == s);
    let island = |s: &str| Island::ALL.iter().copied().find(|i| format!("{i:?}").to_lowercase() == s);
    Some(vec![match name {
        "bar" => return Some(vec![]),
        "bar-manual" => {
            use Island::*;
            st.cfg.bar.free_layout = true;
            st.cfg.bar.order = vec![Cpu, Memory, Pill, Apps, Status, ShowDesktop];
            st.cfg.bar.positions = [(Cpu, 0.02), (Memory, 0.10), (Pill, 0.24), (Status, 0.94), (ShowDesktop, 1.0)].into();
            return Some(vec![]);
        }
        "news" => {
            st.update.release = Some(crate::update::bundled());
            st.local_preview();
            What::Update
        }
        "pill-update-offer" => {
            st.code = None;
            st.update = new_version(true);
            What::Island(Island::Pill)
        }
        "pill-updating" => {
            st.update.stage = Stage::Fetching(0.46);
            What::Island(Island::Pill)
        }
        "widget-batteries" | "bar-batteries" | "status-low" => {
            use os::net::{Accessory, DeviceKind::*};
            st.net.batteries = [("MX Master 3S", Mouse, 7), ("MX Keys", Keys, 12), ("WH-1000XM5", Audio, 15), ("PRO X3 SUPERSTRIKE", Mouse, 72), ("Xbox", Controller, 100)]
                .into_iter()
                .map(|(name, kind, level)| Accessory { name: name.into(), kind, level, coarse: kind == Controller })
                .collect();
            if name == "status-low" {
                st.cfg.bar.order.retain(|i| *i != Island::Batteries);
                What::Island(Island::Status)
            } else if name == "widget-batteries" {
                st.cfg.bar.order.push(Island::Batteries);
                What::Widget(Island::Batteries)
            } else {
                What::Island(Island::Batteries)
            }
        }
        "settings-downloads" => {
            st.cfg.alerts.downloads = true;
            st.cfg.alerts.chromium_downloads = true;
            st.cfg.alerts.firefox_downloads = true;
            What::Settings(Page::Downloads)
        }
        "settings-strict" => {
            st.autostart = true;
            st.cfg.general.strict_taskbar = true;
            What::Settings(Page::General)
        }
        "settings-find" => {
            st.drafts.insert(Field::SettingsSearch, TextBox::new(tr("Blur")));
            What::Settings(Page::General)
        }
        name if name.starts_with("pill-cycle-") => {
            let steps = name.strip_prefix("pill-cycle-")?.parse::<u8>().ok()?;
            let track = st.track.take();
            pick(st, "pill-timer")?;
            pick(st, "pill-download")?;
            pick(st, "widget-printers")?;
            st.track = track;
            st.cycle_pill(-i32::from(steps));
            What::Island(Island::Pill)
        }
        "apps-chat" | "pill-chat" => {
            st.tasks.truncate(2);
            st.notes.clear();
            let rustcord = format!(r"{}\Programs\RustCord\rustcord.exe", std::env::var("LOCALAPPDATA").unwrap_or_default());
            for (app, id, count) in [("Discord", "com.squirrel.Discord.Discord", 3), ("RustCord", rustcord.as_str(), 1)] {
                st.tasks.push(Task { id: id.into(), pinned: true, windows: vec![] });
                for body in ["See you at six!", "Are you joining?", "Game night today"].iter().take(count) {
                    st.notes.push(os::notify::Note {
                        id: st.notes.len() as u32 + 1,
                        app: app.into(),
                        aumid: id.into(),
                        title: "Alex".into(),
                        body: (*body).into(),
                        at: st.now,
                        face: None,
                        click: None,
                    });
                }
            }
            st.chat_badges.sync(&[], &st.notes, &mut vec![]);
            if name == "pill-chat" {
                return pick(st, "pill-toast");
            }
            What::Island(Island::Apps)
        }
        "apps-games" | "apps-defused" | "apps-exploded" => {
            st.tasks.truncate(3);
            st.cfg.bar.folders = vec![vec![st.tasks[1].id.clone(), st.tasks[2].id.clone()]];
            st.native.insert(1, os::tray::Progress { percent: 62, pace: os::tray::Pace::Going });
            st.league = Some(121);
            st.game_status = os::web::league::Match { respawn: 10, score: Some([8, 3]) };
            st.cs2 = Some(122);
            use os::web::cs2::{Bomb, Score, Status, Team};
            let bomb = match name {
                "apps-defused" => Some(Bomb::Defused),
                "apps-exploded" => Some(Bomb::Exploded),
                _ => None,
            };
            let life = if bomb.is_some() { os::web::cs2::Life::BetweenRounds } else { os::web::cs2::Life::Returned(Instant::now() + Duration::from_secs(4)) };
            st.cs2_status = Status::Match(Score { ct: 8, t: 5, life, team: Some(Team::Ct), round: Some(14), bomb });
            for (id, h) in [("Discord.exe", 120), ("League of Legends.exe", 121), ("CS2.exe", 122)] {
                st.tasks.push(Task { id: id.into(), windows: vec![h], pinned: false });
                st.owner.insert(h, id.into());
                st.wins.push(os::wins::Win { hwnd: h, title: if h == 120 { "(12) Discord" } else { id }.into(), aumid: String::new(), exe: id.into(), pid: 1, minimized: true, monitor: 1 });
            }
            st.in_use.microphone.push("Discord.exe".into());
            What::Island(Island::Apps)
        }
        "settings-assistant" | "settings-ha-login" | "settings-ha-entities" => {
            let url = "https://home.example.org".to_owned();
            st.ha.servers.push(("Home".into(), url.clone()));
            st.ha.chosen = name != "settings-assistant";
            if st.ha.chosen {
                st.drafts.insert(Field::HaUrl, TextBox::new(&url));
            }
            if name == "settings-ha-entities" {
                use os::web::assistant::{Entity, Session};
                st.ha.session = Some(Session::new(smooth_core::config::Assistant { url, entities: vec!["sensor.office".into(), "sensor.hall".into()], token: Vec::new() }));
                st.ha.entities = [("sensor.office", "Office", "21.4 °C"), ("sensor.hall", "Hallway", "46 %"), ("sensor.power", "Studio", "105 W"), ("sensor.terrace", "Terrace", "14.2 °C")]
                    .into_iter()
                    .map(|(id, name, value)| Entity { id: id.into(), name: name.into(), value: value.into(), light: None })
                    .collect();
            }
            What::Settings(Page::Assistant)
        }
        "widget-assistant" => {
            use os::web::assistant::{Entity, Light};
            st.assistant = Some(
                [("Office", true, true), ("Reading light", false, true), ("Living room", true, false), ("Hallway", false, false)]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, on, dimmable))| Entity {
                        id: format!("light.lamp{i}"),
                        name: name.into(),
                        value: if on { "on" } else { "off" }.into(),
                        light: Some(Light { on, dimmable, percent: (on && dimmable).then_some(65) }),
                    })
                    .collect(),
            );
            What::Widget(Island::Assistant)
        }
        "apps-downloads" => {
            pick(st, "pill-multi")?;
            st.downloads.last_mut()?.source = "Firefox";
            st.tasks.retain(|t| matches!(t.id.as_str(), "Microsoft.Windows.Explorer" | "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
            st.tasks.push(Task { id: r"C:\Program Files\Mozilla Firefox\firefox.exe".into(), windows: vec![], pinned: true });
            st.tasks.push(Task { id: "steam.exe".into(), windows: vec![123], pinned: false });
            st.cfg.bar.icons.insert("steam.exe".into(), "launcher:Steam".into());
            What::Island(Island::Apps)
        }
        "home-downloads" | "home-progress" | "pill-multi" | "pill-multi-next" => {
            pick(st, "pill-download")?;
            st.timer = Some(Timer { total: 60, ends: Instant::now() + Duration::from_secs(60), paused: None, focus: false });
            st.tab = Tab::Downloads;
            st.pill_choice = Some((smooth_core::config::Activity::Downloads, 0));
            st.downloads.push(os::downloads::Download {
                source: "Firefox",
                name: "Blender.zip".into(),
                percent: Some(43.),
                estimated: false,
                bytes: Some((43 << 20, 100 << 20)),
                speed: Some(2 << 20),
                phase: Default::default(),
                eta: Some(29),
            });
            if name == "home-progress" {
                st.downloads.pop();
                st.native.insert(1, os::tray::Progress { percent: 62, pace: os::tray::Pace::Going });
                What::Home
            } else if name == "home-downloads" {
                What::Home
            } else {
                st.timer = None;
                st.track = None;
                if name == "pill-multi-next" {
                    st.cycle_pill(-1);
                }
                What::Island(Island::Pill)
            }
        }
        "settings-calendars" | "settings-discovery" => {
            use smooth_core::config::{CalDav, CalendarSettings};
            let account = |name: &str| CalDav {
                color: Some(match name {
                    "Studio" => 0x2dd4bf,
                    "Travel" => 0xfb923c,
                    _ => 0xa78bfa,
                }),
                name: name.into(),
                url: format!("https://example.org/dav/{name}/"),
                user: "ada@example.org".into(),
                sealed: String::new(),
            };
            st.cfg.feeds.calendars.push("https://example.org/home.ics".into());
            st.cfg.feeds.caldav.push(account("Studio"));
            st.update_calendars();
            st.calendars[0].data.name = "Family".into();
            st.cfg.feeds.calendar_settings.insert(st.calendars[0].key.clone(), CalendarSettings { color: Some(0xf472b6), visible: false, minutes: 60 });
            for cal in &mut st.calendars {
                cal.checked = Some(Instant::now());
                cal.data.synced = Some(st.now - 240);
            }
            st.calendars[0].data.error = Some(CalendarError::Network);
            if name == "settings-discovery" {
                st.discovery = Discovery::Finished(Ok(vec![account("Studio"), account("Travel"), account("Meetings")]));
            }
            What::Settings(Page::Calendars)
        }
        "settings-calendar-add" => What::Settings(Page::Calendars),
        "settings-index" => {
            st.cfg.search.builtin_index = true;
            st.index.count = 126408;
            What::Settings(Page::Search)
        }
        "event" => What::Event(Rc::new(st.events[0].clone()), DayView::Calendar, false),
        "events" | "busy-day" => {
            for (name, hour) in [("Breakfast", 8), ("Planning", 11), ("Team lunch", 13)] {
                st.own.push(OwnEvent { title: name.into(), start: st.day.at(hour * 60) });
            }
            if name == "events" {
                What::Events(DayView::Calendar)
            } else {
                What::Home
            }
        }
        "calendar" => What::Calendar,
        "home" => What::Home,
        "month" => {
            st.month = true;
            st.tab = Tab::Todo;
            What::Home
        }
        "notes" => {
            st.tab = Tab::Notes;
            What::Home
        }
        "start" => What::Start,
        "search" => {
            st.drafts.insert(Field::Search, TextBox::new("no"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "no");
            What::Start
        }
        "code" => What::Code,
        "update" | "updating" | "updated" | "stuck" => {
            st.update = new_version(name != "updated");
            match name {
                "updating" => st.update.stage = Stage::Fetching(0.46),
                "stuck" => st.update.stage = Stage::Failed(tr("What arrived is not what was published").into()),
                _ => {}
            }
            What::Update
        }
        "clips" | "clips-pictures" | "clips-search" | "clips-empty" | "shot" | "pill-shot" => {
            copy(st);
            if name.ends_with("pictures") {
                st.sort = Sort::Pictures;
            }
            if name.ends_with("search") {
                st.drafts.insert(Field::Clips, TextBox::new("the"));
            }
            if name.ends_with("empty") {
                st.stash = Default::default();
            }
            st.field = Some(Field::Clips);
            st.clips = st.stash.find(st.draft(Field::Clips), st.sort);
            st.selected = st.newest();
            if name.ends_with("picture") {
                st.selected = st.clips.iter().position(|c| st.stash.get(*c).is_some_and(|i| i.shot())).unwrap_or(0);
            }
            st.reads = Some(true);
            match name {
                "shot" => What::Shot,
                "pill-shot" => {
                    (st.track, st.code) = (None, None);
                    What::Island(Island::Pill)
                }
                _ => What::Clips,
            }
        }
        "about" => {
            st.update = new_version(true);
            What::Settings(Page::About)
        }
        "newer" => {
            st.update = new_version(true);
            What::Home
        }
        "switcher" => What::Switcher,
        "windows" => What::Windows("Notes".into()),
        "media-preview" | "media-paused" => {
            let id = "MSEdge";
            st.players.clear();
            st.players.push(os::media::Player { key: 1, app: id.into(), playing: name == "media-preview", can_play_pause: true, can_prev: true, can_next: true });
            st.owner.insert(401, id.into());
            st.wins.push(os::wins::Win { hwnd: 401, title: "Northern Lights – The Quiet Hours".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: true, monitor: 1 });
            What::Windows(id.into())
        }
        "carried" => What::Carried(61),
        "quick" => What::Quick(Quick::Main),
        "tray-quick" | "tray-pins" | "tray-bar" => {
            for (id, label) in [
                ("Microsoft.Windows.Explorer", "Explorer"),
                (r"C:\Windows\System32\notepad.exe", "Notepad"),
                (r"C:\Windows\System32\Taskmgr.exe", "Task Manager"),
                ("MSEdge", "Microsoft Edge"),
                (r"C:\Windows\System32\SnippingTool.exe", "Snipping Tool"),
                (r"C:\Windows\System32\mstsc.exe", "Remote Desktop"),
            ] {
                let Some(p) = crate::icons::load(id, None) else { continue };
                let i = st.tray.len();
                st.icons.borrow_mut().insert(format!("tray:{i}"), Some(Bitmap::new(p.w, p.h, p.bgra.clone())));
                let mut icon = os::tray::Icon::default();
                icon.tip = label.into();
                icon.pin_key = id.into();
                icon.image = Some(Arc::new(p));
                st.tray.push(icon);
                if matches!(i, 0 | 2 | 3) {
                    st.cfg.bar.toggle_tray_pin(id);
                }
            }
            match name {
                "tray-bar" => {
                    st.cfg.bar.order.retain(|i| !matches!(i, Island::Wallpaper | Island::Github | Island::Ai));
                    st.tasks.retain(|t| matches!(t.id.as_str(), "Microsoft.Windows.Explorer" | "MSEdge" | "Notes"));
                    st.code = None;
                    return Some(vec![]);
                }
                "tray-quick" => What::Quick(Quick::Main),
                _ => What::Quick(Quick::Tray),
            }
        }
        "wifi" | "wifi-refreshing" => {
            st.net.scanning = name == "wifi-refreshing";
            What::Quick(Quick::Wifi)
        }
        "bluetooth" => What::Quick(Quick::Bluetooth),
        "bluetooth-asked" => {
            st.net.asked = [(1, false, false), (2, true, false), (3, true, true)].map(|(n, connect, failed)| os::net::Asked { device: windows::core::GUID::from_u128(n), connect, failed }).into();
            What::Quick(Quick::Bluetooth)
        }
        "mixer" | "mixer-empty" => {
            st.mixer = true;
            if name == "mixer-empty" {
                st.sound.sessions.clear();
            }
            What::Quick(Quick::Main)
        }
        "sound" => What::Quick(Quick::Sound),
        "lyrics" => {
            sing(st);
            st.tab = Tab::Lyrics;
            What::Home
        }
        "power" => What::Quick(Quick::Power),
        "widget-network-live" | "widget-network-setup" => {
            st.rate_mode = true;
            st.cfg.bar.network_reader = name == "widget-network-live";
            st.rates = Some(
                [("Steam", 1092918, 44802), ("Firefox", 129413, 19110), ("Spotify", 94631, 1581), ("Discord", 21299, 12348), ("OneDrive", 810, 3288)]
                    .map(|(name, down, up)| os::stats::traffic::Rate { name: name.into(), down, up })
                    .into(),
            );
            What::Widget(Island::Network)
        }
        "weather" | "weather-day" => {
            st.forecast = if name == "weather" { 0 } else { 2 };
            What::Weather
        }
        "menu" => What::Menu(Menu::App("Notes".into())),
        "menu-system" => What::Menu(Menu::System),
        "menu-start" => What::Menu(Menu::StartApp("Notes".into())),
        "menu-players" => What::Menu(Menu::Players),
        "menu-printers" => What::Menu(Menu::PrinterProtocol),
        "settings-bambu" | "bar-printers" | "widget-printers" | "settings-printers" | "printer-error" | "printer-home" | "printer-confirm" => {
            use os::web::printer::{Heat, Phase, Report};
            let heat = |actual, target| Heat { actual: Some(actual), target: Some(target) };
            st.cfg.bar.printers = vec![
                smooth_core::config::Printer { name: "K1 Max".into(), url: "http://printer.local:7125".into(), ..Default::default() },
                smooth_core::config::Printer { name: "MK4".into(), url: "http://octopi.local".into(), protocol: smooth_core::config::PrinterProtocol::Octoprint, ..Default::default() },
                smooth_core::config::Printer { name: "Voron 2.4".into(), url: "http://voron.local".into(), ..Default::default() },
            ];
            st.cfg.bar.order.retain(|i| *i != Island::Github);
            st.cfg.bar.order.insert(1, Island::Printers);
            st.printers.reports.insert(
                0,
                Report {
                    model: Default::default(),
                    phase: Phase::Printing,
                    detail: "spool_holder.gcode".into(),
                    progress: Some(0.58),
                    remaining: Some(2250),
                    heat: [heat(218., 220.), heat(60., 60.), heat(36.4, 0.)],
                    can_home: false,
                },
            );
            st.printers.reports.insert(
                1,
                Report {
                    model: Default::default(),
                    phase: Phase::Fault,
                    detail: "Heater extruder not heating at expected rate".into(),
                    progress: None,
                    remaining: None,
                    heat: [heat(41., 0.), heat(33., 0.), Heat::default()],
                    can_home: false,
                },
            );
            st.printers.reports.insert(
                2,
                Report { model: Default::default(), phase: Phase::Idle, detail: String::new(), progress: None, remaining: None, heat: [heat(24., 0.), heat(23., 0.), heat(22.8, 0.)], can_home: true },
            );
            let model = &mut st.printers.reports.get_mut(&0)?.model;
            model.layer = Some(116);
            model.total = Some(200);
            st.printers.temperatures.insert(
                0,
                (0..60)
                    .map(|i| {
                        let t = i as f64;
                        [Some((26. + t * 9.).min(218. + 3. * t.sin())), Some((20. + t * 1.1).min(60.))]
                    })
                    .collect(),
            );
            if name == "settings-bambu" {
                st.printers.protocol = smooth_core::config::PrinterProtocol::Bambu;
                What::Settings(Page::Printers)
            } else if name == "settings-printers" {
                What::Settings(Page::Printers)
            } else {
                if name == "bar-printers" {
                    st.printers.selected = 2;
                    return Some(vec![]);
                }
                st.printers.selected = match name {
                    "printer-error" => 1,
                    "printer-home" | "printer-confirm" => 2,
                    _ => 0,
                };
                st.printers.confirm = name == "printer-confirm";
                What::Widget(Island::Printers)
            }
        }
        "bar-cpu-compact" => {
            st.cfg.bar.gpu = true;
            st.cfg.bar.cpu_chart = false;
            return Some(vec![]);
        }
        "settings-cpu" | "settings-pawnio" | "settings-pawnio-ready" => {
            st.cfg.bar.pawnio = name != "settings-cpu";
            crate::win::SENSOR.set(usize::from(name == "settings-pawnio-ready"));
            st.island_options = Some(Island::Cpu);
            What::Settings(Page::Bar)
        }
        "widget-cpu-gpu" | "bar-gpu" | "widget-network-hover" => {
            st.cfg.bar.gpu = true;
            if name == "bar-gpu" {
                return Some(vec![]);
            }
            st.history_cursor = Some(21);
            What::Widget(if name == "widget-network-hover" { Island::Network } else { Island::Cpu })
        }
        "widget-cpu-missing" => {
            st.stats.temperature = None;
            for s in &mut st.history {
                s.temperature = None;
            }
            What::Widget(Island::Cpu)
        }
        "menu-language" => What::Menu(Menu::Language),
        "menu-screens" => What::Menu(Menu::Screens),
        "menu-uninstall" => What::Menu(Menu::Uninstall("Notes".into())),
        "note-over" => {
            st.toast = Some(over(st));
            What::Island(Island::Pill)
        }
        "tip" => What::Tip("Visual Studio Code".into()),
        "welcome0" => What::Welcome(0),
        "welcome1" => What::Welcome(1),
        "welcome2" => What::Welcome(2),
        _ => match name.split_once('-') {
            Some(("settings", p)) => {
                // `settings-bar-screen`: for one screen alone.
                let one = p.strip_suffix("-screen");
                st.only = one.map(|_| st.displays[1].key.clone());
                What::Settings(page(one.unwrap_or(p))?)
            }
            Some(("widget", i)) => What::Widget(island(i)?),
            Some(("pill", mode)) => {
                if !mode.starts_with("music") {
                    st.track = None;
                }
                let soon = Instant::now() + Duration::from_secs(60);
                match mode {
                    "drop" => {
                        st.cfg.bar.notch = true;
                        st.notch_open = None;
                    }
                    "over" => st.toast = Some(over(st)),
                    "codex" => {
                        let note = os::notify::Note { title: "Codex CLI".into(), body: tr("Waiting for your permission").into(), ..over(st).note };
                        st.toast = Some(Toast { note, until: soon, to: To::Window(0, 0) });
                    }
                    "soon" => {
                        let note = os::notify::Note { title: "Design review".into(), body: format!("{}  Small room", st.clock(990)), ..over(st).note };
                        st.toast = Some(Toast { note, until: soon, to: To::Event(Some("https://meet.jit.si/a".into())) });
                    }
                    "download" | "download-epic" | "download-done" | "download-failed" => {
                        let epic = mode == "download-epic";
                        let source = if epic { "Epic Games" } else { "Steam" };
                        if matches!(mode, "download-done" | "download-failed") {
                            let failed = mode == "download-failed";
                            let mut note = st.notes[0].clone();
                            note.title = if failed { tr("Download failed") } else { tr("Download finished") }.into();
                            note.body = "Steam · Counter-Strike 2".into();
                            st.toast = Some(Toast { note, until: soon, to: To::Download { source, failed } });
                        } else {
                            st.downloads.push(os::downloads::Download {
                                source,
                                name: if epic { "Unreal Engine" } else { "Counter-Strike 2" }.into(),
                                percent: Some(if epic { 37. } else { 68.32 }),
                                estimated: !epic,
                                bytes: Some((48 << 30, 70 << 30)),
                                speed: Some(if epic { 5_706_000 } else { 205_000 }),
                                phase: Default::default(),
                                eta: Some(if epic { 4140 } else { 115233 }),
                            });
                        }
                    }
                    "print" | "print-failed" => {
                        let failed = mode == "print-failed";
                        let note = os::notify::Note {
                            id: 0,
                            app: smooth_core::APP.into(),
                            aumid: String::new(),
                            title: if failed { tr("Print failed") } else { tr("Print finished") }.into(),
                            body: if failed { "K1 Max · Heater error" } else { "K1 Max · spool_holder.gcode" }.into(),
                            at: st.now,
                            face: None,
                            click: None,
                        };
                        st.toast = Some(Toast { note, until: soon, to: To::Printer { index: 0, failed } });
                    }
                    "cs2" => {
                        st.game_monitor = Some(1);
                        let note = os::notify::Note {
                            id: 0,
                            app: smooth_core::APP.into(),
                            aumid: String::new(),
                            title: "Counter-Strike 2".into(),
                            body: tr("Next round").into(),
                            at: 0,
                            face: None,
                            click: None,
                        };
                        st.toast = Some(Toast { note, until: soon, to: To::Window(122, 1) });
                    }
                    "toast" => st.toast = st.notes.first().map(|n| Toast { note: n.clone(), until: soon, to: To::Sender }),
                    "agent" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Question)]),
                    "agents" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Working), agent("Release notes", Phase::Working)]),
                    "code" => {}
                    "music-line" => st.cfg.bar.progress = true,
                    "music-lyrics" => sing(st),
                    "music-keys" => st.keys = Some(Keys { monitor: 1, width: 0.0, hold: false }),
                    "music-long" => {
                        st.track.as_mut()?.title = "Northern Lights over the Old Harbour".into();
                        st.keys = Some(Keys { monitor: 1, width: 0.0, hold: false });
                    }
                    "music-short" => {
                        st.events.clear();
                        st.own.clear();
                        st.agents = None;
                        let t = st.track.as_mut()?;
                        (t.title, t.artist, t.playing, t.can_prev) = ("Lights".into(), "Quiet".into(), false, false);
                        st.keys = Some(Keys { monitor: 1, width: 0.0, hold: true });
                    }
                    "index" | "index-first" => {
                        st.index.scanning = true;
                        st.index.count = 126408;
                        if mode == "index" {
                            st.index.previous = 200000;
                        }
                    }
                    "app-volume" => {
                        st.volume_until = Some(soon);
                        st.app_volume = Some(("Spotify".into(), Some(0.42)));
                    }
                    "volume" => st.volume_until = Some(soon),
                    "stopwatch" => st.timer = Some(Timer::up(Duration::from_secs(754))),
                    "timer" => st.timer = Some(Timer { total: 1500, ends: Instant::now() + Duration::from_secs(1112), paused: None, focus: true }),
                    _ => {}
                }
                st.cfg.alerts.agents = Agents::All;
                if mode != "code" {
                    st.code = None;
                }
                if mode == "call" {
                    (st.events[0].start, st.events[0].link) = (st.now + 240, Some("https://meet.jit.si/a".into()));
                }
                if mode == "next" {
                    st.events[0].start = st.now + 720;
                }
                What::Island(Island::Pill)
            }
            _ => return None,
        },
    }])
}

/// Somebody has been copying for a while; the pictures are the ones Windows comes with.
fn copy(st: &mut State) {
    let utc = os::util::now();
    let mut put = |k, ago, p| {
        st.stash.push(k, utc - ago, p);
    };
    let mut at = 86400 * 3;
    for (i, name) in [
        "Screen\\img105",
        "Wallpaper\\ThemeB\\img25",
        "Wallpaper\\ThemeC\\img30",
        "Screen\\img104",
        "Wallpaper\\ThemeD\\img33",
        "Wallpaper\\ThemeA\\img21",
        "Wallpaper\\Windows\\img19",
        "Screen\\img101",
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("C:\\Windows\\Web\\{name}.jpg");
        if let Ok(Pixels { w, h, .. }) = os::image::load(&path, 4096) {
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            put(StashKind::Image(path), at, Some(Picture { w, h, bytes, shot: i % 2 == 1 }));
            at /= 3;
        }
    }
    put(StashKind::Text("#2f7cf6".into()), 400, None);
    put(
        StashKind::Text("The harbour office opens at eight. Bring the blue folder and both sets of keys, and ask for the tide table at the desk.\n\nThe boat leaves from the second pier.".into()),
        200,
        None,
    );
    put(StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), r"C:\Windows\win.ini".into()]), 120, None);
    put(StashKind::Text("https://www.rust-lang.org/learn".into()), 50, None);
    if let Some(i) = st.stash.items.iter().find(|i| i.shot()) {
        st.shot = Some(Shot { id: i.id, until: Instant::now() + Duration::from_secs(60), away: false });
    }
}

/// The parts of views, each in a file of its own and without the glass, for putting them together elsewhere.
/// `layers.json` says where everything goes. A view can have a value: `pill-volume:0.4`, `search:timer 10`.
fn layers(gfx: &Rc<Gfx>, demo: impl Fn() -> State, mut icons: std::collections::HashMap<String, Option<Rc<Bitmap>>>, dir: &std::path::Path, names: &[&String], scale: f32) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let sh = &gfx.shared;
    let four = |r: Rect| serde_json::json!([r.x, r.y, r.w, r.h]);
    let hex = |c: Color| serde_json::json!([c.r, c.g, c.b, c.a]);
    let mut all = serde_json::Map::new();
    for (n, full) in names.iter().enumerate() {
        let (name, value) = full.split_once(':').unwrap_or((full, ""));
        let mut st = demo();
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            continue;
        };
        size_player(&mut st, sh);
        let number = value.parse::<f32>().ok();
        match (name, number) {
            ("pill-volume", Some(v)) => st.sound.volume = v,
            ("pill-timer", Some(v)) => st.timer = Some(Timer { total: 600, ends: Instant::now(), paused: None, focus: false }).map(|t| Timer { ends: t.ends + Duration::from_secs_f32(v), ..t }),
            ("switcher", Some(v)) => {
                st.selected = v as usize;
                st.switch.truncate(6);
            }
            ("search", _) if !value.is_empty() => {
                st.drafts.insert(Field::Search, TextBox::new(value));
                st.results = crate::search::results(&st, value);
                st.selected = 0;
            }
            _ => {}
        }
        let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let whole = list.is_empty();
        let parts: Vec<(What, Rect)> = if whole {
            layout::islands(&st, sh, &mut ctx, None).into_iter().map(|(i, r)| (What::Island(i), r)).collect()
        } else {
            let s = views::size(&st, sh, ctx, &list[0]);
            vec![(list[0].clone(), rect(0.0, 0.0, s.0, s.1))]
        };
        for (what, r) in parts {
            let key = match &what {
                What::Island(i) if whole => format!("{full}/{}", format!("{i:?}").to_lowercase()),
                _ => full.to_string(),
            };
            let file = |k: &str| format!("{n}{}{k}.png", if whole { key.rsplit('/').next().unwrap_or("") } else { "" });
            let mut out = Out::default();
            // Twice: the first time finds out which pictures are needed.
            for _ in 0..2 {
                st.icons.borrow_mut().extend(icons.clone());
                let (w, h) = ((r.w * scale).ceil() as u32, (r.h * scale).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale, |p| {
                    p.inner(rect(0.0, 0.0, r.w, r.h), |p| {
                        let mut ui = Ui::new(p, &st, ctx);
                        views::draw(&mut ui, &what);
                        out = ui.out;
                    });
                    if let Some((a, h)) = out.body {
                        p.clip(a);
                        p.inner(rect(a.x, a.y, a.w, h), |p| views::body(&mut Ui::new(p, &st, ctx), &what));
                        p.unclip();
                    }
                })?;
                os::image::save_png(&dir.join(file("")), &Pixels { w, h, bgra })?;
                for k in st.wanted.borrow_mut().drain() {
                    icons.entry(k.clone()).or_insert_with(|| crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                }
            }
            let mut sprites = vec![];
            for (i, s) in out.sprites.iter().enumerate() {
                let (w, h) = ((s.r.w * scale * 1.5).ceil() as u32, (s.r.h * scale * 1.5).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale * 1.5, |p| draw_sprite(p, &st.pal, &s.draw, p.area()))?;
                let name = file(&format!("-{i}"));
                os::image::save_png(&dir.join(&name), &Pixels { w, h, bgra })?;
                sprites.push(serde_json::json!({ "key": s.key, "at": four(s.r), "file": name }));
            }
            let view = serde_json::json!({
                "file": file(""), "at": four(r), "radius": views::radius(&what, r.h), "sprites": sprites,
                "ring": out.ring.map(|(r, q)| serde_json::json!([r.x, r.y, r.w, r.h, q])),
                "wave": out.wave.map(|(r, c)| serde_json::json!({ "at": four(r), "colour": hex(c) })),
                "caret": out.caret.map(four),
                "windows": out.thumbs.iter().map(|(h, r)| serde_json::json!({ "id": h, "at": four(*r) })).collect::<Vec<_>>(),
                "spots": out.spots.iter().map(|s| serde_json::json!({ "name": s.label, "at": four(s.r) })).collect::<Vec<_>>(),
            });
            all.insert(key, view);
        }
        let p = &st.pal;
        all.insert("palette".into(), serde_json::json!({ "accent": hex(p.accent), "text": hex(p.text), "dim": hex(p.dim), "rim": hex(p.rim), "top": hex(p.tint.0), "bottom": hex(p.tint.1) }));
    }
    let _ = std::fs::write(dir.join("layers.json"), serde_json::Value::Object(all).to_string());
    Ok(())
}

fn new_version(newer: bool) -> Update {
    let own = Version::own();
    let item = |t: &str| Note::Item(t.into());
    let notes = vec![
        Note::Head("New".into()),
        item("Smooth updates itself: the pill tells when there is a new version, one click brings it."),
        item("Windows can be moved to another screen by dragging their preview."),
        Note::Head("Better".into()),
        item("Alt+Tab lays windows out wider than tall."),
        item("Notifications show the picture of whoever wrote."),
    ];
    let version = if newer { Version(own.0, own.1 + 1, 0) } else { own };
    let release = Release { preview: None, version, notes, url: String::new(), api: String::new(), size: 1, sum: String::new(), page: String::new() };
    Update { release: Some(release), looked: Some(Date::new(2026, 5, 14).at(16 * 60)), ..Default::default() }
}

fn agent(title: &str, phase: Phase) -> Agent {
    Agent { id: title.into(), title: title.into(), project: "Notes".into(), run: String::new(), phase }
}

fn glass(p: &mut Painter, st: &State, r: Rect, what: &What) {
    let radius = views::radius(what, r.h);
    let layers = if matches!(what, What::Settings(_) | What::Update) { 0 } else { 14 };
    for i in (1..=layers).rev() {
        let g = i as f32 * 1.6;
        p.fill(rect(r.x - g, r.y - g + 5.0, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, Color::BLACK.alpha(if st.pal.dark { 0.018 } else { 0.007 }));
    }
    if let Some(wall) = st.wallpaper.as_ref().filter(|_| st.cfg.look.glass_theme) {
        let shape = smooth_compose::Shape { rect: crate::surface::px(r, p.scale), radius: radius * p.scale };
        let b = smooth_compose::refraction::refract(wall, crate::surface::px(p.area(), p.scale), shape);
        p.image(&b, r, radius, 1.);
    }
    p.fill_gradient(r, radius, &[(0.0, st.pal.tint.0), (1.0, st.pal.tint.1)], false);
    p.stroke(r, radius, 1.0, st.pal.rim);
}

/// One view the way the compositor would show it.
pub fn view(p: &mut Painter, st: &State, ctx: Ctx, w: &What, r: Rect) -> Out {
    let mut out = Out::default();
    p.inner(r, |p| {
        let mut ui = Ui::new(p, st, ctx);
        views::draw(&mut ui, w);
        out = ui.out;
        if let Some((r, q)) = out.ring {
            p.stroke(r, q, 2.0, st.pal.accent);
        }
        for s in &out.sprites {
            draw_sprite(p, &st.pal, &s.draw, s.r);
        }
        if let Some((r, c)) = out.wave {
            for i in 0..5 {
                let h = r.h * [0.45, 0.8, 1.0, 0.6, 0.3][i];
                p.fill(rect(r.x + i as f32 * 5.6, r.cy() - h / 2.0, 3.4, h), 1.7, c);
            }
        }
        if let Some((r, t, s)) = &out.marquee {
            p.text(t, *r, *s);
        }
        if let Some((r, t, s)) = &out.verse {
            p.text(t, *r, *s);
        }
        if let Some(r) = out.caret {
            p.fill(r, 0.8, st.pal.accent);
        }
        for (_, r) in &out.thumbs {
            p.fill_gradient(*r, 9.0, &[(0.0, rgb(0x2b3350)), (1.0, rgb(0x10131f))], false);
        }
        if let Some((r, h)) = out.body {
            p.clip(r);
            let scroll = if matches!(w, What::Settings(Page::Bar)) && st.island_options.is_some() { 420.0 } else { st.setting_scroll.get().unwrap_or_default() };
            p.inner(rect(r.x, r.y - scroll, r.w, h), |p| {
                let mut ui = Ui::new(p, st, ctx);
                views::body(&mut ui, w);
                let o = ui.out;
                for s in &o.sprites {
                    draw_sprite(p, &st.pal, &s.draw, s.r);
                }
                if let Some((r, q)) = o.ring {
                    p.stroke(r, q, 2.0, st.pal.accent);
                }
                if let Some(c) = o.caret {
                    p.fill(c, 0.8, st.pal.accent);
                }
            });
            p.unclip();
        }
    });
    out
}
fn paint(gfx: &Rc<Gfx>, st: &State, list: &[What], scale: f32) -> Result<(u32, u32, Vec<u8>)> {
    let sh = &gfx.shared;
    let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    let (w, h) = match list.first() {
        None => (1920.0, 130.0),
        Some(x) => {
            let s = views::size(st, sh, ctx, x);
            (s.0 + 80.0, s.1 + 80.0)
        }
    };
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let px = gfx.offscreen(pw, ph, scale, |p| {
        match &st.wallpaper {
            Some(b) => p.image(b, p.area(), 0.0, 1.0),
            None => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x3a4a7a)), (1.0, rgb(0xb0688c))], true),
        }
        match list.first() {
            None => {
                let all = layout::islands(st, sh, &mut ctx, None);
                for (i, r) in all {
                    let r = r.offset(0.0, h - ctx.h);
                    let what = What::Island(i);
                    glass(p, st, r, &what);
                    view(p, st, ctx, &what, r);
                }
            }
            Some(x) => {
                let r = rect(40.0, 40.0, w - 80.0, h - 80.0);
                glass(p, st, r, x);
                view(p, st, ctx, x, r);
            }
        }
    })?;
    Ok((pw, ph, px))
}

/// A made-up day, so that every view has something to show.
fn demo(dark: bool, wall: Option<&str>, accent: Option<Color>) -> State {
    let mut cfg = Config::default();
    cfg.general.name = "Ada".into();
    cfg.bar.order = vec![Island::Wallpaper, Island::Github, Island::Cpu, Island::Memory, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::Disk, Island::ShowDesktop];
    cfg.weather.town = Some(Town { name: "Kraków".into(), region: "Małopolskie, Polska".into(), lat: 50.0, lon: 20.0 });
    cfg.feeds.github = "ada".into();
    cfg.bar.hidden_apps = vec!["Hidden".into()];
    let mut st = State::new(cfg, os::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None });
    let day = Date::new(2026, 5, 14);
    (st.now, st.day) = (day.at(16 * 60 + 29), day);
    st.user = "Ada Nowak".into();
    let picture = match wall {
        Some(f) => os::image::load(f, if accent.is_some() { 4096 } else { 480 }).ok(),
        None => None,
    };
    if let (None, Some(a)) = (&picture, accent) {
        st.accent = a;
        st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
    }
    if let Some(mut p) = picture {
        match accent {
            Some(a) => {
                st.accent = a;
                st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
            }
            None => {
                st.accent = smooth_core::color::accent(&p.rgba()).unwrap_or(st.accent);
                p.blur(9);
            }
        }
        st.wallpaper = Some(Bitmap::new(p.w, p.h, p.bgra));
    }
    st.pal = st.cfg.look.palette(dark, st.accent);
    let app = |id: &str, name: &str, t: &str| os::apps::App { id: id.into(), name: name.into(), target: t.into(), ..Default::default() };
    st.apps = vec![
        app("Microsoft.Windows.Explorer", "Explorer", ""),
        app("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", ""),
        app("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "Calculator", ""),
        app("Microsoft.Paint_8wekyb3d8bbwe!App", "Paint", ""),
        app("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", ""),
        app("MSEdge", "Microsoft Edge", ""),
        app("Notes", "Notes", ""),
        app("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", "Settings", ""),
    ];
    let notes = &mut st.apps[6];
    (notes.target, notes.remove) = (r"C:\Program Files\Notes\notes.exe".into(), Remove::Entry(Entry { name: "Notes".into(), ..Default::default() }));
    let ids: Vec<String> = st.apps.iter().map(|a| a.id.clone()).collect();
    st.taskbar_pins = ids[..5].to_vec();
    st.tasks = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Task { id: id.clone(), windows: if i % 2 == 0 { (0..1 + i as isize / 3).map(|k| (i * 10) as isize + k + 1).collect() } else { vec![] }, pinned: i < 5 })
        .collect();
    for t in &st.tasks {
        for w in &t.windows {
            st.owner.insert(*w, t.id.clone());
            let title = match w {
                1 => "Pictures",
                21 => "Calculator",
                41 => "cargo build",
                42 => "~/projects",
                61 => "Packing list",
                62 => "Recipes",
                _ => "Ideas for the garden",
            };
            st.wins.push(os::wins::Win { hwnd: *w, title: title.into(), aumid: t.id.clone(), exe: String::new(), pid: 1, minimized: w % 4 == 3, monitor: 1 });
        }
    }
    st.active = 21;
    st.attention.insert(61);
    st.switch = st.wins.iter().map(|w| w.hwnd).collect();
    st.selected = 1;
    let mut cover = vec![];
    for y in 0..96u32 {
        for x in 0..96u32 {
            let d = ((x as f32 - 60.0).hypot(y as f32 - 38.0) / 26.0).min(1.0);
            cover.extend_from_slice(&[(150.0 - 70.0 * d) as u8, (120.0 + 60.0 * (1.0 - d)) as u8, (240.0 - 60.0 * d - y as f32 * 0.6) as u8, 255]);
        }
    }
    let cover = Arc::new(Pixels { w: 96, h: 96, bgra: cover });
    let tint = smooth_core::color::accent(&cover.rgba());
    st.cover = Some((cover.clone(), Bitmap::new(96, 96, cover.bgra.clone()), tint));
    for (key, app) in [(1, "Spotify.exe"), (2, "vlc.exe"), (3, "MSEdge")] {
        st.players.push(os::media::Player { key, app: app.into(), playing: key == 1, can_play_pause: true, can_next: true, can_prev: true });
    }
    st.track = Some(os::media::Track {
        app: "Spotify.exe".into(),
        title: "Northern Lights".into(),
        artist: "The Quiet Hours".into(),
        cover: Some(cover),
        playing: true,
        position: 83.0,
        duration: 214.0,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        can_play_pause: true,
        picked: None,
    });
    let dev = |id: &str, name: &str, h| os::audio::Device { id: id.into(), name: name.into(), headphones: h };
    let ses = |exe: &str, volume, muted| os::audio::Session { exe: exe.into(), volume, muted, playing: true };
    st.sound = os::audio::Sound {
        volume: 0.62,
        muted: false,
        device: "a".into(),
        devices: vec![dev("a", "Headphones", true), dev("b", "Desk speakers", false)],
        sessions: vec![ses(r"C:\Windows\explorer.exe", 0.8, false), ses(r"C:\Windows\notepad.exe", 0.4, true), ses("", 0.5, false)],
    };
    let wifi = |s: &str, signal, secure, known, connected| os::net::Wifi { ssid: s.into(), signal, secure, known, connected, profile: String::new() };
    let bt = |n: u128, name: &str, connected, battery| os::net::Bluetooth { name: name.into(), connected, battery, id: windows::core::GUID::from_u128(n), audio: n < 4 };
    st.net = os::net::Net {
        batteries: vec![],
        online: true,
        name: "Lighthouse".into(),
        wireless: true,
        bars: 3,
        wifi: Some(true),
        scanning: false,
        bluetooth: Some(true),
        networks: vec![wifi("Lighthouse", 90, true, true, true), wifi("Harbour Guest", 70, false, false, false), wifi("Library", 40, true, false, false)],
        blocked: false,
        failed: Some("Harbour Guest".into()),
        devices: vec![bt(1, "Headphones", true, Some(80)), bt(4, "Mouse", true, None), bt(2, "Kitchen speaker", false, None), bt(3, "Car", false, None), bt(5, "Keyboard", false, None)],
        ..Default::default()
    };
    st.wifi_ask = Some("Library".into());
    st.battery = Some(os::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: Some(312) });
    st.screens = vec![os::power::Screen { monitor: 1, level: 0.7 }];
    st.displays = [(1, "DELL U2723QE"), (2, "LG ULTRAGEAR (1)"), (3, "LG ULTRAGEAR (2)")].map(|(monitor, name)| Display { monitor, key: name.into(), name: name.into() }).to_vec();
    st.bars = vec![1, 2, 3];
    st.mode = Some(os::power::Mode::Balanced);
    st.plans = vec![os::power::Plan { id: 1, name: "Balanced".into(), active: true }, os::power::Plan { id: 2, name: "High performance".into(), active: false }];
    const GB: u64 = 1 << 30;
    let disk = |letter, label: &str, free, total, busy| os::stats::Disk { letter, label: label.into(), free: free * GB, total: total * GB, busy };
    st.stats = os::stats::Stats {
        cpu: 0.41,
        at: st.now,
        temperature: Some(62.0),
        gpu: Some(29.0 / 100.0),
        gpu_temperature: Some(48.0),
        cpu_watts: Some(71.3),
        gpu_watts: Some(46.),
        mem_used: 27 * GB,
        mem_total: 32 * GB,
        disks: vec![disk('C', "", 296, 953, 0.23), disk('D', "Games", 120, 1862, 0.04)],
        down: 1.4e6,
        up: 9.2e4,
    };
    st.network_apps = Some([("Firefox", 54125166), ("Steam", 13289918), ("Spotify", 1946316), ("Discord", 212992), ("OneDrive", 12288)].map(|(name, n)| (name.to_owned(), n)).into());
    st.history = (0..HISTORY)
        .map(|i| {
            let t = i as f32;
            os::stats::Stats {
                at: st.now - ((HISTORY - 1 - i) as i64) * 2,
                cpu: 0.25 + 0.2 * (t * 0.35).sin().abs() + if i % 13 == 0 { 0.25 } else { 0.0 },
                gpu_temperature: Some(48.0 + 4.0 * (t * 0.18).cos()),
                cpu_watts: Some(71.3),
                gpu_watts: Some(46.),
                gpu: Some(0.19 + 0.11 * (t * 0.55).sin()),
                temperature: Some(62.0 + 5.0 * (t * 0.16).sin()),
                down: 6e5 + 5e5 * (i as f64 * 0.3).sin(),
                up: 1e5 + 8e4 * (i as f64 * 0.5).cos(),
                ..Default::default()
            }
        })
        .collect();
    st.top = [("explorer", 0.12, 900), ("notepad", 0.06, 420), ("regedit", 0.02, 300), ("write", 0.01, 210), ("hh", 0.01, 120), ("splwow64", 0.0, 80)]
        .iter()
        .map(|p| os::stats::Process { exe: format!(r"C:\Windows\{}.exe", p.0), cpu: p.1, memory: p.2 << 20 })
        .collect();
    let utc = os::util::now();
    let note = |id, app: &str, aumid: &str, title: &str, body: &str, ago| os::notify::Note {
        id,
        app: app.into(),
        aumid: aumid.into(),
        title: title.into(),
        body: body.into(),
        at: utc - ago,
        face: None,
        click: None,
    };
    st.notes = vec![
        note(1, "Mail", "MSEdge", "Olek Kowal", "Are we still on for tomorrow? I can bring the prints.", 240),
        note(2, "Calendar", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Design review", "Starts in 15 minutes in the small room", 3000),
    ];
    st.code = Some(Code { digits: "482913".into(), from: "Messages".into(), copied: false, until: Instant::now() + Duration::from_secs(60) });
    for (t, k) in [
        (500, StashKind::Text("https://www.rust-lang.org/learn".into())),
        (90, StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), "b".into()])),
        (40, StashKind::Text("Meet at the north entrance, 13:00".into())),
        (5, StashKind::Code { code: "482913".into(), from: "Messages".into() }),
    ] {
        st.stash.push(k, utc - t, None);
    }
    st.stash.items[1].pinned = true;
    st.todos = [("Send the invoice", false), ("Water the plants", false), ("Book train tickets", true)].iter().map(|t| Todo { text: t.0.into(), done: t.1, day }).collect();
    let ev = |t: &str, place: &str, d: i64, m: i64, len: i64| Event {
        link: None,
        color: Some(match t {
            "Design review" | "Release day" => 0x2dd4bf,
            "Dinner with Ola" => 0xf472b6,
            _ => 0xfb923c,
        }),
        calendar: if t == "Design review" { "Studio".into() } else { "Family".into() },
        description: "Review the new calendar and agree on the final layout.\nBring the latest sketches and notes from the team.".into(),
        title: t.into(),
        place: place.into(),
        start: day.add(d).at(m),
        end: day.add(d).at(m + len),
        all_day: false,
    };
    st.events = vec![ev("Design review", "Small room", 0, 990, 45), ev("Dinner with Ola", "", 0, 1140, 90), ev("Dentist", "", 2, 600, 30), ev("Release day", "", 4, 540, 60)];
    st.own = vec![OwnEvent { title: "Call the bank".into(), start: day.at(17 * 60 + 30) }];
    st.weather = Some(Weather {
        temp: 17.0,
        feels: 15.4,
        wind: 14.0,
        humidity: 62.0,
        sky: Sky::Partly,
        day: true,
        at: (day, minutes(st.now)),
        air: Some([44.0, 63.0]),
        hours: (0..7 * 24)
            .map(|i| {
                let hour = (i % 24) as u8;
                let warm = 12.0 + i as f32 / 24.0 - 5.0 * ((hour as f32 - 3.0) / 24.0 * std::f32::consts::TAU).cos();
                Hour { date: day.add(i / 24), hour, temp: warm, sky: if i % 5 == 3 { Sky::Rain } else { Sky::Partly }, rain: i as f32 * 7.0 % 60.0, light: (5..21).contains(&hour) }
            })
            .collect(),
        days: (0..7)
            .map(|i| {
                let sky = [Sky::Partly, Sky::Rain, Sky::Clear][i as usize % 3];
                Day { date: day.add(i), low: 6.0 + i as f32, high: 15.0 + (i % 3) as f32 * 2.0, sky, rain: [20.0, 85.0, 0.0][i as usize % 3], uv: Some(5.6), sun: Some((312, 1228)) }
            })
            .collect(),
    });
    let win = |label: &str, used, left, length| Window { label: label.into(), used, resets_at: utc + left, length };
    let plan = |id: &str, name: &str, maker: &str, windows, ago| Plan { id: id.into(), name: name.into(), maker: maker.into(), windows, seen: utc - ago, spare: 0 };
    st.accounts = vec![
        plan("claude", "Claude", "Claude", vec![win("", 58.0, 7200, 18000), win("", 34.0, 4 * 86400, 7 * 86400)], 0),
        plan("codex", "Codex", "Codex", vec![win("", 81.0, 9000, 18000), win("", 61.0, 2 * 86400, 7 * 86400)], 4000),
    ];
    st.found = crate::jobs::Found { t3: Some(2), claude: true, ..Default::default() };
    st.github = (0..200).map(|i| (day.add(i - 199), [0, 2, 1, 3, 4, 0, 1][(i * i) as usize % 7], (i * i) as u32 % 7 * 2)).map(|(d, l, n)| (d, l, if l == 0 { 0 } else { n.max(1) })).collect();
    for d in 0..7 {
        for (i, a) in ids.iter().enumerate().take(5) {
            st.screen.add(day.add(-d), a, 900 * (5 - i as i64) + d * 700);
        }
    }
    st.recent = vec![("notepad.exe".into(), r"C:\Windows\notepad.exe".into()), ("win.ini".into(), r"C:\Windows\win.ini".into())];
    st.wallpapers = os::wallpaper::choices(12);
    st.towns = vec![];
    st
}
