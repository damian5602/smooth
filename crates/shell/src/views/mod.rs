//! What each piece of glass shows. Views only read the state; clicking returns an `Act`.
pub mod agenda;
pub mod bar;
pub mod clips;
pub mod home;
pub mod menu;
pub mod quick;
pub mod settings;
pub mod start;
pub mod switcher;
pub mod update;
pub mod welcome;
pub mod widgets;

use crate::state::*;
use crate::ui::{Ctx, Ui};
use smooth_compose::painter::Shared;

/// Parts of the state. A view is painted again only when one of its parts changed.
pub mod topic {
    pub const CLOCK: u32 = 1;
    pub const MEDIA: u32 = 1 << 1;
    pub const SOUND: u32 = 1 << 2;
    pub const NET: u32 = 1 << 3;
    pub const POWER: u32 = 1 << 4;
    pub const STATS: u32 = 1 << 5;
    pub const APPS: u32 = 1 << 6;
    pub const ICONS: u32 = 1 << 7;
    pub const NOTES: u32 = 1 << 8;
    pub const TRAY: u32 = 1 << 9;
    pub const WEATHER: u32 = 1 << 10;
    pub const AGENDA: u32 = 1 << 11;
    pub const LISTS: u32 = 1 << 12;
    pub const TIMER: u32 = 1 << 13;
    pub const SEARCH: u32 = 1 << 14;
    pub const LIMITS: u32 = 1 << 15;
    pub const GITHUB: u32 = 1 << 16;
    pub const SCREEN: u32 = 1 << 17;
    pub const WALL: u32 = 1 << 18;
    pub const EDIT: u32 = 1 << 19;
    pub const PRIVACY: u32 = 1 << 20;
    pub const PILL: u32 = 1 << 21;
    pub const VIEW: u32 = 1 << 22;
    pub const UPDATE: u32 = 1 << 23;
    pub const HISTORY_CURSOR: u32 = 1 << 25;
    pub const PLAYERS: u32 = 1 << 24;
    pub const PRINTERS: u32 = 1 << 26;
    pub const DOWNLOADS: u32 = 1 << 27;
    pub const ALL: u32 = u32::MAX;
}

/// What a surface is called, for those who cannot see it.
pub fn title(st: &State, w: &What) -> String {
    use smooth_core::i18n::tr;
    match w {
        What::Home => tr("Home").into(),
        What::Calendar => tr("Calendar").into(),
        What::Events(_) => tr("All events").into(),
        What::Event(e, ..) => agenda::accessible_title(e, st.h24()),
        What::Start => tr("Start").into(),
        What::Code => tr("Login code").into(),
        What::Clips => tr("Clipboard").into(),
        What::Shot => tr("Screenshot").into(),
        What::Update => tr("New version").into(),
        What::Quick(_) => tr("Quick settings").into(),
        What::Weather => tr("Weather").into(),
        What::Windows(id) => st.app_name(id),
        What::Carried(w) => st.wins.iter().find(|x| x.hwnd == *w).map_or(String::new(), |x| x.title.clone()),
        What::Settings(_) => tr("Settings").into(),
        What::Welcome(_) => smooth_core::APP.into(),
        What::Switcher => tr("Switch windows").into(),
        What::Menu(Menu::Uninstall(id)) => menu::question(st, id),
        What::Menu(_) => tr("Menu").into(),
        What::Tip(t) => t.clone(),
        What::Island(i) | What::Widget(i) => settings::island_name(*i).into(),
    }
}

pub fn navigation(st: &State, w: &What) -> bool {
    crate::overlay::grows_from(st, w) == Some(smooth_core::config::Island::Status)
}

pub fn panel_area(ui: &Ui, w: &What) -> smooth_core::Rect {
    let mut area = ui.p.area();
    if navigation(ui.st, w) {
        if ui.st.cfg.bar.edge == smooth_core::config::Edge::Top {
            area.cut_top(bar::NAV);
        } else {
            area.cut_bottom(bar::NAV);
        }
    }
    area
}

