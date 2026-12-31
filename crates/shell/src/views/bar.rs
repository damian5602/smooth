//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::Align;
use smooth_core::agents::Phase;
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Ai, Count, Detail, DiskShows, Island};
use smooth_core::date::{countdown, minutes, Date};
use smooth_core::feeds::Sky;
use smooth_core::i18n::{plural, span, tr, weekday_short};
use smooth_core::{rect, Rect};
use smooth_platform::media::Cmd;

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;
/// The sprite of the mark, among those of the apps.
const START: &str = "start:";
const TASK_VIEW: &str = "task-view:";
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out from left to right. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    x: f32,
    y: f32,
    h: f32,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(self.x, self.y, w, self.h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let w = self.sh.measure(s, size, weight, None).0.max(self.sh.measure(like, size, weight, None).0).ceil() + 1.0;
        self.add(w, |ui, r| ui.text(s, r, size, weight, col));
    }
    // Reserve room for 100% around the pair, never between the two readings.
    fn load_and_heat(&mut self, load: &str, heat: Option<f32>, color: Color) {
        let temp = temperature(heat);
        let load_w = self.sh.measure(load, 13.0, 600, None).0.ceil();
        let temp_w = self.sh.measure(&temp, 12.5, 500, None).0.ceil();
        let width = load_w.max(self.sh.measure(&percent(1.0), 13.0, 600, None).0.ceil()) + 4.0 + temp_w.max(self.sh.measure("88 °C", 12.5, 500, None).0.ceil());
        self.add(width, |ui, r| {
            let mut pair = r.center(load_w + 4.0 + temp_w, r.h);
            ui.text(load, pair.cut_left(load_w), 13.0, 600, ui.c.text);
            pair.cut_left(4.0);
            ui.text(&temp, pair, 12.5, 500, if heat.is_some() { color } else { ui.c.dim });
        });
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    if i == Island::Pill && st.notch_closed(ctx.monitor) {
        return (f32::from(st.cfg.bar.drop_width), f32::from(st.cfg.bar.drop_height));
    }
    let h = if i == Island::Pill { pill_height(st) } else { H };
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, y: 0., h };
    island(&mut f, st, ctx, i);
    (f.x.ceil(), h)
}
pub fn pill_height(st: &State) -> f32 {
    match st.pill() {
        Pill::Toast => 62.0,
        _ => PILL_H,
    }
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx, c, h) = (ui.st, ui.ctx, ui.c, ui.p.area().h);
    if i == Island::Pill && st.notch_closed(ctx.monitor) {
        let a = ui.p.area();
        if st.cfg.bar.drop_dot {
            let col = if st.pill() == Pill::Media { music_color(st) } else { c.accent };
            let (x, y) = (a.cx(), a.y + a.h * 0.54);
            let scale = (a.h / 15.).min(1.);
            for (r, opacity) in [(7., 0.12), (5., 0.22), (3.25, 1.)] {
                ui.p.circle(x, y, r * scale, col.alpha(opacity));
            }
            ui.p.circle(x - 0.8 * scale, y - scale, scale, c.text.alpha(0.85));
        }
        ui.spot(a, "Notch", a.h / 2., Act::RevealNotch).alt = Act::Open(What::Menu(Menu::Bar));
        return;
    }
    let sh = ui.p.shared();
    if let Some(whole) = whole(st, i) {
        let a = ui.p.area();
        let s = ui.spot(a, &whole.0, a.h / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(Menu::Bar));
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = match i {
            Island::Ai if st.cfg.ai.detail == Detail::Rings => Some(s.detail.clone()),
            Island::ShowDesktop => Some(s.label.clone()),
            Island::Batteries => Some(s.detail.clone()),
            _ => None,
        };
    }
    island(&mut Flow { ui: Some(ui), sh, c, x: 0.0, y: 0., h }, st, ctx, i);
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => {
            let mut label = format!("CPU {} · {}", percent(s.cpu), temperature(s.temperature));
            if st.cfg.bar.gpu {
                label.push_str(&format!(" · GPU {} · {}", gpu_load(s.gpu), temperature(s.gpu_temperature)));
            }
            label
        }
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {}", d.letter, tr("{} free").replace("{}", &bytes(d.free))),
            DiskShows::Activity => format!("{}: {}", d.letter, tr("{} active").replace("{}", &percent(d.busy))),
        }),
        Island::Batteries => battery_detail(st),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Ai => {
            let all: Vec<_> = on_bar(st).map(|(p, w)| format!("{} {}", p.name, percent(st.cfg.ai.shown(w.used / 100.0)))).collect();
            let what = if st.cfg.ai.count == Count::Left && !all.is_empty() { format!("{} ", tr("Left:")) } else { String::new() };
            what + &all.join(", ")
        }
        Island::Printers => st
            .cfg
            .bar
            .printers
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let progress = st.printers.reports.get(&i).and_then(|r| r.progress).map(percent).unwrap_or_default();
                format!("{} · {} {}", p.name, st.printers.label(i), progress)
            })
            .collect::<Vec<_>>()
            .join(", "),
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        _ => String::new(),
    }
}

fn unread(exe: &str, title: &str) -> Option<u32> {
    if crate::chat::client(exe).is_none() && !exe.rsplit(['\\', '/']).next()?.eq_ignore_ascii_case("telegram.exe") {
        return None;
    }
    let s = title.trim();
    let n = s.strip_prefix('(').and_then(|s| s.split_once(')')).map(|x| x.0).or_else(|| s.strip_suffix(')').and_then(|s| s.rsplit_once('(')).map(|x| x.1))?;
    n.trim_end_matches('+').parse().ok().filter(|n| *n > 0)
}

pub(super) fn task_count(st: &State, t: &smooth_core::tasks::Task) -> Option<u32> {
    let windows = || st.wins.iter().filter(|w| t.windows.contains(&w.hwnd));
    if let Some(n) = windows().filter_map(|w| unread(&w.exe, &w.title)).max() {
        return Some(n);
    }
    if st.chat_badges.is_empty() {
        return None;
    }
    let client = crate::chat::client(&t.id)
        .or_else(|| windows().find_map(|w| crate::chat::client(&w.exe)))
        .or_else(|| st.app(&t.id).and_then(|a| crate::chat::client(&a.target).or_else(|| crate::chat::client(&a.name))))?;
    st.chat_badges.count(client)
}

pub(super) fn task_ring(st: &State, t: &smooth_core::tasks::Task) -> Option<(Option<f32>, Color)> {
    use smooth_platform::tray::Pace;
    let native = t.windows.iter().filter_map(|h| st.native.get(h)).min_by_key(|p| p.percent);
    if let Some(p) = native {
        let col = match p.pace {
            Pace::Paused => st.pal.warn,
            Pace::Failed => st.pal.bad,
            _ => st.pal.accent,
        };
        return Some(((p.pace != Pace::Unknown).then_some(p.percent as f32 / 100.), col));
    }
    task_download(st, t).map(|d| (d.percent.map(|n| n as f32 / 100.), st.pal.accent))
}

pub(super) fn launcher_action(st: &State, source: &str) -> Act {
    st.wins.iter().find(|w| smooth_platform::downloads::launcher(&w.exe) == Some(source)).map_or(Act::Toggle(What::Home), |w| Act::Window(w.hwnd))
}

fn launcher_key<'a>(st: &'a State, source: &str) -> Option<&'a str> {
    // The visible Steam window often belongs to steamwebhelper.exe.
    if source == "Steam" {
        return Some("launcher:Steam");
    }
    st.wins
        .iter()
        .map(|w| w.exe.as_str())
        .chain(st.apps.iter().map(|a| a.target.as_str()))
        .chain(st.tasks.iter().map(|t| t.id.as_str()))
        .find(|p| smooth_platform::downloads::launcher(p) == Some(source))
        .or(match source {
            "Chrome" => Some("launcher:chrome.exe"),
            "Edge" => Some("launcher:msedge.exe"),
            "Firefox" => Some("launcher:firefox.exe"),
            "Brave" => Some("launcher:brave.exe"),
            _ => None,
        })
}

