//! Right-click menus.
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::i18n::tr;
use smooth_core::rect;
use smooth_core::removal::{self, Remove};
use smooth_core::stash::StashKind;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
fn items(st: &State, monitor: isize, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    match m {
        Menu::Group(id) => st
            .tasks
            .iter()
            .filter(|t| t.pinned && &t.id != id && !st.cfg.bar.folders.iter().any(|g| g.contains(&t.id)))
            .map(|t| i(g::ADD, &st.app_name(&t.id), Act::Group(id.clone(), Some(t.id.clone()))))
            .collect(),
        Menu::Folder(id) => {
            let mut v: Vec<_> =
                st.folder(id, monitor).into_iter().flatten().filter(|p| st.tasks.iter().any(|t| t.pinned && t.id == **p)).map(|p| i(g::APPS, &st.app_name(p), Act::App(p.clone()))).collect();
            v.push(None);
            if st.tasks.iter().any(|t| t.pinned && !st.cfg.bar.folders.iter().any(|g| g.contains(&t.id))) {
                v.push(i(g::ADD, tr("Add"), Act::Open(What::Menu(Menu::Group(id.clone())))));
            }
            v.push(i(g::UNPIN, &format!("{} · {}", tr("Remove"), tr("Folder")), Act::Group(id.clone(), None)));
            v
        }
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = vec![];
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            if t.is_some_and(|t| t.pinned) && st.tasks.iter().any(|other| other.pinned && &other.id != id && !st.cfg.bar.folders.iter().any(|g| g.contains(&other.id))) {
                v.push(i(g::FOLDER, tr("Folder"), Act::Open(What::Menu(Menu::Group(id.clone())))));
            }
            v.push(if st.cfg.bar.icons.contains_key(id) { i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())) } else { i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())) });
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) {
                    v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
                }
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))]
        }
        Menu::Bar => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Smooth"), Act::Open(What::Update)), None];
            }
            v.extend([
                i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General))),
                i(g::APPS, tr("What is on the bar"), Act::Open(What::Settings(Page::Bar))),
                i(
                    g::LOCK,
                    if st.cfg.bar.locked { tr("Unlock island positions") } else { tr("Lock island positions") },
                    Act::Set(std::rc::Rc::new(|c: &mut smooth_core::config::Config| c.bar.locked ^= true)),
                ),
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url("taskmgr.exe".into())),
                if smooth_platform::shell_modules::session() {
                    smooth_platform::shell_modules::manager().and_then(|p| i(g::SETTINGS, "Smooth Shell", Act::Url(p.to_string_lossy().into_owned())))
                } else {
                    i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer)
                },
                None,
                i(g::CLOSE, tr("Quit"), Act::Quit),
            ]);
            v
        }
        Menu::Players => {
            use smooth_platform::media::Cmd;
            let picked = st.track.as_ref().and_then(|t| t.picked);
            let mut rows = vec![i(if picked.is_none() { g::CHECK } else { NONE }, tr("Automatic"), Act::Media(Cmd::Select(None))), None];
            for (index, p) in st.players.iter().enumerate() {
                let mut name = st.player_name(&p.app);
                if st.players.iter().filter(|other| other.app == p.app).count() > 1 {
                    name.push_str(&format!(" #{}", index + 1));
                }
                let glyph = if picked == Some(p.key) {
                    g::CHECK
                } else if p.playing {
                    g::PLAY
                } else {
                    NONE
                };
                rows.push(i(glyph, &name, Act::Media(Cmd::Select(Some(p.key)))));
            }
            rows
        }
        Menu::PrinterProtocol => smooth_core::config::PrinterProtocol::ALL.iter().map(|&p| i(if p == st.printers.protocol { g::CHECK } else { NONE }, p.label(), Act::PrinterProtocol(p))).collect(),
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::System => {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            let tool = |name| Act::Url(format!(r"{root}\System32\{name}"));
            vec![
                i(g::APPS, tr("Installed apps"), Act::Url("ms-settings:appsfeatures".into())),
                i(g::BOLT, tr("Power settings"), Act::Url("ms-settings:powersleep".into())),
                i(g::TEXT, tr("Event Viewer"), tool("eventvwr.msc")),
                i(g::INFO, tr("System"), Act::Url("ms-settings:about".into())),
                i(g::CPU, tr("Device Manager"), tool("devmgmt.msc")),
                i(g::NETWORK, tr("Network settings"), Act::Url("ms-settings:network".into())),
                i(g::DISK, tr("Disk Management"), tool("diskmgmt.msc")),
                i(g::SCREEN, tr("Computer Management"), tool("compmgmt.msc")),
                i(g::CODE, tr("Terminal"), Act::Terminal(false)),
                i(g::SHIELD, tr("Terminal (Admin)"), Act::Terminal(true)),
                None,
                i(g::SPEED, tr("Task Manager"), tool("taskmgr.exe")),
                i(g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
                i(g::FOLDER, tr("File Explorer"), Act::Url(format!(r"{root}\explorer.exe"))),
                i(g::SEARCH, tr("Search"), Act::Open(What::Start)),
                i(g::WINDOW, tr("Run"), Act::RunDialog),
                None,
                i(g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
                i(g::HIDE, tr("Show desktop"), Act::ShowDesktop),
            ]
        }
        Menu::Screens => {
            let now = st.only().map(|d| &d.key);
            let line = |key: Option<&String>, label: &str| i(if now == key { g::CHECK } else { NONE }, label, Act::Only(key.cloned()));
            [line(None, tr("All screens"))].into_iter().chain(st.choice().iter().map(|d| line(Some(&d.key), &d.name))).collect()
        }
        Menu::Power => vec![
            i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
            i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep)),
            i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
            None,
            i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
            i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
        ],
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))]);
                    if st.reads == Some(true) {
                        v.push(i(g::TEXT, tr("Copy the text in it"), Act::Words(p.clone())));
                    }
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