pub fn topics(w: &What) -> u32 {
    use smooth_core::config::Island as I;
    use topic::*;
    let status = CLOCK | NET | SOUND | POWER | WEATHER | PRIVACY;
    match w {
        What::Island(I::Pill) => PILL | MEDIA | TIMER | NOTES | ICONS | AGENDA | CLOCK | SOUND | LISTS | PRINTERS | UPDATE,
        What::Island(I::Status) => status,
        What::Island(I::Batteries) => NET | VIEW,
        What::Widget(I::Batteries) => status | VIEW,
        What::Island(I::Tray) => TRAY | ICONS,
        What::Island(I::ShowDesktop) => 0,
        What::Island(I::Apps) | What::Widget(I::Apps) => APPS | ICONS | DOWNLOADS | PRIVACY | NOTES,
        What::Island(I::Memory | I::Cpu | I::Disk | I::Network) => STATS,
        What::Widget(I::Memory | I::Disk) => STATS | ICONS,
        What::Widget(I::Cpu | I::Network) => STATS | ICONS | HISTORY_CURSOR,
        What::Island(I::Ai) | What::Widget(I::Ai) => LIMITS | CLOCK,
        What::Island(I::Github | I::Assistant) | What::Widget(I::Github | I::Assistant) => GITHUB,
        What::Island(I::Printers) | What::Widget(I::Printers) => PRINTERS | VIEW,
        What::Settings(Page::Printers) => PRINTERS | VIEW | EDIT | ICONS | UPDATE,
        What::Island(I::ScreenTime) | What::Widget(I::ScreenTime) => SCREEN | ICONS | VIEW,
        What::Island(I::Wallpaper) | What::Widget(I::Wallpaper) => WALL | ICONS,
        What::Widget(_) => VIEW,
        What::Events(_) | What::Event(..) => AGENDA | VIEW | status,
        What::Calendar => AGENDA | VIEW | status | EDIT,
        What::Home => PILL | MEDIA | PLAYERS | TIMER | NOTES | ICONS | AGENDA | CLOCK | LISTS | EDIT | VIEW | UPDATE,
        What::Start => SEARCH | ICONS | APPS | EDIT | VIEW,
        What::Code => PILL | VIEW,
        What::Clips => LISTS | ICONS | EDIT | VIEW | CLOCK,
        What::Shot => PILL | LISTS | ICONS | VIEW,
        What::Update => UPDATE | VIEW,
        What::Switcher => VIEW | ICONS | EDIT,
        What::Quick(_) => status | TRAY | ICONS | VIEW | EDIT | TIMER,
        What::Weather => status,
        What::Windows(_) => APPS | ICONS | PLAYERS | MEDIA,
        What::Carried(_) => APPS | ICONS,
        What::Menu(Menu::Players) => VIEW | MEDIA | PLAYERS,
        What::Menu(_) => VIEW,
        What::Tip(_) => 0,
        What::Settings(_) | What::Welcome(_) => VIEW | EDIT | ICONS | UPDATE,
    }
}

/// What a surface is, in two parts: the panel around the list, and the list in it. The month
/// in Home is in neither: opening it only makes the panel taller, painted in place.
pub struct Key {
    shell: String,
    content: String,
}

/// How much of a surface a change replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The same list: paint in place.
    InPlace,
    /// The same panel, another list in it: the chrome stays, only the list cross-fades. An island has no list: what is
    /// different on it cross-fades.
    Content,
    /// Another panel: the whole page cross-fades.
    Page,
}

pub fn change(old: &Key, new: &Key) -> Change {
    if old.shell != new.shell {
        Change::Page
    } else if old.content != new.content {
        Change::Content
    } else {
        Change::InPlace
    }
}

pub fn key(st: &State, w: &What, monitor: isize) -> Key {
    use smooth_core::config::Island as I;
    let (shell, content) = match w {
        What::Island(I::Pill) if st.notch_closed(monitor) => ("notch".into(), String::new()),
        What::Island(I::Pill) => (
            match st.pill() {
                Pill::Media => format!("m{}", st.track.as_ref().map_or("", |t| t.title.as_str())),
                Pill::Download => st.downloads.get(st.pill_download()).map_or_else(String::new, |d| format!("download-{}-{}", d.source, d.name)),
                Pill::Shot => format!("s{}", st.shot.map_or(0, |s| s.id)),
                Pill::Toast => st.toast.as_ref().map_or(String::new(), |t| format!("t{}{}", t.note.id, t.note.title)),
                Pill::Hint => st.hint.as_ref().map_or(String::new(), |h| format!("h{}{}", h.what, h.how)),
                p => format!("{p:?}"),
            },
            match st.keys {
                _ if st.pill() != Pill::Media => String::new(),
                Some(k) if k.monitor == monitor => "keys".into(),
                _ => {
                    if bar::singing(st) {
                        "words".into()
                    } else {
                        String::new()
                    }
                }
            },
        ),
        What::Island(i) => (format!("{i:?}"), String::new()),
        What::Event(..) => ("event".into(), String::new()),
        What::Home => ("home".into(), format!("{:?}", st.tab)),
        What::Clips => ("clips".into(), format!("{:?}", st.sort)),
        // The results are chrome, not a list, and the panel changes size: a page change.
        What::Start => (format!("start{}", st.draft(Field::Search).is_empty()), String::new()),
        What::Update => (format!("update{:?}", std::mem::discriminant(&st.update.stage)), String::new()),
        What::Settings(Page::Assistant) if st.ha.session.is_some() => ("settings".into(), format!("ha-entities-{}", st.ha.page)),
        What::Settings(Page::Assistant) if st.ha.chosen => ("settings".into(), "ha-login".into()),
        What::Settings(Page::Calendars) if !matches!(st.discovery, Discovery::Idle) => ("settings".into(), "discovery".into()),
        What::Settings(_) if !st.draft(Field::SettingsSearch).trim().is_empty() => ("settings".into(), format!("find {}", st.draft(Field::SettingsSearch))),
        What::Settings(p) => ("settings".into(), format!("{p:?}")),
        w => (format!("{w:?}"), String::new()),
    };
    Key { shell, content }
}