pub(super) fn launcher_icon(ui: &Ui, source: &str, r: Rect) {
    let st = ui.st;
    let key = launcher_key(st, source);
    if let Some(image) = key.and_then(|k| st.icon(k)) {
        ui.p.image_fit(&image, r, 1.);
    } else {
        letter(ui.p, &st.pal, source, r);
    }
}

pub(super) fn download_eta(d: &smooth_platform::downloads::Download) -> String {
    d.eta.map_or_else(|| "--:--".into(), |seconds| format!("≈ {}", countdown(seconds)))
}

pub(super) fn phase(d: &smooth_platform::downloads::Download) -> &'static str {
    use smooth_platform::downloads::Phase::*;
    match d.phase {
        Download => tr("Download"),
        Installing => tr("Installing"),
        Verifying => tr("Verifying"),
    }
}

pub(super) fn download_labels(d: &smooth_platform::downloads::Download) -> (&str, String, String) {
    let title = if d.name.is_empty() { d.source } else { &d.name };
    let mut detail = if d.name.is_empty() { tr("Download") } else { d.source }.to_string();
    if d.phase != smooth_platform::downloads::Phase::Download {
        detail.push_str(&format!(" · {}", phase(d)));
    } else {
        detail.push_str(&format!("  ·  {}", download_eta(d)));
    }
    let value = d.percent.map_or_else(
        || "…".into(),
        |n| {
            let mut number = if d.hundredths() && n > 0. && n < 100. { format!("{n:.2}") } else { n.to_string() };
            if smooth_core::i18n::decimal_comma() {
                number = number.replace('.', ",");
            }
            let label = smooth_core::i18n::percent(number);
            if d.estimated {
                format!("≈{label}")
            } else {
                label
            }
        },
    );
    (title, detail, value)
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::UpdateOffer(version) => (format!("Smooth {version} · {}", tr("See what is new")), Act::Open(What::Update)),
            Pill::Update => (tr("Fetching the new version").into(), Act::Open(What::Update)),
            Pill::Toast => {
                let t = st.toast.as_ref()?;
                (
                    format!("{}: {}. {}", t.note.app, t.note.title, t.note.body),
                    match &t.to {
                        To::Sender => Act::NoteOpen(t.note.id),
                        To::Window(h, pid) => Act::OpenNoticeWindow(*h, *pid),
                        To::Stats => Act::Open(What::Widget(Island::Cpu)),
                        To::Timer(_) => Act::Open(What::Home),
                        To::Event(_) => Act::Open(What::Calendar),
                        To::Thread(id) => Act::Agent(id.clone()),
                        To::Printer { index, .. } => Act::OpenPrinter(*index),
                        To::Download { source, .. } => launcher_action(st, source),
                        To::Update => Act::Open(What::Update),
                    },
                )
            }
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Print => (tr("3D printers").into(), Act::Toggle(What::Widget(Island::Printers))),
            Pill::Download => {
                let d = st.downloads.get(st.pill_download())?;
                let (title, detail, value) = download_labels(d);
                (format!("{} · {title} · {value} · {detail}", tr("Download")), Act::Toggle(What::Home))
            }
            Pill::Volume => {
                let label = match &st.app_volume {
                    Some((name, level)) => format!("{name} · {}", level.map_or_else(|| tr("Not available").into(), percent)),
                    None => format!("{} · {}", tr("Volume"), percent(if st.sound.muted { 0. } else { st.sound.volume })),
                };
                (label, Act::Toggle(What::Home))
            }
            Pill::Transfer(h, _) => (tr("File Explorer").into(), Act::Window(h)),
            Pill::Hint => (st.hint.as_ref().map(|h| format!("{} {}", h.what, h.how).trim().into())?, Act::Toggle(What::Home)),
            Pill::Shot => (tr("Screenshot").into(), Act::Open(What::Shot)),
            Pill::Code => (format!("{}: {}", tr("Copy"), st.code.as_ref()?.digits), Act::CopyCode),
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Home)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Printers => w("3D printers"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Batteries => w("Batteries"),
        Island::Ai => w("AI limits"),
        Island::Assistant => w("Home Assistant"),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::ShowDesktop => Some((super::settings::island_name(i).into(), Act::ShowDesktop)),
        Island::Status | Island::Apps | Island::Tray => None,
    }
}

/// The AI accounts on the bar, each with the limit that stands for it.
fn on_bar(st: &State) -> impl Iterator<Item = (&smooth_core::usage::Plan, smooth_core::usage::Window)> {
    let seats = smooth_core::usage::seats(&st.cfg.ai, &st.accounts);
    st.accounts.iter().zip(seats).filter(|x| x.1 == smooth_core::config::Seat::Bar).filter_map(|(p, _)| Some((p, p.main(st.cfg.ai.number, utc(st))?)))
}