fn columns(m: &Menu) -> usize {
    if *m == Menu::Language {
        3
    } else {
        1
    }
}

fn row_height(ctx: Ctx, items: &[Option<Item>]) -> f32 {
    let count = items.iter().flatten().count().max(1) as f32;
    let room = ctx.h - crate::layout::STRIP - 26.0 - (items.len() as f32 - count) * GAP;
    (room / count).floor().clamp(20.0, ROW)
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    let v = items(st, ctx.monitor, m);
    let w = v.iter().flatten().map(|i| sh.measure(&i.label, 13.0, if i.glyph == QUESTION { 600 } else { 400 }, None).0 - if i.glyph == QUESTION { 28.0 } else { 0.0 });
    let cols = columns(m);
    let w = w.fold(if cols > 1 { 0.0 } else { 120.0 }, f32::max).min(320.0);
    let first = &v[..v.len().div_ceil(cols)];
    let row = row_height(ctx, first);
    ((w.ceil() + 54.0) * cols as f32 + 14.0, first.iter().map(|i| if i.is_some() { row } else { GAP }).sum::<f32>() + 14.0)
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    let c = ui.c;
    let mut area = ui.p.area().inset(7.0, 7.0);
    let items = items(ui.st, ui.ctx.monitor, m);
    let n = items.len().div_ceil(columns(m));
    let row = row_height(ui.ctx, &items[..n]);
    let width = area.w / columns(m) as f32;
    let mut a = area;
    for (index, i) in items.into_iter().enumerate() {
        if index % n == 0 {
            a = area.cut_left(width);
        }
        let Some(i) = i else {
            let r = a.cut_top(GAP);
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        let r = a.cut_top(row);
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        if let Act::App(id) = &i.act {
            ui.picture(&IconRef::App(id.clone()), r.inset(9., 0.).cut_left(20.).center(20., 20.));
        }
        ui.spot(r, &i.label, 11.0, i.act);
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE && !matches!(m, Menu::Folder(_)) {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}