/// Size in units of the interface, before scaling.
pub fn size(st: &State, sh: &Shared, ctx: Ctx, w: &What) -> (f32, f32) {
    let size = match w {
        What::Island(i) => bar::size(st, sh, ctx, *i),
        What::Calendar => home::calendar_size(st, ctx),
        What::Home => home::size(st, ctx),
        What::Events(_) | What::Event(..) => agenda::size(st, sh, ctx, w),
        What::Start => start::size(st, ctx),
        What::Code => bar::CODE_SIZE,
        What::Clips => clips::size(ctx),
        What::Shot => clips::shot_size(st),
        What::Switcher => switcher::size(st, ctx),
        What::Quick(q) => quick::size(st, ctx, *q),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::size(st, ctx, w),
        What::Carried(_) => widgets::PREVIEW,
        What::Menu(m) => menu::size(st, sh, ctx, m),
        What::Tip(t) => (sh.measure(t, 12.5, 400, None).0.min(420.0).ceil() + 22.0 + if swatch(t).is_some() { 22.0 } else { 0.0 }, 30.0),
        What::Settings(_) | What::Update => (settings::W.min(ctx.w - 24.0), settings::H.min(ctx.h - 90.0)),
        What::Welcome(_) => welcome::SIZE,
    };
    if navigation(st, w) {
        (456.0_f32.max(bar::size(st, sh, ctx, smooth_core::config::Island::Status).0 + 24.), (size.1 + bar::NAV).min(ctx.h - 24.))
    } else {
        size
    }
}

/// Whether one simply takes the place of the other, as colours under a moving pointer do.
pub fn flows(a: &What, b: &What) -> bool {
    matches!((a, b), (What::Tip(a), What::Tip(b)) if swatch(a).is_some() && swatch(b).is_some())
}
/// A tip that names a colour shows it too.
fn swatch(t: &str) -> Option<smooth_core::color::Color> {
    t.starts_with('#').then(|| smooth_core::color::Color::parse(t)).flatten()
}

/// Corner radius of the glass.
pub fn radius(w: &What, h: f32) -> f32 {
    match w {
        What::Island(_) => (h / 2.0).min(24.0),
        What::Menu(_) => 18.0,
        What::Carried(_) => 15.0,
        What::Tip(_) => 11.0,
        What::Widget(_) | What::Weather | What::Windows(_) => 24.0,
        _ => 28.0,
    }
}

pub fn draw(ui: &mut Ui, w: &What) {
    draw_content(ui, w);
    if navigation(ui.st, w) {
        let y = if ui.st.cfg.bar.edge == smooth_core::config::Edge::Top { 0. } else { ui.p.area().h - bar::NAV };
        bar::navigation(ui, w, y);
    }
}

pub fn draw_content(ui: &mut Ui, w: &What) {
    match w {
        What::Island(i) => bar::draw(ui, *i),
        What::Calendar => home::draw_calendar(ui),
        What::Home => home::draw(ui),
        What::Events(_) | What::Event(..) => agenda::draw(ui, w),
        What::Start => start::draw(ui),
        What::Code => bar::code(ui),
        What::Clips => clips::draw(ui),
        What::Shot => clips::shot(ui),
        What::Update => update::draw(ui),
        What::Switcher => switcher::draw(ui),
        What::Quick(q) => quick::draw(ui, *q),
        What::Widget(_) | What::Weather | What::Windows(_) | What::Carried(_) => widgets::draw(ui, w),
        What::Menu(m) => menu::draw(ui, m),
        What::Tip(t) => {
            let mut a = ui.p.area();
            if let Some(c) = swatch(t) {
                a.cut_left(9.0);
                ui.p.fill(a.cut_left(16.0).center(16.0, 16.0), 5.0, c);
            }
            ui.center(t, a.inset(6.0, 0.0), 12.5, 400, ui.c.text)
        }
        What::Settings(p) => settings::draw(ui, *p),
        What::Welcome(n) => welcome::draw(ui, *n),
    }
}