pub fn percent(v: f32) -> String {
    smooth_core::i18n::percent((v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn temperature(c: Option<f32>) -> String {
    c.map_or_else(|| "— °C".into(), |v| format!("{v:.0} °C"))
}
pub fn gpu_load(gpu: Option<f32>) -> String {
    gpu.map_or_else(|| "—".into(), percent)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    let p = percent(ai.shown(used / 100.0));
    match ai.count {
        Count::Left => tr("{} left").replace("{}", &p),
        Count::Used => p,
    }
}
pub fn speed(v: f64) -> String {
    format!("{}{}", bytes(v as u64), tr("/s"))
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == smooth_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
// The platform orders devices by charge, lowest first.
fn low_devices(st: &State) -> &[smooth_platform::net::Accessory] {
    let devices = &st.net.batteries;
    &devices[..devices.partition_point(|d| d.low())]
}

fn battery_detail(st: &State) -> String {
    let low = low_devices(st);
    if low.is_empty() {
        return st.net.batteries.first().map_or_else(|| tr("No numbers yet").into(), |d| format!("{} · {}", d.name, device_level(d)));
    }
    low.iter().map(|d| format!("{} · {}", d.name, device_level(d))).collect::<Vec<_>>().join(", ")
}

fn battery_icons(f: &mut Flow, low: &[smooth_platform::net::Accessory]) {
    const MAX: usize = 4;
    for (i, d) in low.iter().take(MAX).enumerate() {
        if i > 0 {
            f.gap(5.);
        }
        f.icon(device_icon(d), 16., f.c.bad);
    }
    if low.len() > MAX {
        f.gap(4.);
        f.text(&format!("+{}", low.len() - MAX), 12., 600, f.c.bad);
    }
}

pub fn device_icon(d: &smooth_platform::net::Accessory) -> char {
    use smooth_platform::net::DeviceKind::*;
    match d.kind {
        Mouse => '\u{E962}',
        Keys => g::KEYBOARD,
        Audio => g::HEADPHONES,
        Controller => '\u{E7FC}',
        Phone => '\u{E8EA}',
        Other => g::BLUETOOTH,
    }
}
pub fn device_level(d: &smooth_platform::net::Accessory) -> String {
    if !d.coarse {
        return smooth_core::i18n::percent(d.level);
    }
    match d.level {
        0 => "○○○",
        15 => "●○○",
        50 => "●●○",
        _ => "●●●",
    }
    .to_owned()
}

pub fn battery_glyph(b: &smooth_platform::power::Battery) -> char {
    let i = (b.percent as usize + 5) / 10;
    if b.plugged {
        g::CHARGING[i.min(10)]
    } else {
        g::BATTERY[i.min(10)]
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let pins: Vec<_> = pinned_tray(st).collect();
    if pins.is_empty() {
        return;
    }
    let slots = ((ctx.w * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() {
        f.add(36.0, |ui, r| {
            let q = r.center(36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    f.gap(5.0);
}

pub const NAV: f32 = 48.;

pub fn navigation(ui: &mut Ui, w: &What, y: f32) {
    let (st, c, sh) = (ui.st, ui.c, ui.p.shared());
    let active = if *w == What::Quick(Quick::Power) && st.battery.is_none() { &What::Quick(Quick::Main) } else { w.bar_target() };
    let width = size(st, sh, ui.ctx, Island::Status).0;
    let x = ((ui.p.area().w - width) / 2.).floor();
    ui.p.fill(rect(x, y + 3., width, H + 2.), 21., c.well);
    status(&mut Flow { ui: Some(ui), sh, c, x, y: y + 4., h: H }, st, Some(active));
}

fn status(f: &mut Flow, st: &State, active: Option<&What>) {
    let c = f.c;
    let day = Date::of(st.now);
    f.gap(6.0);
    let chunk = |f: &mut Flow, label: &str, detail: String, target: What, draw: &mut dyn FnMut(&mut Flow)| {
        let from = f.x;
        // The clickable area goes under what is drawn, so reserve it first.
        f.gap(9.0);
        draw(f);
        f.gap(9.0);
        let r = rect(from, f.y + 4.0, f.x - from, f.h - 8.0);
        if let Some(ui) = &mut f.ui {
            let batteries = target == What::Widget(Island::Batteries);
            let selected = active == Some(&target);
            if selected {
                ui.out.ring = Some((r, 16.));
            }
            let act = if active.is_none() {
                Act::Toggle(target)
            } else if selected {
                Act::Close
            } else {
                Act::Open(target)
            };
            let s = ui.spot(r, label, 16.0, act);
            if batteries {
                s.tip = Some(detail.clone());
            }
            if active.is_some() {
                s.role = Role::Radio(selected);
            }
            s.alt = Act::Open(What::Menu(Menu::Bar));
            s.detail = detail;
        }
    };
    if let Some(w) = &st.weather {
        chunk(f, tr("Weather"), degrees(st, w.temp), What::Weather, &mut |f| {
            f.text(sky_glyph(w.sky, w.day), 14.0, 400, c.text);
            f.gap(5.0);
            f.text(&degrees(st, w.temp), 13.0, 600, c.text);
        });
    }
    let now = if st.net.name.is_empty() { tr("Not connected").into() } else { st.net.name.clone() };
    chunk(f, tr("Quick settings"), now, What::Quick(Quick::Main), &mut |f| {
        if !st.in_use.microphone.is_empty() {
            f.icon(g::MIC, 13.0, c.warn);
            f.gap(7.0);
        }
        if !st.in_use.camera.is_empty() {
            f.icon(g::CAMERA, 13.0, c.good);
            f.gap(7.0);
        }
        f.icon(net_glyph(st), 15.0, if st.net.online { c.text } else { c.dim });
    });
    chunk(f, tr("Sound"), percent(st.sound.volume), What::Quick(Quick::Sound), &mut |f| {
        f.icon(volume_glyph(st), 15.0, if st.sound.muted { c.dim } else { c.text });
    });
    let low = low_devices(st);
    let batteries = What::Widget(Island::Batteries);
    if !st.cfg.bar.order.contains(&Island::Batteries) && (st.cfg.bar.low_battery && !low.is_empty() || active == Some(&batteries)) {
        chunk(f, tr("Batteries"), battery_detail(st), batteries, &mut |f| {
            if low.is_empty() {
                f.icon(g::BATTERY[10], 16., c.dim);
            } else {
                battery_icons(f, low);
            }
        });
    }
    if let Some(b) = &st.battery {
        chunk(f, tr("Power"), smooth_core::i18n::percent(b.percent), What::Quick(Quick::Power), &mut |f| {
            f.icon(battery_glyph(b), 17.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
            f.gap(3.0);
            f.sized(&smooth_core::i18n::percent(b.percent), "88%", 12.5, 400, c.dim);
        });
    }
    let now = smooth_core::i18n::long_date(day) + ", " + &st.clock(minutes(st.now));
    chunk(f, tr("Calendar"), now, What::Calendar, &mut |f| {
        f.text(&format!("{} {}", weekday_short(day.weekday()), day.d), 13.0, 400, c.dim);
        f.gap(7.0);
        f.sized(&st.clock(minutes(st.now)), &st.clock(20 * 60), 13.5, 600, c.text);
    });
    f.gap(6.0);
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    match i {
        Island::Pill => return pill(f, st, ctx),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray => return tray(f, st, ctx),
        Island::ShowDesktop => return f.add(H, |ui, r| ui.p.icon(g::SCREEN, r, 18.0, c.text)),
        Island::Status => return status(f, st, None),
        _ => {}
    }
    f.gap(10.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.sized(&percent(v), "88%", 13.0, 600, c.text);
            f.gap(6.0);
            f.sized(&bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            f.icon(g::CPU, 15.0, c.dim);
            f.gap(7.0);
            f.load_and_heat(&percent(v), st.stats.temperature, c.warn);
            if st.cfg.bar.cpu_chart {
                f.gap(8.0);
                f.add(if st.cfg.bar.gpu { 32.0 } else { 52.0 }, |ui, r| {
                    let mut h: Vec<f32> = st.history.iter().map(|s| s.cpu).collect();
                    while h.len() < 30 {
                        h.insert(0, 0.0);
                    }
                    ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
                });
            }
            if st.cfg.bar.gpu {
                f.gap(10.0);
                f.text("GPU", 11.5, 600, c.good);
                f.gap(5.0);
                f.load_and_heat(&gpu_load(st.stats.gpu), st.stats.gpu_temperature, c.good);
            }
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), "88%", 13.0, 600, c.text);
                }
            }
        }
        Island::Network => {
            for (glyph, v) in [('↓', st.stats.down), ('↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.sized(&speed(v), "88.8 MB/s", 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let mut any = false;
            let cfg = &st.cfg.ai;
            if cfg.detail == Detail::Rings && on_bar(st).next().is_some() {
                // One small thing, quiet until a limit is nearly used up. The rest is a click away.
                f.x = (f.h - 24.0) / 2.0;
                f.add(24.0, |ui, r| {
                    for (i, (_, w)) in on_bar(st).take(3).enumerate() {
                        let v = w.used / 100.0;
                        ui.p.ring(r.cx(), r.cy(), 10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v));
                    }
                });
                f.x += (f.h - 24.0) / 2.0;
                return;
            }
            for (p, w) in on_bar(st) {
                let v = w.used / 100.0;
                let shown = cfg.shown(v);
                f.gap(if any { 12.0 } else { 0.0 });
                any = true;
                f.add(20.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)));
                f.gap(7.0);
                if cfg.detail == Detail::Names {
                    f.text(&p.name, 12.5, 400, c.dim);
                    f.gap(5.0);
                }
                f.sized(&percent(shown), "88%", 13.0, 600, c.text);
            }
            if !any {
                f.icon(g::BOLT, 14.0, c.dim);
                f.gap(7.0);
                f.text(tr("AI limits"), 12.5, 400, c.dim);
            }
        }
        Island::Batteries => {
            if let Some(d) = st.net.batteries.first() {
                if d.low() {
                    battery_icons(f, low_devices(st));
                } else {
                    f.icon(device_icon(d), 16., c.dim);
                }
                f.gap(7.);
                f.text(&device_level(d), 13., 600, if d.low() { c.bad } else { c.text });
            } else {
                f.icon(g::BATTERY[0], 17., c.dim);
                f.gap(6.);
                f.text("—", 13., 500, c.dim);
            }
        }
        Island::Printers => {
            let m = &st.printers;
            let i = m.on_bar();
            let failed = m.failed(i);
            f.icon(g::PRINTER, 16.0, if failed { c.bad } else { c.dim });
            f.gap(7.0);
            if let Some(p) = st.cfg.bar.printers.get(i).filter(|_| st.cfg.bar.printers.len() > 1) {
                let w = (f.sh.measure(&p.name, 12.5, 600, None).0.ceil() + 1.).min(88.);
                f.add(w, |ui, r| ui.text(&p.name, r, 12.5, 600, c.text));
                f.gap(7.);
            }
            if st.cfg.bar.printers.is_empty() {
                f.text("3D", 13.0, 600, c.text);
            } else if let Some(v) = m.reports.get(&i).and_then(|r| r.progress) {
                f.sized(&percent(v), "100%", 13.0, 600, c.text);
                f.gap(6.0);
                f.add(40.0, |ui, r| {
                    let line = r.center(40.0, 5.0);
                    ui.p.fill(line, 2.5, c.track);
                    if v > 0.0 {
                        ui.p.fill(rect(line.x, line.y, line.w * v, line.h), 2.5, c.accent);
                    }
                });
            } else {
                f.text(if failed { "!" } else { m.label(i) }, 12.5, 600, if failed { c.bad } else { c.text });
            }
        }
        Island::Assistant => {
            let first = st.assistant.as_ref().and_then(|v| v.first());
            let light = first.and_then(|e| st.lights.preview(e));
            f.icon(if light.is_some() { g::BULB } else { g::HOME }, 15., if light.is_some_and(|l| l.on) { c.warn } else { c.accent });
            f.gap(6.);
            let s = first.map_or_else(|| "—".to_owned(), |e| crate::ha::label(e, light));
            f.text(&s.chars().take(12).collect::<String>(), 13., 600, c.text);
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.text(&today.to_string(), 13.0, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), 12.5, 400, c.dim);
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(14.0);
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    smooth_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

/// Follow the same transfer order as the pill, independently for each client.
pub(super) fn task_download<'a>(st: &'a State, task: &smooth_core::tasks::Task) -> Option<&'a smooth_platform::downloads::Download> {
    use smooth_platform::downloads::launcher;
    if st.downloads.is_empty() {
        return None;
    }
    let source =
        launcher(&task.id).or_else(|| st.app(&task.id).and_then(|a| launcher(&a.target))).or_else(|| st.wins.iter().filter(|w| task.windows.contains(&w.hwnd)).find_map(|w| launcher(&w.exe)))?;
    st.downloads.iter().find(|d| d.source == source)
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let icon = st.cfg.bar.icon_size;
    f.gap(5.0);
    f.add(SLOT, |ui, r| {
        let a = r.center(36.0, 32.0);
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw: Drawn::Mark, magnify: true });
        let s = ui.spot(a, tr("Start"), 11.0, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::System));
        s.pic = Some(START.into());
    });
    if st.cfg.bar.task_view {
        f.add(SLOT, |ui, r| {
            let button = r.center(36.0, 32.0);
            ui.out.sprites.push(Sprite { key: TASK_VIEW.into(), r: button.center(icon, icon), draw: Drawn::TaskView(c.text), magnify: true });
            let s = ui.spot(button, tr("Task view"), 11.0, Act::TaskView);
            s.pic = Some(TASK_VIEW.into());
            s.tip = Some(s.label.clone());
        });
    }
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(SLOT, |ui, r| {
            let folder = st.folder(&t.id, ctx.monitor);
            let name = folder.map_or_else(|| st.app_name(&t.id), |items| format!("{} · {}", tr("Folder"), items.iter().map(|id| st.app_name(id)).collect::<Vec<_>>().join(", ")));
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows")) };
            let download = task_download(st, t);
            let tip = download.map_or_else(
                || name.clone(),
                |d| {
                    let (title, _, value) = download_labels(d);
                    if title == d.source {
                        format!("{name} · {value}")
                    } else {
                        format!("{name} · {title} · {value}")
                    }
                },
            );
            let s = ui.spot(r.center(38.0, 34.0), &format!("{tip}{open}"), 11.0, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.tip = Some(tip);
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            if folder.is_some() {
                s.act = Act::Open(What::Menu(Menu::Folder(t.id.clone())));
                s.alt = s.act.clone();
                s.drag = None;
            }
            let icon = rect(r.cx() - icon / 2.0, r.cy() - icon / 2.0 - 1.0, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = if folder.is_some() {
                Drawn::Folder
            } else {
                match ui.st.icon(key) {
                    Some(b) => Drawn::Icon(b, 1.0),
                    None => Drawn::Letter(name),
                }
            };
            let (icon, draw) = if let Some((progress, col)) = task_ring(st, t) {
                // Leave the running indicator below the ring even at the largest icon size.
                let side = (icon.w + 7.).min(32.);
                (rect(icon.cx() - side / 2., icon.cy() - side / 2. - 1., side, side), Drawn::Download(Box::new(draw), progress, col))
            } else {
                (icon, draw)
            };
            let access = |paths: &[String]| {
                !paths.is_empty() && st.app_paths(&t.id).any(|a| paths.iter().any(|b| a.eq_ignore_ascii_case(b) || a.split_once('!').is_some_and(|(family, _)| family.eq_ignore_ascii_case(b))))
            };
            let (mic, cam) = (access(&st.in_use.microphone), access(&st.in_use.camera));
            let count = task_count(st, t);
            let badge = t.windows.iter().find_map(|h| st.badges.get(h)).cloned();
            let draw = if mic || cam || badge.is_some() || count.is_some() { Drawn::Decorated(Box::new(draw), badge, count, mic, cam) } else { draw };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
            if !t.windows.is_empty() {
                let w = if on {
                    16.0
                } else if t.windows.len() > 1 {
                    9.0
                } else {
                    4.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.cx() - w / 2.0, r.bottom() - 6.0, w, 3.4), draw: Drawn::Dot(col), magnify: false });
            }
        });
        if st.cs2.is_some_and(|h| t.windows.contains(&h)) {
            use smooth_platform::web::cs2::Status;
            f.add(st.cs2_status.width(), |ui, mut r| {
                let score = match st.cs2_status {
                    Status::Match(s) => s,
                    status => {
                        let (text, tip, color) = match status {
                            Status::Disconnected => ("GSI !", format!("{} · {} CS2", tr("Not connected"), tr("Restart")), c.warn),
                            Status::Menu => (tr("Menu"), format!("CS2 · {}", tr("Connected")), c.dim),
                            _ => ("GSI…", tr("Connecting…").into(), c.dim),
                        };
                        let spot = ui.spot(r.center(r.w, 34.), &tip, 10., Act::App(t.id.clone()));
                        spot.tip = Some(tip);
                        ui.center(text, r, 12., 600, color);
                        return;
                    }
                };
                use smooth_core::color::rgb;
                use smooth_platform::web::cs2::{Bomb, Team};
                let mut label = format!("CT {}–{} T", score.ct, score.t);
                let full = r;
                for (side, team, points, tint) in
                    [(Team::Ct, "CT", score.ct, if c.dark { rgb(0x89c7ff) } else { rgb(0x12528b) }), (Team::T, "T", score.t, if c.dark { rgb(0xffcc79) } else { rgb(0x834500) })]
                {
                    let mut cell = r.cut_left(52.).center(50., 26.);
                    if score.team == Some(side) {
                        label.push_str(&format!(" · {} {team}", tr("Your team")));
                        ui.p.fill(cell, 9., tint.alpha(0.18));
                        ui.p.fill(rect(cell.cx() - 9., cell.bottom() - 2., 18., 2.), 1., tint);
                        ui.p.icon(g::PERSON, cell.cut_left(13.), 10., tint);
                    }
                    ui.center(&format!("{team} {points}"), cell, 12., 700, tint);
                }
                let round = r.cut_left(30.);
                if let Some(n) = score.round {
                    ui.center(&format!("#{n}"), round, 11.5, 600, c.dim);
                    label.push_str(&format!(" · #{n}"));
                }
                if let Some(bomb) = score.bomb {
                    let (name, glyph, tint) = match bomb {
                        Bomb::Planted => (tr("Planted"), g::TIMER, c.warn),
                        Bomb::Defused => (tr("Defused"), g::CHECK, if c.dark { rgb(0x6cebb5) } else { rgb(0x006642) }),
                        Bomb::Exploded => (tr("Exploded"), g::BOLT, if c.dark { rgb(0xff9276) } else { rgb(0xab290e) }),
                    };
                    let phase = st.cs2_fx.map_or(1., |t| (t.elapsed().as_secs_f32() / 0.85).min(1.));
                    let mut cell = r.cut_left(106.).center(104., 28.);
                    ui.p.fill(cell, 10., tint.alpha(0.13 + 0.20 * (1. - phase)));
                    let icon = cell.cut_left(28.);
                    if phase < 1. {
                        let (x, y) = (icon.cx(), icon.cy());
                        if bomb == Bomb::Exploded {
                            for n in 0..9 {
                                let angle = n as f32 * std::f32::consts::TAU / 9.;
                                let d = 5. + phase.sqrt() * 10.;
                                ui.p.circle(x + angle.cos() * d, y + angle.sin() * d, 1.8 - phase, tint.alpha(1. - phase));
                            }
                        } else {
                            ui.p.arc(x, y, 10., 1.7, 0., phase, tint.alpha(1. - phase * phase));
                        }
                    }
                    ui.p.icon(glyph, icon, 14., tint);
                    ui.center(name, cell, 11.5, 650, tint);
                    label.push_str(&format!(" · C4 · {name}"));
                }
                if st.cs2_status.next_round() {
                    label.push_str(&format!(" · {}", tr("Next round")));
                    ui.center(tr("Next round"), r, 12., 600, c.warn);
                }
                let spot = ui.spot(full.center(full.w, 34.), &label, 10., Act::App(t.id.clone()));
                spot.tip = Some(label);
            });
        }
        if st.league.is_some_and(|h| t.windows.contains(&h)) {
            let mut metric = |w, text: String, color| {
                f.add(w, |ui, r| {
                    ui.center(&text, r, 14., 600, color);
                    ui.spot(r.center(w, 34.), &format!("League of Legends · {text}"), 10., Act::App(t.id.clone()));
                });
            };
            let game = st.game_status;
            if game.respawn > 0 {
                metric(SLOT, format!("{}s", game.respawn), c.warn);
            }
            if let Some([ours, theirs]) = game.score {
                metric(64., format!("{ours}–{theirs}"), c.text);
            }
        }
    }
    if n < tasks.len() {
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            ui.spot(r.center(36.0, 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
        });
    }
    f.gap(5.0);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    let w = (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round();
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

/// How wide a key of the music is, and what is before the title.
const KEY: f32 = 30.0;
const COVER: f32 = 48.0;

fn song(ui: &mut Ui, st: &State, t: &smooth_platform::media::Track, r: Rect) {
    let c = ui.c;
    let full = ui.p.measure(&t.title, 13.0, 600);
    let (title, artist) = if t.artist.is_empty() { (r, None) } else { (rect(r.x, 6.0, r.w, 18.0), Some(rect(r.x, 23.0, r.w, 16.0))) };
    let style = Ui::style(13.0, 600, c.text, Align::Left);
    if full > r.w && st.cfg.look.marquee && st.look.animations {
        ui.out.marquee = Some((title, t.title.clone(), style));
    } else {
        ui.p.text(&t.title, title, style);
    }
    if let Some(a) = artist {
        ui.text(&t.artist, a, 11.5, 400, c.dim);
    }
}

/// How wide the words of a song may be. One width for all of them, or the neighbours would move with every line.
const LYRIC: f32 = 300.0;
/// Whether the pill shows the words of the song.
pub fn singing(st: &State) -> bool {
    st.lyrics.as_ref().is_some_and(|l| !l.is_empty()) && st.music().is_some_and(|t| t.playing)
}
fn sung(ui: &mut Ui, st: &State, t: &smooth_platform::media::Track, r: Rect) {
    let line = st.line().and_then(|i| Some(st.lyrics.as_ref()?.get(i)?.text.as_str())).filter(|l| !l.is_empty());
    let song = [t.title.as_str(), t.artist.as_str()];
    let (line, below) = match line {
        Some(l) => (l, song.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" – ")),
        None => (song[0], song[1].to_string()),
    };
    // A long line is written smaller before it is cut short.
    let size = [13.5, 12.5, 11.5].into_iter().find(|s| ui.p.measure(line, *s, 600) <= r.w).unwrap_or(11.5);
    let high = if below.is_empty() { r.center(r.w, 22.0) } else { rect(r.x, 5.0, r.w, 20.0) };
    ui.out.verse = Some((high, line.into(), Ui::style(size, 600, ui.c.text, Align::Center)));
    ui.center(&below, rect(r.x, 24.0, r.w, 15.0), 11.0, 400, ui.c.dim);
}
fn pill(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let selected = st.pill();
    let dots = matches!(selected, Pill::Download | Pill::Print | Pill::Timer | Pill::Media) && st.activities().nth(1).is_some();
    match selected {
        Pill::Transfer(_, p) => {
            use smooth_platform::tray::Pace;
            let col = match p.pace {
                Pace::Paused => c.warn,
                Pace::Failed => c.bad,
                _ => c.accent,
            };
            f.gap(14.);
            f.add(28., |ui, r| {
                download_ring(ui.p, &c, r.center(27., 27.), (p.pace != Pace::Unknown).then_some(p.percent as f32 / 100.), col);
                ui.p.icon(g::FOLDER, r, 14., col);
            });
            f.gap(8.);
            f.text(tr("File Explorer"), 13., 600, c.text);
            f.gap(7.);
            f.text(&if p.pace == Pace::Unknown { "…".into() } else { percent(p.percent as f32 / 100.) }, 13., 600, col);
            f.gap(14.);
        }
        Pill::Idle => {
            f.gap(18.0);
            f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent));
            f.gap(9.0);
            f.text(&greeting(st), 13.5, 600, c.text);
            f.gap(20.0);
        }
        Pill::Print => {
            let i = st.printers.on_bar();
            let Some(job) = st.printers.reports.get(&i) else { return };
            f.gap(12.);
            f.icon(g::PRINTER, 18., c.accent);
            f.gap(10.);
            f.add(142., |ui, r| {
                ui.text(&st.cfg.bar.printers[i].name, rect(r.x, 6., r.w, 18.), 13., 600, c.text);
                ui.text(if job.detail.is_empty() { st.printers.label(i) } else { &job.detail }, rect(r.x, 23., r.w, 16.), 11.5, 400, c.dim);
            });
            f.sized(&job.progress.map(percent).unwrap_or_else(|| st.printers.label(i).to_owned()), "100%", 13.5, 600, c.accent);
            f.gap(12.);
        }
        Pill::UpdateOffer(version) => {
            let title = format!("Smooth {version}");
            let sub = tr("See what is new");
            let w = f.sh.measure(&title, 13., 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.;
            f.gap(16.);
            f.add(w, |ui, r| {
                ui.text(&title, rect(r.x, 5., r.w, 19.), 13., 600, c.text);
                ui.text(sub, rect(r.x, 23., r.w, 17.), 11.5, 400, c.dim);
            });
            f.gap(8.);
            for (label, kind, act) in [(tr("Update now"), Kind::Primary, Act::Update(version)), (tr("Dismiss"), Kind::Normal, Act::DismissUpdate(version))] {
                let w = f.sh.measure(label, 13., 600, None).0.ceil() + 20.;
                f.add(w, |ui, r| {
                    let button = ui.button(r.center(w, 32.), None, label, kind, act);
                    button.label = format!("{label} · Smooth {version}");
                    if matches!(button.act, Act::Update(_)) {
                        button.tip = Some(tr("Smooth will restart").into());
                    }
                });
                f.gap(6.);
            }
            f.gap(1.);
        }
        Pill::Update => {
            let value = if let Stage::Fetching(n) = st.update.stage { n.clamp(0., 1.) } else { 1. };
            f.gap(14.);
            f.add(22., |ui, r| ui.p.icon(g::DOWNLOAD, r, 15., c.accent));
            f.gap(8.);
            f.add(176., |ui, r| {
                ui.text(tr("Fetching the new version"), rect(r.x, r.cy() - 16., r.w, 20.), 12., 600, c.text);
                let track = rect(r.x, r.cy() + 8., r.w, 4.);
                ui.p.fill(track, 2., c.track);
                if value > 0. {
                    ui.p.fill(rect(track.x, track.y, r.w * value, 4.), 2., c.accent);
                }
            });
            f.gap(10.);
            f.sized(&format!("{:.0}%", 100. * value), "100%", 13., 600, c.accent);
            f.gap(14.);
        }
        Pill::Download => {
            let index = st.pill_download();
            let Some(d) = st.downloads.get(index) else { return };
            let progress = st.progress(index);
            let (title, detail, value) = download_labels(d);
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 13.0, 2.5, progress, c.accent, c.track);
                launcher_icon(ui, d.source, r.center(20., 20.));
            });
            f.gap(10.0);
            let width = f.sh.measure(title, 13.0, 600, None).0.clamp(136., 200.).max(f.sh.measure(&detail, 11.5, 400, None).0).ceil() + 2.;
            f.add(width, |ui, r| {
                ui.text(title, rect(r.x, 6., r.w, 18.), 13., 600, c.text);
                ui.text(&detail, rect(r.x, 23., r.w, 16.), 11.5, 400, c.dim);
            });
            f.gap(8.);
            f.sized(&value, if d.hundredths() { "≈88,88 %" } else { "100%" }, 13.5, 600, c.accent);
            f.add(0., |ui, _| {
                let a = ui.p.area();
                let line = rect(50., a.bottom() - 6., a.w - 78., 2.5);
                ui.p.fill(line, 1.25, c.track);
                if progress > 0. {
                    ui.p.fill(rect(line.x, line.y, line.w * progress, line.h), 1.25, c.accent);
                }
            });
            f.gap(14.);
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you"),
                _ => plural(n, "agent at work", "agents at work"),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, r, 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(doing(a.phase), rect(r.x, 23.0, r.w, 16.0), 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            if st.cfg.bar.progress && t.duration > 0.0 {
                f.add(0.0, |ui, _| {
                    // Along the straight part of the edge.
                    let a = ui.p.area();
                    let line = rect(a.h / 2.0, a.h - 4.5, a.w - a.h, 2.0);
                    ui.p.fill(line, 1.0, c.track);
                    ui.p.fill(rect(line.x, line.y, (line.w * (t.now() / t.duration) as f32).max(2.0), line.h), 1.0, music_color(st));
                });
            }
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(10.0);
            let w = f.sh.measure(&t.title, 13.0, 600, None).0.max(f.sh.measure(&t.artist, 11.5, 400, None).0).ceil() + 2.0;
            let shown = w.clamp(if st.notch_on(ctx.monitor) && st.cfg.bar.keys { 155. } else { 60. }, 210.0);
            if let Some(keys) = st.keys.filter(|k| k.monitor == ctx.monitor) {
                // The keys take the place of the wave, and what else they need from the title. If too little is left of that, all of it.
                let room = keys.width - COVER;
                let left = room - 3.0 * KEY - 14.0;
                let step = if left >= 84.0 {
                    f.add(left, |ui, r| song(ui, st, t, r));
                    f.gap(6.0);
                    KEY
                } else {
                    let step = ((room - 8.0) / 3.0).clamp(KEY, KEY + 10.0);
                    f.gap(((room - 8.0 - 3.0 * step) / 2.0).max(0.0));
                    step
                };
                let play = if t.playing { (g::PAUSE, tr("Pause")) } else { (g::PLAY, tr("Play")) };
                for (can, glyph, label, cmd) in [(t.can_prev, g::PREV, tr("Previous"), Cmd::Prev), (true, play.0, play.1, Cmd::Toggle), (t.can_next, g::NEXT, tr("Next"), Cmd::Next)] {
                    f.add(step, |ui, r| {
                        let r = r.center(30.0, 30.0);
                        if can {
                            ui.icon_button(r, glyph, label, Act::Media(cmd));
                        } else {
                            // It keeps its place, so that the others keep theirs.
                            ui.p.icon(glyph, r, 15.0, c.faint);
                            ui.spot(r, label, 0.0, Act::None).glow = None;
                        }
                    });
                }
                f.x = keys.width;
                return;
            }
            if singing(st) {
                f.add(LYRIC.min(ctx.w * 0.16), |ui, r| sung(ui, st, t, r));
            } else {
                f.add(shown, |ui, r| song(ui, st, t, r));
            }
            f.gap(14.0);
            f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 20.0), music_color(st))));
            f.gap(16.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let (time, full) = t.shown();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, full, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            let like = if t.counts_up() { time.replace(|c: char| c.is_ascii_digit(), "0") } else { countdown(t.total) };
            f.sized(&time, &like, 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else if t.counts_up() {
                    tr("Stopwatch")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(8.0);
        }
        Pill::Toast => {
            let Some(t @ Toast { note: n, to, .. }) = &st.toast else { return };
            f.gap(16.0);
            f.add(32.0, |ui, r| match (to, smooth_core::color::Color::parse(&n.body)) {
                (To::Download { source, failed }, _) => {
                    launcher_icon(ui, source, r.center(26., 26.));
                    ui.p.circle(r.right() - 4., r.cy() + 10., 4., if *failed { c.bad } else { c.good });
                }
                (To::Printer { failed, .. }, _) => ui.p.icon(g::PRINTER, r, 25.0, if *failed { c.bad } else { c.good }),
                _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
                (_, Some(picked)) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
                _ if n.app == smooth_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
                _ => ui.p.icon(g::BELL, r, 20.0, c.dim),
            });
            f.gap(13.0);
            let body = n.body.replace('\n', " · ");
            let w = f.sh.measure(&n.title, 13.5, 600, None).0.max(f.sh.measure(&body, 12.5, 400, None).0).clamp(150.0, 330.0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(if n.title.is_empty() { &n.app } else { &n.title }, rect(r.x, 11.0, r.w, 20.0), 13.5, 600, c.text);
                ui.text(if body.is_empty() { &n.app } else { &body }, rect(r.x, 31.0, r.w, 18.0), 12.5, 400, c.dim);
            });
            f.gap(8.0);
            if st.game_monitor == Some(ctx.monitor) {
                f.gap(12.);
                return;
            }
            if let Some((label, name, act, w)) = extra(f.sh, t) {
                f.add(w, |ui, r| ui.button(r.center(w, 28.0), None, &label, Kind::Normal, act).label = name.into());
                f.gap(6.0);
            }
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
            });
            f.gap(12.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(SHOT_GAP);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(11.0);
            let (title, sub) = (tr("Screenshot"), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(sub, rect(r.x, 23.0, r.w, 16.0), 11.5, 400, c.dim);
            });
            f.gap(20.0);
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(18.0);
            f.icon(g::KEY, 14.0, c.dim);
            f.gap(9.0);
            f.text(&spaced(&k.digits), 16.0, 600, c.text);
            f.gap(10.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 14.0, if k.copied { c.good } else { c.dim });
            f.gap(18.0);
        }
        Pill::Volume => {
            f.gap(16.0);
            let mut meter = 130.0;
            let v = if let Some((name, level)) = &st.app_volume {
                let room = f.ui.as_ref().map_or(f32::INFINITY, |ui| (ui.p.area().w - 32.).max(0.));
                let name_w = f.sh.measure(name, 13., 600, None).0.ceil().min(144.) + 1.;
                let Some(level) = level else {
                    let label = tr("Not available");
                    let label_w = f.sh.measure(label, 12., 400, None).0.ceil() + 1.;
                    let w = name_w.min(room - label_w - 10.);
                    if w >= 24. {
                        f.add(w, |ui, r| ui.text(name, r, 13., 600, c.text));
                        f.gap(10.);
                    }
                    f.add(label_w.min(room), |ui, r| ui.text(label, r, 12., 400, c.dim));
                    f.gap(16.);
                    return;
                };
                // Reserve the percentage first, including on a fully occupied bar.
                let available = room - f.sh.measure("100%", 13., 600, None).0.ceil() - 1. - 12.;
                let w = name_w.min(available - 22. - 32.);
                if w >= 24. || w == name_w {
                    f.add(w, |ui, r| ui.text(name, r, 13., 600, c.text));
                    f.gap(22.);
                    meter = (available - w - 22.).min(meter);
                } else {
                    meter = available.min(meter);
                }
                *level
            } else {
                f.icon(volume_glyph(st), 16.0, c.text);
                f.gap(12.0);
                if st.sound.muted {
                    0.0
                } else {
                    st.sound.volume
                }
            };
            if meter >= 6. {
                f.add(meter, |ui, r| {
                    let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                    ui.p.fill(b, 3.0, c.track);
                    ui.p.fill(rect(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
                });
                f.gap(12.0);
            }
            f.sized(&percent(v), "100%", 13.0, 600, c.text);
            f.gap(16.0);
        }
        Pill::Hint => {
            let Some(Hint { glyph, what, how, .. }) = &st.hint else { return };
            f.gap(16.0);
            f.icon(*glyph, 16.0, c.dim);
            f.gap(11.0);
            let w = f.sh.measure(what, 13.5, 600, None).0.min(230.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(what, r, 13.5, 600, c.text));
            if !how.is_empty() {
                f.gap(8.0);
                f.text(how, 12.5, 400, c.dim);
            }
            f.gap(18.0);
        }
        Pill::Next(start, title, color) => {
            let min = (start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, super::agenda::marker(c, color));
            f.gap(10.0);
            let w = f.sh.measure(&title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&title, r, 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { tr("in {}").replace("{}", &format!("{min} {}", tr("min"))) } else { tr("now").to_string() }, 12.5, 400, c.dim);
            if let Some(link) = st.call(start) {
                let w = f.sh.measure(tr("Join"), 13.0, 600, None).0.ceil() + 24.0;
                f.gap(10.0);
                f.add(w, |ui, r| {
                    ui.button(r.center(w, 28.0), None, tr("Join"), Kind::Primary, Act::Join(link.clone()));
                });
                f.gap(8.0);
            } else {
                f.gap(18.0);
            }
        }
    }
    if dots {
        let active = st.active_pill();
        let index = st.activities().position(|a| Some(a) == active).unwrap_or_default();
        let count = st.activities().count();
        let first = index.saturating_sub(3).min(count.saturating_sub(7));
        for i in first..(first + 7).min(count) {
            f.add(8., |ui, r| ui.p.circle(r.cx(), r.cy(), if i == index { 2.7 } else { 2. }, if i == index { c.accent } else { c.faint }));
        }
        f.gap(11.);
    }
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&tr("Code from {}").replace("{}", &k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

fn extra(sh: &Shared, t: &Toast) -> Option<(String, &'static str, Act, f32)> {
    let (label, name, act) = match &t.to {
        To::Timer(_) => (format!("+5 {}", tr("min")), tr("Five more minutes"), Act::Snooze),
        To::Event(Some(link)) => (tr("Join").into(), tr("Join"), Act::Join(link.clone())),
        _ => return None,
    };
    let w = sh.measure(&label, 13.0, 600, None).0.ceil() + 24.0;
    Some((label, name, act, w))
}

#[cfg(test)]
mod tests {
    #[test]
    fn show_desktop_is_a_button_without_a_panel() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let st = State::new(Default::default(), look);
        assert!(matches!(whole(&st, Island::ShowDesktop), Some((_, Act::ShowDesktop))));
    }

    #[test]
    fn volume_feedback_names_the_app_and_does_not_substitute_system_volume() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
        st.app_volume = Some(("Player".into(), Some(0.42)));
        assert_eq!(whole(&st, Island::Pill).unwrap().0, format!("Player · {}", percent(0.42)));
        st.app_volume = Some(("Player".into(), None));
        assert_eq!(whole(&st, Island::Pill).unwrap().0, format!("Player · {}", tr("Not available")));
    }
    #[test]
    fn local_notifications_open_their_own_target() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let note = smooth_platform::notify::Note { id: 0, app: "Smooth".into(), aumid: String::new(), title: "Codex CLI".into(), body: "Finished".into(), at: 0, face: None, click: None };
        st.toast = Some(Toast { note, until: std::time::Instant::now() + std::time::Duration::from_secs(5), to: To::Window(37, 42) });
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::OpenNoticeWindow(37, 42)))));
        st.game_monitor = Some(1);
        st.cfg.alerts.in_pill = true;
        assert!(st.show_game_notice(false));
        st.cfg.alerts.do_not_disturb = true;
        assert!(!st.show_game_notice(false));
        st.cfg.alerts.do_not_disturb = false;
        st.toast.as_mut().unwrap().to = To::Event(None);
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Open(What::Calendar)))));
        st.toast.as_mut().unwrap().to = To::Stats;
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Open(What::Widget(Island::Cpu))))));
    }
    #[test]
    fn notice_waits_for_the_pill_and_never_replays_after_quiet_mode() {
        use super::*;
        let mut st = crate::ui::tests::state();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        st.code = Some(Code { digits: "1234".into(), from: "Test".into(), copied: false, until });
        st.notice_pending = Some(Pill::Code);
        st.cfg.alerts.in_pill = true;
        assert!(st.show_game_notice(true));
        assert!(!st.show_game_notice(false));
        st.volume_until = Some(until);
        assert!(!st.take_notice());
        st.volume_until = None;
        assert!(st.take_notice());
        assert!(!st.take_notice());
        st.notice_pending = Some(Pill::Code);
        st.cfg.alerts.do_not_disturb = true;
        assert!(!st.take_notice());
        st.cfg.alerts.do_not_disturb = false;
        assert!(!st.take_notice());
    }
    #[test]
    fn chat_numbers_only() {
        assert_eq!(super::unread("Discord.exe", "(12) Server"), Some(12));
        assert_eq!(super::unread("Telegram.exe", "Telegram (4)"), Some(4));
        assert_eq!(super::unread("RustCord.exe", "(99+) Chat"), Some(99));
        assert_eq!(super::unread("editor.exe", "(12) Notes"), None);
    }
    #[test]
    fn discord_pin_uses_windows_notifications_until_the_window_has_a_count() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let mut task = smooth_core::tasks::Task { id: "com.squirrel.Discord.Discord".into(), pinned: true, windows: vec![] };
        let n = smooth_platform::notify::Note { id: 8, aumid: task.id.clone(), app: String::new(), title: "Test".into(), body: "Hi".into(), at: 42, face: None, click: None };
        st.chat_badges.sync(&[], &[n], &mut vec![]);
        assert_eq!(task_count(&st, &task), Some(1));
        task.windows.push(10);
        st.wins.push(smooth_platform::wins::Win { hwnd: 10, title: "Chat | Discord".into(), aumid: task.id.clone(), exe: r"C:\Apps\Discord.exe".into(), pid: 12, minimized: true, monitor: 1 });
        assert_eq!(task_count(&st, &task), Some(1));
        st.wins[0].title = "(12) Chat | Discord".into();
        assert_eq!(task_count(&st, &task), Some(12));
    }
    #[test]
    fn explorer_progress_targets_the_copy_dialog() {
        use super::*;
        use smooth_platform::tray::{Pace, Progress};
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let copy = Progress { pace: Pace::Going, percent: 37 };
        st.wins.push(smooth_platform::wins::Win { hwnd: 10, title: "Copy".into(), aumid: String::new(), exe: r"C:\Windows\explorer.exe".into(), pid: 1, minimized: false, monitor: 1 });
        st.native.insert(10, copy);
        assert_eq!(st.pill(), Pill::Transfer(10, copy));
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Window(10)))));
        st.native.clear();
        assert_eq!(st.pill(), Pill::Idle);
    }
    #[test]
    fn indexing_does_not_replace_the_pill() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.index.scanning = true;
        assert_eq!(st.pill(), Pill::Idle);
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Toggle(What::Home)))));
    }

    #[test]
    fn download_rings_follow_the_client_even_when_pinned_or_running_through_a_helper() {
        use super::*;
        use smooth_core::tasks::Task;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let pin = Task { id: r"D:\Steam\steam.exe".into(), pinned: true, windows: vec![] };
        let window = Task { id: "Valve.Steam".into(), windows: vec![123], pinned: false };
        st.wins.push(smooth_platform::wins::Win { hwnd: 123, title: "Steam".into(), aumid: window.id.clone(), exe: "steamwebhelper.exe".into(), pid: 10, minimized: false, monitor: 1 });
        let edge = Task { id: "MSEdge".into(), pinned: true, windows: vec![] };
        st.apps.push(smooth_platform::apps::App { id: edge.id.clone(), target: "msedge.exe".into(), ..Default::default() });
        let file = smooth_platform::downloads::Download { source: "Edge", name: "File".into(), percent: None, estimated: false, eta: None, bytes: None, speed: None, phase: Default::default() };
        st.downloads.push(file.clone());
        assert!(task_download(&st, &pin).is_none());
        st.downloads.push(smooth_platform::downloads::Download { source: "Steam", percent: Some(72.), ..file });
        assert_eq!(task_download(&st, &pin).unwrap().percent, Some(72.));
        assert_eq!(task_download(&st, &window), task_download(&st, &pin));
        assert_eq!(task_download(&st, &edge).unwrap().percent, None);
        let gx = Task { id: r"C:\Programs\Opera GX\launcher.exe".into(), pinned: true, windows: vec![] };
        for (hwnd, source) in [(56, "Opera"), (78, "Opera GX")] {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: source.into(), aumid: String::new(), exe: format!(r"C:\Programs\{source}\opera.exe"), pid: 12, minimized: false, monitor: 1 });
        }
        st.downloads.push(smooth_platform::downloads::Download { source: "Opera", ..st.downloads[0].clone() });
        assert!(task_download(&st, &gx).is_none());
        st.downloads.push(smooth_platform::downloads::Download { source: "Opera GX", percent: Some(33.), ..st.downloads[0].clone() });
        assert_eq!(task_download(&st, &gx).unwrap().percent, Some(33.));
        assert!(matches!(launcher_action(&st, "Opera GX"), Act::Window(78)));
        assert_eq!(launcher_key(&st, "Steam"), Some("launcher:Steam"));
        assert_eq!(launcher_key(&st, "Opera GX"), Some(r"C:\Programs\Opera GX\opera.exe"));
        assert_eq!(launcher_key(&st, "Edge"), Some("msedge.exe"));
        assert_eq!(launcher_key(&st, "Firefox"), Some("launcher:firefox.exe"));
        assert_eq!(launcher_key(&st, "Missing"), None);
        st.downloads.clear();
        assert!(task_download(&st, &window).is_none());
    }

    #[test]
    fn wheel_cycles_each_download_and_keeps_selection_across_reports() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let a = smooth_platform::downloads::Download { source: "Steam", name: "Game".into(), percent: Some(50.), estimated: false, eta: None, bytes: None, speed: None, phase: Default::default() };
        let b = smooth_platform::downloads::Download { source: "Firefox", name: "file.zip".into(), percent: Some(20.), ..a.clone() };
        st.set_downloads(vec![a.clone(), b.clone()]);
        assert_eq!(st.activities().count(), 2);
        st.cycle_pill(-1);
        let label = whole(&st, Island::Pill).unwrap().0;
        assert!(label.contains("Firefox") && label.contains("file.zip") && label.contains("20"));
        st.cycle_pill(1);
        assert_eq!(st.pill_download(), 0);
        st.cycle_pill(1);
        assert_eq!(st.pill_download(), 1);
        st.set_downloads(vec![b, a.clone()]);
        assert_eq!(st.pill_download(), 0);
        assert_eq!(whole(&st, Island::Pill).unwrap().0, label);
        st.set_downloads(vec![a]);
        assert!(whole(&st, Island::Pill).unwrap().0.contains("Steam"));
        assert_eq!(st.activities().count(), 1);
        assert!(st.pill_transition.is_none());
    }

    #[test]
    fn download_progress_has_eta_and_yields_to_alerts() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.wins.push(smooth_platform::wins::Win { hwnd: 123, title: "Steam".into(), aumid: String::new(), exe: "steam.exe".into(), pid: 10, minimized: false, monitor: 1 });
        st.downloads.push(smooth_platform::downloads::Download {
            source: "Steam",
            name: "Game".into(),
            percent: Some(52.25),
            estimated: true,
            eta: Some(125),
            bytes: None,
            speed: None,
            phase: Default::default(),
        });
        assert_eq!(st.pill(), Pill::Download);
        let (text, action) = whole(&st, Island::Pill).unwrap();
        assert!(matches!(action, Act::Toggle(What::Home)));
        assert!(text.contains("Steam") && text.contains("Game") && text.contains("52") && text.contains("≈ 2:05"));
        st.downloads[0].eta = Some(32 * 3600 + 65);
        assert!(download_labels(&st.downloads[0]).1.contains("32:01:05"));
        st.downloads[0].eta = None;
        assert!(download_labels(&st.downloads[0]).1.contains("--:--"));
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
        assert_eq!(st.pill(), Pill::Volume);
        st.volume_until = None;
        st.timer = Some(Timer { total: 60, ends: std::time::Instant::now() + std::time::Duration::from_secs(60), paused: None, focus: false });
        assert_eq!(st.pill(), Pill::Timer);
        st.cycle_pill(-1);
        assert_eq!(st.pill(), Pill::Download);
        st.downloads.clear();
        assert_eq!(st.pill(), Pill::Timer);
        st.update.stage = Stage::Fetching(0.5);
        assert_eq!(st.pill(), Pill::Update);
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Open(What::Update)))));
    }

    #[test]
    fn update_offer_survives_interruptions_and_dismissal_keeps_manual_access() {
        use super::*;
        use smooth_core::release::Version;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let mut release = crate::update::bundled();
        let Version(major, minor, patch) = release.version;
        let version = Version(major, minor, patch + 1);
        release.version = version;
        st.update.release = Some(release);
        assert_eq!(st.pill(), Pill::UpdateOffer(version));
        assert!(matches!(whole(&st, Island::Pill), Some((_, Act::Open(What::Update)))));
        st.cfg.alerts.do_not_disturb = true;
        assert_eq!(st.update_offer(), None);
        st.cfg.alerts.do_not_disturb = false;
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
        assert_eq!(st.pill(), Pill::Volume);
        st.volume_until = None;
        assert_eq!(st.pill(), Pill::UpdateOffer(version));
        st.update.memory.dismissed = version.to_string();
        assert_eq!(st.update_offer(), None);
        assert_eq!(st.update.newer().unwrap().version, version);
        assert!(!st.update.busy());
    }

    #[test]
    fn battery_alerts_include_each_device_up_to_fifteen_percent() {
        use super::*;
        use smooth_platform::net::{Accessory, DeviceKind::*};
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.net.batteries = [("Mouse", Mouse, 7), ("Keys", Keys, 15), ("Audio", Audio, 16)].into_iter().map(|(name, kind, level)| Accessory { name: name.into(), kind, level, coarse: false }).collect();
        let low = low_devices(&st);
        assert_eq!(low.len(), 2);
        assert_ne!(device_icon(&low[0]), device_icon(&low[1]));
        let label = battery_detail(&st);
        assert!(label.contains("Mouse") && label.contains("Keys") && !label.contains("Audio"));
        st.net.batteries.drain(..2);
        assert!(low_devices(&st).is_empty());
    }

    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }
}
