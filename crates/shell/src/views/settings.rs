//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::color::Palette;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 904.0;
const NAV_FIXED: f32 = 2. * 14. + 46. + 6. + 42. + 4.;
const NAV_ROW: f32 = 37.;
const NAV_MIN: f32 = 32.;
pub const H: f32 = NAV_FIXED + NAV_ROW * 14.;
pub const NAV: f32 = 240.0;

// A heading and the pages in its expanded group share one scroll range.
#[derive(Clone, Copy)]
pub struct NavRow {
    page: Page,
    heading: bool,
}
pub fn navigation(group: Option<Page>) -> Vec<NavRow> {
    let mut rows = Vec::with_capacity(14);
    for pages in Page::GROUPS {
        rows.push(NavRow { page: pages[0], heading: true });
        if group.is_some_and(|p| pages.contains(&p)) {
            rows.extend(pages.iter().map(|&page| NavRow { page, heading: false }));
        }
    }
    rows
}
fn heading(p: Page) -> &'static str {
    match p {
        Page::Bar => tr("Bar and islands"),
        Page::Search => tr("Panels"),
        Page::Alerts => tr("Notifications and games"),
        Page::Feeds => tr("Integrations"),
        Page::Privacy => tr("System"),
        _ => page(p).1,
    }
}

pub fn nav_range(height: f32, page: Page, scroll: Option<(Page, usize)>, nav: &[NavRow]) -> std::ops::Range<usize> {
    let n = nav.len();
    let rows = ((height - NAV_FIXED) / NAV_MIN).floor() as usize;
    if rows >= n {
        return 0..n;
    }
    let count = rows.saturating_sub(1).max(1);
    let mut first = scroll.map_or(0, |(_, i)| i.min(n - count));
    if scroll.is_none_or(|(old, _)| old != page) {
        let index = nav.iter().position(|r| !r.heading && r.page == page).or_else(|| nav.iter().position(|r| !r.heading)).unwrap_or(0);
        first = first.clamp((index + 1).saturating_sub(count), index);
    }
    first..first + count
}