pub use bar::singing;
/// The scrolled part, if `draw` declared one. The area is as wide as the window onto it.
pub fn body(ui: &mut Ui, w: &What) {
    match w {
        What::Home => home::body(ui),
        What::Events(_) | What::Event(..) => agenda::body(ui, w),
        What::Start => start::body(ui),
        What::Clips => clips::body(ui),
        What::Quick(q) => quick::body(ui, *q),
        What::Settings(p) => settings::body(ui, *p),
        What::Update => update::body(ui),
        What::Widget(_) | What::Weather | What::Windows(_) => widgets::body(ui, w),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_tabs_share_the_bar_and_animate_the_page() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let pages = [What::Weather, What::Quick(Quick::Main), What::Quick(Quick::Sound), What::Calendar, What::Events(DayView::Calendar)];
        for pair in pages.windows(2) {
            assert_eq!(change(&key(&st, &pair[0], 0), &key(&st, &pair[1], 0)), Change::Page);
        }
        assert!(pages.iter().all(|w| navigation(&st, w)));
        assert!(!navigation(&st, &What::Events(DayView::Home)));
        let batteries = What::Widget(smooth_core::config::Island::Batteries);
        assert!(navigation(&st, &batteries));
        st.cfg.bar.order.push(smooth_core::config::Island::Batteries);
        assert!(!navigation(&st, &batteries));
        st.cfg.bar.floating_panels = true;
        assert!(pages.iter().all(|w| !navigation(&st, w)));
    }

    #[test]
    fn only_the_list_changes_under_the_same_chrome() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let home = key(&st, &What::Home, 0);
        st.tab = Tab::Todo;
        let todo = key(&st, &What::Home, 0);
        assert_eq!(change(&home, &todo), Change::Content);
        st.month = true;
        assert_eq!(change(&todo, &key(&st, &What::Home, 0)), Change::InPlace);
        assert_eq!(change(&key(&st, &What::Settings(Page::General), 0), &key(&st, &What::Settings(Page::Look), 0)), Change::Content);
        let clips = key(&st, &What::Clips, 0);
        st.sort = smooth_core::stash::Sort::Pictures;
        assert_eq!(change(&clips, &key(&st, &What::Clips, 0)), Change::Content);
        assert_eq!(change(&key(&st, &What::Quick(Quick::Main), 0), &key(&st, &What::Quick(Quick::Wifi), 0)), Change::Page);
        assert_eq!(change(&key(&st, &What::Welcome(0), 0), &key(&st, &What::Welcome(1), 0)), Change::Page);
        assert_eq!(change(&home, &key(&st, &What::Settings(Page::General), 0)), Change::Page);
        let pill = |st: &State, monitor| key(st, &What::Island(smooth_core::config::Island::Pill), monitor);
        st.track = Some(crate::state::tests::track("player", true));
        let plain = pill(&st, 1);
        st.keys = Some(Keys { monitor: 1, width: 200.0, hold: false });
        assert_eq!((change(&plain, &pill(&st, 1)), change(&plain, &pill(&st, 2))), (Change::Content, Change::InPlace));
        // The words take the place of the title, and that of the next line is no news.
        let line = |at| smooth_core::lyrics::Line { at, text: "La".into() };
        st.lyrics = Some([line(0.0), line(1.0)].into());
        let words = pill(&st, 2);
        assert_eq!((change(&plain, &words), change(&words, &pill(&st, 1))), (Change::Content, Change::Content));
        st.track.as_mut().unwrap().position = 1.5;
        assert_eq!(change(&words, &pill(&st, 2)), Change::InPlace);
        st.timer = Some(Timer::new(60, false));
        st.pill_choice = Some((smooth_core::config::Activity::Music, 0));
        st.track.as_mut().unwrap().playing = false;
        st.keys.as_mut().unwrap().hold = true;
        assert_eq!(st.pill(), Pill::Media);
        st.keys = None;
        assert_eq!(st.pill(), Pill::Timer);
    }
}