const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Motion => (g::SLIDERS, tr("Motion")),
        Page::Pill => (g::PLAY, "Pill / Notch"),
        Page::Games => (g::APPS, tr("Games")),
        Page::Downloads => (g::DOWN, tr("Downloads")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Quick => (g::SLIDERS, tr("Quick settings")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Calendars => (g::CALENDAR, tr("Calendars")),
        Page::Printers => (g::PRINTER, tr("3D printers")),
        Page::Assistant => (g::HOME, "Home Assistant"),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::Shell => (g::WINDOW, "Smooth Shell"),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let searching = !ui.st.draft(Field::SettingsSearch).trim().is_empty();
    let mut field = nav.cut_top(42.).inset(0., 4.);
    if searching {
        ui.icon_button(field.cut_right(32.), g::CLOSE, tr("Clear"), Act::FindSetting(p, None, 0.));
    }
    ui.field(field, Field::SettingsSearch, tr("Search"), Some(g::SEARCH), 13.);
    nav.cut_top(4.);
    let items = navigation(ui.st.settings_group);
    let range = nav_range(a.h, p, ui.st.settings_nav, &items);
    if range.len() < items.len() {
        let mut footer = nav.cut_bottom(NAV_MIN);
        let up = footer.cut_left(34.);
        let down = footer.cut_right(34.);
        if range.start > 0 {
            ui.icon_button(up, g::UP, tr("Move up"), Act::SettingsNav(p, range.start.saturating_sub(range.len())));
        }
        if range.end < items.len() {
            ui.icon_button(down, g::DOWN, tr("Move down"), Act::SettingsNav(p, range.end.min(items.len() - range.len())));
        }
        ui.center(&format!("{}–{} / {}", range.start + 1, range.end, items.len()), footer, 12., 400, c.dim);
    }
    let row = (nav.h / range.len() as f32).min(NAV_ROW);
    for (i, item) in items.iter().enumerate().take(range.end).skip(range.start) {
        let r = nav.cut_top(row).inset(0., 1.5);
        let x = item.page;
        let mut q = r.inset(10., 0.);
        if item.heading {
            let open = items.get(i + 1).is_some_and(|next| !next.heading);
            let name = heading(x);
            let selected = Page::GROUPS.iter().any(|g| g[0] == x && g.contains(&p));
            let ink = if selected { c.accent } else { c.text };
            ui.spot(r, name, 10., Act::SettingsGroup((!open).then_some(x))).role = Role::Toggle(open);
            ui.p.icon(page(x).0, q.cut_left(18.), 15., ink);
            q.cut_left(9.);
            ui.p.icon(if open { g::DOWN } else { g::RIGHT }, q.cut_right(13.), 11., c.dim);
            if x == Page::Privacy && !open && ui.st.update.newer().is_some() {
                ui.p.circle(q.cut_right(14.).cx(), r.cy(), 3.5, c.accent);
            }
            let width = ui.p.measure(name, 13., 600);
            let font = (13. * (q.w - 3.) / width.max(1.)).clamp(11.5, 13.);
            ui.text(name, q, font, 600, ink);
            continue;
        }
        let name = match x {
            Page::General => tr("Basics"),
            Page::Look => tr("Glass"),
            _ => page(x).1,
        };
        if x == p {
            ui.out.ring = Some((r, 11.));
        }
        ui.spot(r, name, 11., Act::Open(What::Settings(x))).role = Role::Radio(x == p);
        q.cut_left(27.);
        ui.text(name, q, 13., if x == p { 600 } else { 400 }, if x == p { c.text } else { c.dim });
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 13., r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::MINIMIZE, tr("Minimize"), Act::MinimizeSettings);
    ui.text(if searching { tr("Search") } else { page(p).1 }, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List::new(ui, rect(0.0, 0.0, a.w, 1e5), true);
        if searching {
            results(&mut l);
        } else {
            rows(&mut l, p);
        }
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    let searching = !ui.st.draft(Field::SettingsSearch).trim().is_empty();
    let mut l = List::new(ui, a, false);
    if searching {
        results(&mut l);
    } else {
        rows(&mut l, p);
    }
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    index: Option<Vec<(String, Option<Island>, f32)>>,
    island: Option<Island>,
}

fn results(l: &mut List) {
    let query = l.ui.st.draft(Field::SettingsSearch).trim().to_lowercase();
    let mut found = false;
    for p in Page::all() {
        let mut scan = List::new(l.ui, rect(0., 0., l.a.w, 1e5), true);
        scan.index = Some(vec![]);
        rows(&mut scan, p);
        let mut entries = scan.index.take().unwrap();
        entries.insert(0, (page(p).1.to_owned(), None, 0.));
        if Page::GROUPS.iter().any(|g| g[0] == p) && heading(p) != page(p).1 {
            entries.insert(0, (heading(p).to_owned(), None, 0.));
        }
        for (title, island, y) in entries {
            if title.is_empty() || !query.split_whitespace().all(|word| title.to_lowercase().contains(word)) {
                continue;
            }
            found = true;
            let path = island.map_or_else(|| page(p).1.to_owned(), |i| format!("{}  ·  {}", page(p).1, island_name(i)));
            if let Some(q) = l.row(&title, &path, 24.) {
                let r = q.inset(-ROW_PAD, 0.);
                l.ui.p.icon(g::RIGHT, rect(q.right() - 20., q.y, 20., q.h), 14., l.ui.c.dim);
                l.ui.spot(r, &title, ROW_RADIUS, Act::FindSetting(p, island, y)).detail = path;
            }
        }
    }
    if !found {
        l.note(tr("Nothing matches"));
    }
}

impl<'u, 'a, 'p> List<'u, 'a, 'p> {
    fn new(ui: &'u mut Ui<'a, 'p>, a: Rect, dry: bool) -> Self {
        Self { ui, a, dry, index: None, island: None }
    }
    fn record(&mut self, title: &str) {
        if let Some(index) = &mut self.index {
            if !index.iter().any(|(s, i, _)| s == title && *i == self.island) {
                index.push((title.to_owned(), self.island, (self.a.y - 8.).max(0.)));
            }
        }
    }
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &str) {
        self.record(s);
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.record(title);
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.control(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 68.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Printers => tr("3D printers"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Batteries => tr("Batteries"),
        Island::Ai => tr("AI limits"),
        Island::Assistant => "Home Assistant",
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

/// The choice of the screen that the rest of the page is about, if it is one alone. What is looked for is found among the
/// settings for all of them.
fn only(l: &mut List) -> Option<String> {
    let st = l.ui.st;
    if st.choice().is_empty() {
        return None;
    }
    let widest = st.choice().iter().map(|d| d.name.as_str()).chain([tr("All screens")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
    l.select(tr("Settings for"), "", st.only().map_or(tr("All screens"), |d| &d.name), widest, Menu::Screens);
    st.only().filter(|_| l.index.is_none()).map(|d| d.key.clone())
}
/// Whether that screen has a bar. Returns what it is now.
fn has_bar(l: &mut List, key: &str) -> bool {
    let st = l.ui.st;
    let all: Vec<String> = st.displays.iter().map(|d| d.key.clone()).collect();
    let bars = st.cfg.bar.bars(&all.iter().map(|k| k.as_str()).collect::<Vec<_>>());
    let on = bars.iter().any(|n| all[*n] == key);
    let screen = key.to_owned();
    let toggle = Act::Set(Rc::new(move |c| c.bar.toggle_screen(&screen, &all.iter().map(|k| k.as_str()).collect::<Vec<_>>())));
    l.switch(tr("Bar on this screen"), if on && bars.len() == 1 { tr("One screen always keeps its bar") } else { "" }, on, toggle);
    on
}
fn hiding(l: &mut List, now: Hide, set: impl Fn(Hide) -> Change) {
    let items = [(tr("Never"), Hide::Never), (tr("When in the way"), Hide::Covered), (tr("Always"), Hide::Always)];
    l.pick(tr("Hide by itself"), tr("Touch the screen edge to bring it back"), &items.map(|(name, h)| (name, now == h, set(h))));
}
fn hiding_note(l: &mut List, now: Hide) {
    match now {
        Hide::Never => {}
        Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
        Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
    }
}

fn quick(l: &mut List) {
    let tiles = &l.ui.st.cfg.quick.tiles;
    for (wide, title) in [(true, tr("Wide tiles")), (false, tr("Small tiles"))] {
        l.section(title);
        let shown: Vec<Tile> = tiles.iter().copied().filter(|t| t.wide() == wide).collect();
        for (i, t) in shown.iter().enumerate() {
            tile(l, *t, Some((i > 0, i + 1 < shown.len())));
        }
        for t in Tile::ALL.iter().filter(|t| t.wide() == wide && !shown.contains(t)) {
            tile(l, *t, None);
        }
    }
    l.toggle(tr("One brightness slider for all screens"), "", l.ui.st.cfg.quick.all_screens, |c| c.quick.all_screens ^= true);
}

/// `places`: whether there is another one before and after it, if it is shown.
fn tile(l: &mut List, t: Tile, places: Option<(bool, bool)>) {
    let name = super::quick::tile(t).1;
    let Some(r) = l.card(name, "", 120.0) else { return };
    l.ui.toggle(r, ROW_PAD, ROW_RADIUS, places.is_some(), name, Act::Set(Rc::new(move |c| c.quick.toggle(t))));
    let Some((before, after)) = places else { return };
    let mut a = rect(r.right() - ROW_PAD - 122.0, r.cy() - 16.0, 68.0, 32.0);
    for (there, back, glyph, label) in [(before, true, g::UP, tr("Move up")), (after, false, g::DOWN, tr("Move down"))] {
        let b = a.cut_left(34.0).center(32.0, 32.0);
        if there {
            l.ui.icon_button(b, glyph, label, Act::Set(Rc::new(move |c| c.quick.step(t, back)))).detail = name.into();
        }
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            if cfg.general.replace_taskbar {
                l.switch(
                    tr("Strict taskbar replacement"),
                    tr("Starts at sign-in, checks all displays and restarts after a crash"),
                    cfg.general.strict_taskbar,
                    Act::StrictTaskbar(!cfg.general.strict_taskbar),
                );
            }
        }
        Page::Games => {
            l.section(tr("Games"));
            l.toggle("League of Legends", "Live Client Data API · 127.0.0.1:2999", cfg.games.league, |c| c.games.league ^= true);
            let gsi = if st.cs2.is_some() {
                use smooth_platform::web::cs2::Status;
                match st.cs2_status {
                    Status::Connecting => tr("Connecting…").to_string(),
                    Status::Disconnected => format!("{} · {} CS2", tr("Not connected"), tr("Restart")),
                    _ => tr("Connected").to_string(),
                }
            } else {
                format!("Game State Integration · {} CS2", tr("Restart"))
            };
            l.switch("Counter-Strike 2", &gsi, cfg.games.cs2, Act::CounterStrike(!cfg.games.cs2));
            l.toggle(tr("Save resources in games"), "", cfg.games.save_resources, |c| c.games.save_resources ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.record("Glass");
            l.pick(tr("Theme"), "", picks!(cfg.look.glass_theme, look.glass_theme; tr("Classic") => false, "Glass" => true));
            l.pick(tr("Colours"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                if cfg.look.glass_theme && cfg.look.glass == Glass::Wallpaper {
                    tr("Wallpaper bends at the edges")
                } else if cfg.look.glass_theme {
                    ""
                } else {
                    tr("Live blurs what is behind; wallpaper costs less")
                },
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if cfg.look.glass_theme && cfg.look.glass == Glass::Live && smooth_platform::util::win11() {
                let hint = if cfg.look.recording_glass {
                    tr("Captures the background locally. Smooth stays visible in recordings.")
                } else {
                    tr("Captures this display locally. Hides Smooth from recordings.")
                };
                l.toggle("Liquid Glass", hint, cfg.look.live_refraction, |c| c.look.live_refraction ^= true);
                l.pick(tr("Mode"), "", picks!(cfg.look.recording_glass,look.recording_glass; "GPU" => false, tr("Recording") => true));
                if cfg.look.live_refraction {
                    l.toggle(tr("Accent on background"), "", cfg.look.glass_accent, |c| c.look.glass_accent ^= true);
                    let max = cfg.look.max_glass_fps();
                    let fps = cfg.look.glass_fps.min(max);
                    if let Some(mut q) = l.row("FPS", &format!("30 – {max}"), 350.) {
                        l.ui.right(&fps.to_string(), q.cut_right(48.), 13., 600, l.ui.c.text);
                        l.ui.slider(q.cut_right(300.).center(300., 28.), (fps as f32 - 30.) / (max - 30) as f32, "FPS", Slide::GlassFps);
                    }
                }
            }
            let preview = l.a.cut_top(84.).inset(0., 4.);
            if !l.dry {
                let c = l.ui.c;
                let other = if (c.accent.hsl().0 - c.good.hsl().0).abs() < 55. { smooth_core::color::rgb(0x9586ef) } else { c.good };
                l.ui.p.fill_gradient(preview, 16., &[(0.49, c.accent), (0.51, other)], true);
                let mut sample = preview.inset(18., 12.);
                if cfg.look.glass == Glass::Solid || !st.look.transparency {
                    l.ui.p.fill(sample, 22., c.solid);
                } else {
                    let spread = 0.01 + cfg.look.blur as f32 * 0.0025;
                    l.ui.p.fill_gradient(sample, 22., &[(0.5 - spread, c.accent), (0.5 + spread, other)], true);
                    l.ui.p.fill_gradient(sample, 22., &[(0., c.tint.0), (1., c.tint.1)], false);
                }
                l.ui.p.stroke(sample, 22., 1., c.rim);
                sample = sample.inset(18., 0.);
                l.ui.p.icon(g::BRUSH, sample.cut_left(26.), 17., c.text);
                l.ui.text(tr("Live preview"), sample, 14., 600, c.text);
                l.ui.right(&st.clock(minutes(st.now)), sample, 14., 600, c.text);
            }
            for (name, value, label, act) in [
                (tr("Transparency"), 1. - cfg.look.tint / Palette::MAX_TINT, (100. * (1. - cfg.look.tint)).round() as u8, Slide::Tint),
                (tr("Blur"), cfg.look.blur as f32 / 100., cfg.look.blur, Slide::Blur),
                (tr("Reflections"), cfg.look.reflections as f32 / 100., cfg.look.reflections, Slide::Reflections),
            ] {
                if act == Slide::Reflections && !cfg.look.glass_theme {
                    continue;
                }
                if let Some(mut q) = l.row(name, "", 267.) {
                    let c = l.ui.c;
                    l.ui.right(&smooth_core::i18n::percent(label), q.cut_right(58.), 13., 600, c.text);
                    l.ui.slider(q.cut_right(200.).center(200., 28.), value, name, act);
                }
            }
            if !st.look.transparency || cfg.look.glass == Glass::Solid {
                l.note(tr("Transparency is off"));
            }
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
        }
        Page::Motion => {
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            if let Some(key) = only(l) {
                if has_bar(l, &key) {
                    let (now, all) = (cfg.bar.hide_on(&key), cfg.bar.hide);
                    // What is like on the other screens goes on following them.
                    hiding(l, now, |h| {
                        let key = key.clone();
                        Rc::new(move |c: &mut Config| c.bar.on_screen(&key, |s| s.hide = (h != all).then_some(h)))
                    });
                    hiding_note(l, now);
                } else {
                    return;
                }
                l.section(tr("On the bar of this screen"));
                for i in cfg.bar.islands().filter(|i| *i != Island::Pill && (*i != Island::Tray || !cfg.bar.tray_pins.is_empty())) {
                    let (on, key) = (cfg.bar.is_on(i, &key), key.clone());
                    let act = Act::Set(Rc::new(move |c: &mut Config| {
                        c.bar.on_screen(&key, |s| {
                            s.without.retain(|x| *x != i);
                            s.without.extend(on.then_some(i));
                        })
                    }));
                    l.switch(island_name(i), "", on, act);
                }
                return;
            }

            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.toggle(island_name(Island::Status), tr("Show on the bar"), cfg.bar.show_status, |c| c.bar.show_status ^= true);
            l.toggle(tr("Manual island positions"), tr("Keep apps centered and place other islands anywhere on the bar"), cfg.bar.free_layout, |c| c.bar.free_layout ^= true);
            l.toggle(tr("Switch desktops"), tr("Mouse wheel over the bar"), cfg.bar.wheel_desktops, |c| c.bar.wheel_desktops ^= true);
            l.toggle(&format!("{} · {}", tr("Volume"), tr("Mouse wheel over the bar")), &format!("{} · {}", tr("Pill"), island_name(Island::Status)), cfg.bar.wheel_volume, |c| {
                c.bar.wheel_volume ^= true
            });
            l.toggle(tr("Lock island positions"), tr("Prevent islands from being dragged"), cfg.bar.locked, |c| c.bar.locked ^= true);
            if cfg.bar.free_layout && !cfg.bar.positions.is_empty() {
                l.button(tr("Reset island positions"), "", tr("Reset"), Act::Set(Rc::new(|c| c.bar.positions.clear())));
            }
            l.note(if cfg.bar.locked {
                tr("Islands are locked. Unlock them above to move them.")
            } else if cfg.bar.free_layout {
                tr("Drag any island anywhere along the bar. Apps stay centered.")
            } else {
                tr("Drag islands along the bar to arrange them.")
            });
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed()) {
                let on = cfg.bar.order.contains(&i);
                let expanded = st.island_options == Some(i);
                let name = island_name(i);
                if let Some(r) = l.card(name, "", 160.0) {
                    let mut q = r.inset(ROW_PAD, 0.0);
                    let c = l.ui.c;
                    l.ui.p.icon(if expanded { g::UP } else { g::DOWN }, q.cut_right(18.0), 12.0, c.dim);
                    q.cut_right(10.0);
                    let label = if on { tr("On") } else { tr("Off") };
                    l.ui.right(label, q.cut_right(135.0), 12.5, 500, if on { c.accent } else { c.dim });
                    let spot = l.ui.spot(r, name, ROW_RADIUS, Act::IslandOptions(i));
                    spot.role = Role::Toggle(expanded);
                    spot.detail = label.into();
                }
                if !expanded && l.index.is_none() {
                    continue;
                }
                let collapsed = l.a;
                l.island = Some(i);
                let (x, width) = (l.a.x, l.a.w);
                l.a.x += 18.0;
                l.a.w -= 18.0;
                if i != Island::Tray {
                    l.switch(tr("Show on the bar"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
                }
                match i {
                    Island::Batteries => l.toggle(tr("Low battery"), "≤ 15%", cfg.bar.low_battery, |c| c.bar.low_battery ^= true),
                    Island::Tray => l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray))),
                    Island::Cpu => {
                        l.toggle(tr("Show chart on the bar"), "", cfg.bar.cpu_chart, |c| c.bar.cpu_chart ^= true);
                        if smooth_platform::pawnio::supported() {
                            let pending = l.ui.st.pawnio_busy;
                            let connected = crate::win::SENSOR.get() != 0;
                            let hint = if pending {
                                tr("Connecting…")
                            } else if cfg.bar.pawnio && connected {
                                tr("Connected")
                            } else {
                                tr("Task Scheduler requires one-time administrator approval")
                            };
                            l.switch("PawnIO · AMD Tctl", hint, cfg.bar.pawnio, if pending { Act::None } else { Act::PawnIo(!cfg.bar.pawnio) });
                            if cfg.bar.pawnio && !pending && !connected {
                                l.button("PawnIO", tr("Not connected"), tr("Set up"), Act::PawnIo(true));
                            }
                        }
                        l.toggle(tr("Show GPU next to CPU"), "", cfg.bar.gpu, |c| c.bar.gpu ^= true);
                    }
                    Island::Network => {
                        let hint = if st.rate_busy { tr("Connecting…") } else { tr("Task Scheduler requires one-time administrator approval") };
                        l.switch(tr("Live app speeds"), hint, cfg.bar.network_reader, if st.rate_busy { Act::None } else { Act::NetworkReader(!cfg.bar.network_reader) });
                    }
                    Island::Disk => l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity)),
                    Island::Printers => l.button(name, tr("Every 30 s, every 5 s while open"), tr("Open settings"), Act::Open(What::Settings(Page::Printers))),
                    Island::Ai => l.button(name, "", tr("Open settings"), Act::Open(What::Settings(Page::Ai))),
                    Island::Assistant => l.button(name, "", tr("Open settings"), Act::Open(What::Settings(Page::Assistant))),
                    Island::Github => l.button(name, "", tr("Open settings"), Act::Open(What::Settings(Page::Feeds))),
                    _ => {}
                }
                (l.a.x, l.a.w) = (x, width);
                if l.index.is_some() {
                    l.a = collapsed;
                }
                l.island = None;
            }
            l.section(tr("Apps"));
            l.toggle(tr("Task view"), "Win + Tab", cfg.bar.task_view, |c| c.bar.task_view ^= true);
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Quick => quick(l),
        Page::Pill => {
            l.pick(tr("Appearance"), "", picks!(cfg.bar.notch,bar.notch; tr("Pill")=>false,"Notch"=>true));
            if cfg.bar.notch || l.index.is_some() {
                l.section("Notch");
                for (title, value, min, max, unit, slide) in [
                    (tr("Drop width"), cfg.bar.drop_width, 30, 120, "px", Slide::DropWidth),
                    (tr("Drop height"), cfg.bar.drop_height, 8, 24, "px", Slide::DropHeight),
                    (tr("Open on hover"), cfg.bar.notch_delay_ms, 0, 600, "ms", Slide::NotchDelay),
                    (tr("Hide by itself"), cfg.bar.notch_hide_ms, 100, 1500, "ms", Slide::NotchHide),
                ] {
                    if let Some(mut q) = l.row(title, "", 300.) {
                        l.ui.right(&format!("{value} {unit}"), q.cut_right(75.), 13., 600, l.ui.c.text);
                        l.ui.slider(q.cut_right(220.).center(220., 28.), (value - min) as f32 / (max - min) as f32, title, slide);
                    }
                }
                l.toggle(tr("Motion"), "Notch", cfg.bar.notch_motion, |c| c.bar.notch_motion ^= true);
                l.toggle(tr("Dot on the drop"), "", cfg.bar.drop_dot, |c| c.bar.drop_dot ^= true);
                l.toggle(tr("Shadow under the drop"), "", cfg.bar.drop_shadow, |c| c.bar.drop_shadow ^= true);
            }
            l.section(tr("Pill"));
            l.toggle(tr("Shadow under the pill"), "", cfg.bar.pill_shadow, |c| c.bar.pill_shadow ^= true);
            l.toggle(tr("Small changes"), tr("Caps Lock, Num Lock and another sound output show for a moment"), cfg.bar.changes, |c| c.bar.changes ^= true);
            l.toggle(tr("How far the song is"), tr("A thin line at the bottom of the pill"), cfg.bar.progress, |c| c.bar.progress ^= true);
            l.toggle(tr("Lyrics"), tr("Title and artist of what plays go to lrclib.net"), cfg.bar.lyrics, |c| c.bar.lyrics ^= true);
            l.note(tr("Lyrics come from lrclib.net, also only if you switch them on. It is told the title and the artist of each song, once."));
            if cfg.home.media {
                l.toggle(tr("Keys for the music"), tr("Previous, pause and next while you point at the pill"), cfg.bar.keys, |c| c.bar.keys ^= true);
            }

            if !cfg.bar.notch {
                l.toggle(tr("Open on hover"), "550 ms", cfg.bar.pill_hover, |c| c.bar.pill_hover ^= true);
            }
            l.section(tr("Activity priority"));
            for (n, item) in cfg.bar.priorities.iter().enumerate() {
                let name = match item {
                    Activity::Timer => tr("Timer"),
                    Activity::Music => tr("Music"),
                    Activity::Printing => tr("3D printers"),
                    Activity::Downloads => tr("Downloads"),
                };
                if let Some(mut q) = l.row(name, "", 90.) {
                    for (to, icon, label) in [(n + 1, g::DOWN, tr("Move down")), (n.wrapping_sub(1), g::UP, tr("Move up"))] {
                        let b = q.cut_right(38.).center(32., 32.);
                        if to < cfg.bar.priorities.len() {
                            l.ui.icon_button(b, icon, label, Act::Set(Rc::new(move |c| c.bar.priorities.swap(n, to)))).detail = name.to_owned();
                        }
                    }
                }
            }
        }
        Page::Home => {
            l.section(tr("Calendar"));
            l.pick(tr("Remind before events"), tr("Minutes"), picks!(cfg.home.remind_minutes, home.remind_minutes; tr("Off") => 0, "5" => 5, "10" => 10, "15" => 15, "30" => 30, "60" => 60));
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Timer and focus"));
            l.toggle(tr("Ring when the time is up"), "", cfg.home.ring, |c| c.home.ring ^= true);
            l.pick(tr("Quick timers"), tr("Minutes"), picks!(cfg.home.timers, home.timers; "3 · 10" => [3, 10], "5 · 15" => [5, 15], "10 · 30" => [10, 30], "20 · 60" => [20, 60]));
            l.pick(tr("Focus"), tr("Minutes"), picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
            l.pick(tr("Break after focus"), tr("Starts by itself"), picks!(cfg.home.break_minutes, home.break_minutes; tr("Off") => 0, "5" => 5, "10" => 10, "15" => 15));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            let provider = if cfg.search.builtin_index { tr("Built-in file index") } else { tr("Windows search index") };
            l.toggle(tr("Find files"), provider, cfg.search.files, |c| c.search.files ^= true);
            if cfg.search.files {
                l.toggle(tr("Built-in file index"), tr("Local file and folder names, encrypted on disk"), cfg.search.builtin_index, |c| c.search.builtin_index ^= true);
                if cfg.search.builtin_index {
                    let status = if st.index.scanning { tr("Indexing… {}") } else { tr("Indexed items: {}") };
                    let note = if st.index.incomplete {
                        tr("Some drives need a manual refresh")
                    } else if st.index.save_failed {
                        tr("Could not save the index")
                    } else {
                        ""
                    };
                    let value = st.index.estimate().map_or_else(|| st.index.count.to_string(), |p| format!("≈{}", smooth_core::i18n::percent(p)));
                    l.button(&status.replace("{}", &value), note, tr("Refresh"), Act::RebuildIndex);
                }
            }
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Downloads => {
            l.toggle(tr("Downloads"), "Steam · Epic Games · Heroic", cfg.alerts.downloads, |c| c.alerts.downloads ^= true);
            if cfg.alerts.downloads || l.index.is_some() {
                l.field("qBittorrent", tr("Local Web UI port (0 disables)"), Field::TorrentPort, "8080");
                l.toggle("Firefox", tr("Downloads without an extension"), cfg.alerts.firefox_downloads, |c| c.alerts.firefox_downloads ^= true);
                l.toggle("Chrome · Edge · Brave · Opera · Opera GX", tr("Downloads without an extension"), cfg.alerts.chromium_downloads, |c| c.alerts.chromium_downloads ^= true);
                l.switch(tr("Browser downloads"), "Chrome · Edge (Native Messaging)", cfg.alerts.browser_downloads, Act::BrowserDownloads(!cfg.alerts.browser_downloads));
            }
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("High temperature"), "CPU ≥ 90 °C · GPU ≥ 85 °C", cfg.alerts.heat, |c| c.alerts.heat ^= true);
            l.toggle(tr("Resource spikes"), "CPU +25 pp · RAM +512 MiB", cfg.alerts.spikes, |c| c.alerts.spikes ^= true);
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("CLI");
            for (i, name) in ["Codex CLI", "Claude Code"].iter().enumerate() {
                let on = st.cli[i];
                l.switch(name, if i == 0 { "hooks.json · /hooks" } else { "settings.json · /hooks" }, on, Act::Cli(i == 0, !on));
            }
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S, Win+X"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + X", tr("System tools")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Calendars => calendars(l),
        Page::Printers => printers(l),
        Page::Assistant => assistant(l),
        Page::Feeds => {
            l.section(tr("Weather"));
            if cfg.weather.town.is_some() {
                l.toggle(tr("Air quality"), tr("With °C by the European index, with °F by the American one"), cfg.weather.air, |c| c.weather.air ^= true);
            }
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.button(tr("Calendars"), "ICS · CalDAV", tr("Open settings"), Act::Open(What::Settings(Page::Calendars)));
            l.section(tr("Accounts"));
            let status = if st.ha_session.as_ref().is_some_and(|s| s.denied()) {
                tr("Access denied")
            } else if st.ha_query.is_some() {
                tr("Connecting…")
            } else if st.assistant.is_some() {
                tr("Connected")
            } else if cfg.feeds.assistant.is_some() {
                tr("Connection failed")
            } else {
                ""
            };
            l.button("Home Assistant", status, tr("Open settings"), Act::Open(What::Settings(Page::Assistant)));
            if let Some(a) = &cfg.feeds.assistant {
                l.button(tr("Edit entities"), &a.url, tr("Edit"), Act::Ha(crate::ha::Action::Edit));
            }
            l.section("GitHub");
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.button(tr("Settings in a file"), tr("Accounts, calendars and printers stay on this PC"), tr("Save…"), Act::KeepSettings);
            l.button(tr("Settings from a file"), tr("Takes the place of what is set now"), tr("Load…"), Act::LoadSettings);
            // Things can also be dragged there while copying is not remembered.
            l.pick(
                tr("Forget copied things after"),
                tr("What you keep stays"),
                picks!(cfg.feeds.forget_days, feeds.forget_days; tr("Never") => 0, tr("1 day") => 1, tr("1 week") => 7, tr("1 month") => 30),
            );

            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::Shell => {
            l.section("Smooth Shell");
            if smooth_platform::shell_modules::manager().is_some() {
                l.button(tr("General"), "Desktop · Task View · File Picker · Arke · Argus", tr("Open"), Act::ShellSettings(0));
                l.button(tr("Appearance"), "Glass", tr("Open"), Act::ShellSettings(1));
                l.button(tr("Version"), "GitHub", tr("Open"), Act::ShellSettings(2));
                l.button(tr("Start with Windows"), "Smooth Shell · Explorer", tr("Open"), Act::ShellSettings(3));
            } else {
                l.button("damian5602/smooth-shell", "GitHub", tr("Open"), Act::Url("https://github.com/damian5602/smooth-shell".into()));
            }
        }
        Page::About => {
            l.section(smooth_core::APP);
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), "GitHub · damian5602/smooth", cfg.general.updates, |c| c.general.updates ^= true);
            l.button(tr("See what is new"), "damian5602/smooth", tr("Open"), Act::Open(What::Update));
            l.button(
                tr("Original project"),
                "Smooth 0.6.0 · fursonek/smooth · Smooth contributors",
                "GitHub",
                Act::Url("https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f".into()),
            );
            l.button("damian5602/smooth", "Plyline · PawnIO", "GitHub", Act::Url("https://github.com/damian5602/smooth#credits".into()));
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

const SWATCHES: [&str; 8] = ["#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows"];
    let mut x = q.right();
    for hex in choices.iter().chain(&SWATCHES).rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn calendar_error(error: CalendarError) -> &'static str {
    match error {
        CalendarError::Access => tr("Access denied"),
        CalendarError::Missing => tr("Address not found"),
        CalendarError::Network => tr("Connection failed"),
        CalendarError::Invalid => tr("Invalid calendar"),
    }
}

fn dav_label(a: &CalDav) -> String {
    let path = a.url.split('?').next().unwrap_or_default().trim_end_matches('/');
    let name = if a.name.is_empty() { path.rsplit('/').next().unwrap_or(path) } else { &a.name };
    format!("{name} · {}", a.user)
}

fn printers(l: &mut List) {
    let st = l.ui.st;
    let m = &st.printers;
    let all = &st.cfg.bar.printers;
    let on = st.cfg.bar.order.contains(&Island::Printers);
    l.switch(tr("Show on the bar"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|&i| i != Island::Printers) } else { c.bar.order.push(Island::Printers) })));
    l.toggle(tr("Hide when no printer is connected"), "", st.cfg.bar.hide_offline_printers, |c| c.bar.hide_offline_printers ^= true);
    l.section(m.editing.and_then(|i| all.get(i)).map_or(tr("Add a printer"), |p| p.name.as_str()));
    use PrinterProtocol::*;
    let protocol = m.protocol;
    let widest = PrinterProtocol::ALL.iter().map(|p| l.ui.p.measure(p.label(), 13., 600)).fold(0., f32::max);
    l.select(tr("Connection"), "", protocol.label(), widest + 18., Menu::PrinterProtocol);
    l.field(tr("Printer name"), "", Field::PrinterName, "3D");
    let hint = match protocol {
        Moonraker => "http://printer.local:7125",
        Octoprint => "http://octopi.local",
        Bambu => "192.168.1.50",
        Creality => "192.168.1.50:9999",
        Repetier => "http://printer.local:3344",
        _ => "http://printer.local",
    };
    l.field(tr("Printer address"), "", Field::PrinterUrl, hint);
    match protocol {
        Prusalink => l.field(tr("User name"), "Digest", Field::PrinterUser, "maker"),
        Bambu => l.field(tr("Serial number"), "", Field::PrinterUser, "Bambu Lab"),
        Repetier => l.field(tr("Printer ID"), "Slug", Field::PrinterUser, tr("Automatic")),
        _ => {}
    }
    if protocol != Creality {
        let kept = m
            .editing
            .and_then(|i| all.get(i))
            .is_some_and(|p| !p.sealed.is_empty() && p.protocol == protocol && p.user == st.draft(Field::PrinterUser).trim() && p.url == st.draft(Field::PrinterUrl).trim());
        let label = match protocol {
            Bambu => tr("LAN access code"),
            Duet => tr("Password"),
            Prusalink if !st.draft(Field::PrinterUser).trim().is_empty() => tr("Password"),
            _ => tr("API key"),
        };
        l.field(
            label,
            tr("Encrypted by Windows for this user"),
            Field::PrinterKey,
            if kept {
                "••••••"
            } else if protocol == Bambu {
                ""
            } else {
                tr("Optional")
            },
        );
    }
    l.field(tr("Camera URL"), "JPEG · MJPEG", Field::PrinterCamera, if protocol == Prusalink { tr("Optional") } else { tr("Automatic") });
    if m.invalid {
        l.note(tr("Check the printer name, address and credentials."));
    }
    if let Some(mut q) = l.row("", "", 280.0) {
        let b = q.cut_right(132.0);
        l.ui.button(b.center(b.w, 32.0), Some(g::PRINTER), tr("Connect"), Kind::Primary, Act::Submit(Field::PrinterCamera));
        if m.editing.is_some() {
            l.ui.button(q.cut_right(112.0).center(106.0, 32.0), None, tr("Cancel"), Kind::Quiet, Act::EditPrinter(None));
        }
    }
    if !all.is_empty() {
        l.button(tr("3D printers"), tr("Every 30 s, every 5 s while open"), tr("Refresh"), Act::RefreshPrinters);
    }
    for (i, p) in all.iter().enumerate() {
        let mut status = m.label(i).to_owned();
        if let Some(v) = m.reports.get(&i).and_then(|r| r.progress) {
            status.push_str(&format!(" · {}", super::bar::percent(v)));
        }
        let detail = format!("{} · {} · {}", status, p.protocol.label(), p.url);
        if let Some(mut q) = l.row(&p.name, &detail, 94.0) {
            l.ui.icon_button(q.cut_right(38.0).center(34.0, 34.0), g::DELETE, tr("Remove"), Act::RemovePrinter(i)).detail = p.name.clone();
            l.ui.icon_button(q.cut_right(38.0).center(34.0, 34.0), g::EDIT, tr("Edit"), Act::EditPrinter(Some(i))).detail = p.name.clone();
        }
    }
}

fn assistant(l: &mut List) {
    use crate::ha::Action as A;
    use smooth_platform::web::assistant::Error;
    let st = l.ui.st;
    let setup = &st.ha;
    let back = Act::Open(What::Settings(Page::Feeds));
    if let Some(error) = setup.error {
        l.note(match error {
            Error::Denied => tr("Access denied"),
            Error::Failed => tr("Connection failed"),
            Error::Timeout => tr("Sign-in timed out"),
        });
    }
    if setup.job.is_some() && !setup.scanning {
        l.button("Home Assistant", tr("Connecting…"), tr("Cancel"), Act::Ha(A::Start));
        if setup.browser {
            l.note(tr("Complete sign-in in your browser."));
        }
        return;
    }
    if let Some(session) = &setup.session {
        let ids = &session.account().entities;
        l.button(&format!("3 / 3   ·   {}", tr("Entities")), &session.account().url, tr("Back"), Act::Ha(A::Start));
        let status = format!("{} / 6", ids.len());
        if ids.is_empty() {
            l.note(tr("Choose up to six entities. The first appears on the bar."));
        } else {
            l.button(tr("Show on the bar"), &status, tr("Apply"), Act::Ha(A::Save));
        }
        for (i, id) in ids.iter().enumerate() {
            let name = setup.entities.iter().find(|e| &e.id == id).map_or(id.as_str(), |e| e.name.as_str());
            if let Some(mut r) = l.row(&format!("{}. {name}", i + 1), id, 118.) {
                l.ui.icon_button(r.cut_right(36.), g::DELETE, tr("Remove"), Act::Ha(A::Toggle(id.clone()))).detail = name.into();
                let down = r.cut_right(36.);
                if i + 1 < ids.len() {
                    l.ui.icon_button(down, g::DOWN, tr("Move down"), Act::Ha(A::Move(i, i + 1))).detail = name.into();
                }
                if i > 0 {
                    l.ui.icon_button(r.cut_right(36.), g::UP, tr("Move up"), Act::Ha(A::Move(i, i - 1))).detail = name.into();
                }
            }
        }
        if ids.len() == 6 {
            return;
        }
        let query = st.draft(Field::HaSearch).trim().to_lowercase();
        let hits: Vec<_> = setup.entities.iter().filter(|e| !ids.contains(&e.id) && (query.is_empty() || e.id.contains(&query) || e.name.to_lowercase().contains(&query))).collect();
        l.field(tr("Search"), &format!("{} {}", tr("Found:"), hits.len()), Field::HaSearch, "sensor.room");
        const SIZE: usize = 10;
        let last = hits.len().saturating_sub(1) / SIZE;
        let page = setup.page.min(last);
        if last > 0 {
            l.choose(
                &format!("{} / {}", page + 1, last + 1),
                "",
                &[(tr("Previous").into(), false, Act::Ha(A::EntityPage(page.saturating_sub(1)))), (tr("Next").into(), false, Act::Ha(A::EntityPage((page + 1).min(last))))],
            );
        }
        if hits.is_empty() {
            l.note(tr("Nothing matches"));
        }
        for e in hits.into_iter().skip(page * SIZE).take(SIZE) {
            l.button(&e.name, &format!("{}   ·   {}", e.id, e.value), tr("Add"), Act::Ha(A::Toggle(e.id.clone())));
        }
        return;
    }
    let url = st.draft(Field::HaUrl).trim().trim_end_matches('/');
    if !setup.chosen {
        l.button(&format!("1 / 3   ·   {}", tr("Server")), "Home Assistant", tr("Back"), back);
        if let Some(a) = &st.cfg.feeds.assistant {
            l.button(tr("Edit entities"), &a.url, tr("Edit"), Act::Ha(A::Edit));
        }
        if setup.scanning {
            l.note(tr("Refreshing…"));
        } else {
            let status = if setup.servers.is_empty() && st.cfg.feeds.assistant.is_some() {
                String::new()
            } else if setup.servers.is_empty() {
                tr("Nothing found").to_owned()
            } else {
                format!("{} {}", tr("Found:"), setup.servers.len())
            };
            l.button("Zeroconf · mDNS", &status, tr("Refresh"), Act::Ha(A::Scan));
            for (name, url) in &setup.servers {
                l.button(name, url, tr("Choose"), Act::Ha(A::Choose(url.clone())));
            }
        }
        l.field("URL", "HTTPS · HTTP (LAN IPv4)", Field::HaUrl, "https://…");
        if !url.is_empty() {
            l.button("Home Assistant", url, tr("Continue"), Act::Ha(A::Choose(url.into())));
        }
        if let Some(a) = &st.cfg.feeds.assistant {
            l.button("Home Assistant", &a.url, tr("Remove"), Act::Ha(A::Remove));
        }
        return;
    }
    l.button(&format!("2 / 3   ·   {}", tr("Connection")), url, tr("Back"), Act::Ha(A::Start));
    let plain = url.starts_with("http://");
    if plain {
        l.switch(tr("Allow local HTTP"), tr("The token will travel unencrypted."), setup.http, Act::Ha(A::AllowHttp));
    }
    let saved = st.cfg.feeds.assistant.as_ref().is_some_and(|a| a.url == url);
    if plain && !setup.http {
        return;
    }
    if saved {
        l.button(tr("Entities"), url, tr("Edit"), Act::Ha(A::Existing));
    }
    l.button("Home Assistant", tr("Open in the browser"), tr("Sign in"), Act::Ha(A::Login));
    l.switch(tr("Manual setup"), tr("API key"), setup.advanced, Act::Ha(A::Advanced));
    if !setup.advanced {
        return;
    }
    l.field(tr("API key"), tr("Encrypted by Windows for this user"), Field::HaToken, "••••");
    l.field("Entity ID", "1–6", Field::HaIds, "sensor.room, light.hall");
    l.button("Home Assistant", url, tr("Connect"), Act::Ha(A::Manual));
}

fn calendars(l: &mut List) {
    let st = l.ui.st;
    if !matches!(st.discovery, Discovery::Idle) {
        l.button(tr("Calendars on this account"), tr("Choose which calendars to add"), tr("Back"), Act::EndDiscovery);
        match &st.discovery {
            Discovery::Searching(_) => l.note(tr("Connecting…")),
            Discovery::Finished(Err(error)) => {
                l.section(calendar_error(*error));
                l.note(tr("Check the CalDAV address, user name and app password."));
            }
            Discovery::Finished(Ok(found)) => {
                if found.is_empty() {
                    l.note(tr("No event calendars found at this address."));
                }
                let label = tr("Add");
                let width = (l.ui.p.measure(label, 13.0, 600) + 32.0).max(80.0);
                for a in found {
                    let name = dav_label(a);
                    let added = st.cfg.feeds.caldav.iter().any(|old| old.user == a.user && old.url.trim_end_matches('/') == a.url.trim_end_matches('/'));
                    let host = short_url(&a.url);
                    let sub = if added { tr("Already added") } else { &host };
                    if let Some(mut q) = l.row(&name, sub, width + 32.0) {
                        let add = q.cut_right(width);
                        l.ui.p.circle(q.right() - 15.0, q.cy(), 6.0, super::agenda::marker(l.ui.c, a.color));
                        if added {
                            l.ui.p.icon(g::CHECK, add, 15.0, l.ui.c.good);
                        } else {
                            let account = a.clone();
                            let action = Act::Set(Rc::new(move |c| c.feeds.add_caldav(account.clone())));
                            l.ui.button(add.center(width, 32.0), None, label, Kind::Normal, action).detail = name;
                        }
                    }
                }
            }
            Discovery::Idle => {}
        }
        return;
    }
    if !st.calendars.is_empty() {
        l.note(tr("Hidden calendars still refresh. Only visible calendars appear in the agenda and on the bar."));
        for (i, calendar) in st.calendars.iter().enumerate() {
            calendar_card(l, i, calendar);
        }
    }
    l.section("ICS");
    l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
    l.section("CalDAV");
    l.field(tr("CalDAV URL"), tr("HTTPS address of the account or calendar"), Field::CalDavUrl, "https://…");
    l.field(tr("User name"), "", Field::CalDavUser, tr("User name"));
    l.field(tr("App password"), tr("Encrypted by Windows for this user"), Field::CalDavPassword, tr("Password"));
    l.button(tr("Calendars on this account"), tr("Choose which calendars to add"), tr("Find calendars"), Act::Discover(None));
    l.button(tr("Direct calendar URL"), tr("Add a single read-only calendar"), tr("Connect"), Act::Submit(Field::CalDavPassword));
}

fn calendar_card(l: &mut List, i: usize, calendar: &Calendar) {
    let r = l.a.cut_top(180.0).inset(0.0, 4.0);
    if l.dry {
        return;
    }
    let ui = &mut l.ui;
    let st = ui.st;
    let c = ui.c;
    let data = &calendar.data;
    let pref = st.cfg.feeds.settings(&calendar.key);
    let name = match &calendar.source {
        CalendarSource::Ics(url) => {
            let name = if data.name.is_empty() { format!("{} · {}", i + 1, short_url(url)) } else { data.name.clone() };
            format!("{name} · ICS")
        }
        CalendarSource::Dav(a) => format!("{} · CalDAV", dav_label(a)),
    };
    ui.p.fill(r, ROW_RADIUS, c.card);
    let mut area = r.inset(ROW_PAD, 6.0);
    let mut top = area.cut_top(38.0);
    let toggle = top.cut_right(118.0);
    ui.p.circle(top.x + 5.0, top.cy(), 5.0, super::agenda::marker(c, pref.color.or(calendar.color())));
    top.cut_left(18.0);
    ui.text(&name, top, 14.0, 600, c.text);
    ui.text(tr("Show"), toggle, 13.0, 400, c.dim);
    let key = calendar.key.clone();
    let toggle_index = ui.out.spots.len();
    ui.toggle(
        toggle,
        0.0,
        12.0,
        pref.visible,
        &format!("{} · {name}", tr("Show")),
        Act::Set(Rc::new(move |c| {
            c.feeds.calendar_settings.entry(key.clone()).or_default().visible ^= true;
        })),
    );
    let mut row = area.cut_top(38.0);
    let mut button = |label: &str, action: Act| {
        let w = ui.p.measure(label, 12.5, 600) + 24.0;
        ui.button(row.cut_right(w).center(w, 30.0), None, label, Kind::Normal, action).detail = name.clone();
        row.cut_right(7.0);
    };
    let key = calendar.key.clone();
    button(
        tr("Remove"),
        Act::Set(Rc::new(move |c| {
            c.feeds.calendar_settings.remove(&key);
            if i < c.feeds.calendars.len() {
                c.feeds.calendars.remove(i);
            } else if i - c.feeds.calendars.len() < c.feeds.caldav.len() {
                c.feeds.caldav.remove(i - c.feeds.calendars.len());
            }
        })),
    );
    if matches!(calendar.source, CalendarSource::Dav(_)) {
        button(tr("Account calendars"), Act::Discover(Some(i - st.cfg.feeds.calendars.len())));
    }
    if calendar.pending.is_none() {
        button(tr("Refresh"), Act::RefreshCalendar(i));
    }
    let (mut status, dot) = if calendar.pending.is_some() || calendar.checked.is_none() {
        (tr("Connecting…").to_string(), c.accent)
    } else if let Some(error) = data.error {
        (calendar_error(error).to_string(), if data.synced.is_some() { c.warn } else { c.bad })
    } else {
        (tr("Connected").to_string(), c.good)
    };
    if let Some(time) = data.synced {
        let day = smooth_core::date::Date::of(time);
        let date = if day == st.today() { String::new() } else { format!("{} ", day.key()) };
        let clock = st.clock(minutes(time));
        let last = if data.error.is_some() { tr("Cached {}") } else { tr("Last sync {}") };
        status = format!("{status} · {}", last.replace("{}", &format!("{date}{clock}")));
    }
    ui.p.circle(row.x + 4.0, row.cy(), 3.5, dot);
    row.cut_left(15.0);
    ui.text(&status, row, 12.5, 400, c.dim);
    ui.out.spots[toggle_index].detail = status;
    let mut line = area.cut_top(44.0);
    let width = (line.w * 0.61).min(350.0);
    let options = line.cut_right(width).center(width, 34.0);
    let label = tr("Refresh interval (min)");
    ui.text(label, line, 13.0, 400, c.dim);
    let items: Vec<_> = CALENDAR_INTERVALS
        .iter()
        .map(|&minutes| {
            let key = calendar.key.clone();
            (minutes.to_string(), pref.minutes == minutes, Act::Set(Rc::new(move |c| c.feeds.calendar_settings.entry(key.clone()).or_default().minutes = minutes)))
        })
        .collect();
    let start = ui.out.spots.len();
    ui.segments(options, &items);
    for spot in &mut ui.out.spots[start..] {
        spot.detail = format!("{label} · {name}");
    }

    let label = tr("Calendar colour");
    let mut line = area.cut_top(40.0);
    let mut colors = line.cut_right(width);
    ui.text(label, line, 13.0, 400, c.dim);
    let auto = colors.cut_left(116.0).center(112.0, 30.0);
    let key = calendar.key.clone();
    let action = Act::Set(Rc::new(move |c| c.feeds.calendar_settings.entry(key.clone()).or_default().color = None));
    let s = ui.button(auto, None, tr("Automatic"), if pref.color.is_none() { Kind::Normal } else { Kind::Quiet }, action);
    s.role = Role::Radio(pref.color.is_none());
    s.detail = format!("{label} · {name}");
    for (hex, r) in SWATCHES.iter().zip(colors.columns(SWATCHES.len(), 0.0)) {
        let color = smooth_core::ics::color(hex);
        let on = color == pref.color;
        ui.p.circle(r.cx(), r.cy(), 9.5, super::agenda::marker(c, color));
        if on {
            ui.p.ring(r.cx(), r.cy(), 12.5, 1.8, 1.0, c.text, c.text);
        }
        let key = calendar.key.clone();
        let action = Act::Set(Rc::new(move |c| c.feeds.calendar_settings.entry(key.clone()).or_default().color = color));
        let s = ui.spot(r.center(r.w, 30.0), hex, 12.0, action);
        s.role = Role::Radio(on);
        s.detail = format!("{label} · {name}");
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_shows_all_pages_or_scrolls_to_them_at_high_dpi() {
        let mut all = Vec::new();
        for page in Page::all() {
            assert!(!all.contains(&page));
            all.push(page);
            let rows = navigation(Some(page));
            let active = rows.iter().position(|r| !r.heading && r.page == page).unwrap();
            let n = rows.len();
            assert_eq!(rows.iter().filter(|r| r.heading).count(), 7);
            for height in [H, 620., 768. / 1.25 - 90., 720. / 1.5 - 90., 768. / 2. - 90.] {
                let first = nav_range(height, page, None, &rows);
                assert!(first.contains(&active));
                let controls = if first.len() < n { NAV_MIN } else { 0. };
                assert!(first.len() as f32 * NAV_MIN + controls <= height - NAV_FIXED);
                let last = nav_range(height, page, Some((page, usize::MAX)), &rows);
                assert_eq!(last.end, n);
                assert_eq!(last.len(), first.len());
            }
        }
        assert_eq!(navigation(None).len(), 7);
    }
}
