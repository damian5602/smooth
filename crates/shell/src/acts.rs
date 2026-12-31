//! Doing what was asked for.
use crate::app::{App, Tick};
use crate::jobs;
use crate::overlay::{grows_from, panel_owner, Slot};
use crate::state::*;
use crate::surface::{Poke, STEP};
use crate::views::topic;
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::removal::Remove;
use smooth_core::stash::StashKind;
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::toast::Click;
use smooth_core::{quickadd, Rect};
use smooth_platform::{apps, audio, clipboard, media, net, notify, power, taskbar, tray, util, wallpaper, wins};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

/// Where an action was started.
#[derive(Clone, Copy)]
pub struct At {
    pub monitor: isize,
    pub slot: Slot,
    pub from: Rect,
    pub x: f32,
    pub y: f32,
}

impl App {
    pub fn network_reader(&mut self, enabled: bool, setup: bool) {
        use crate::install::reader::{self, Kind};
        if self.st.rate_busy || enabled && !setup && (self.run.trial || self.run.hands_off || crate::win::network_fresh()) {
            return;
        }
        // The helper keeps one second of counters even when the network panel is closed.
        crate::win::network(enabled);
        self.st.rate_busy = true;
        self.st.rates = Some(vec![]);
        self.dirty |= topic::STATS | topic::VIEW;
        let link = self.link.clone();
        util::thread("network-reader", move || {
            let (configured, ok) = if enabled {
                let task = reader::task(Kind::Network, setup);
                let ok = task.as_ref().is_ok_and(|t| reader::start(t, crate::win::network_connected_or_closed).is_ok());
                (task.is_ok(), ok)
            } else {
                let removed = reader::disable(Kind::Network).is_ok();
                (!removed, removed)
            };
            link.send(jobs::Msg::NetworkReader { enabled, configured, ok });
        });
    }

    pub fn set_pawnio(&mut self, on: bool, setup: bool) {
        use crate::win::{SENSOR, SENSOR_READY};
        use std::sync::atomic::{AtomicUsize, Ordering};
        if self.st.pawnio_busy || on && (SENSOR.get() != 0 || !smooth_platform::pawnio::supported() || !smooth_platform::pawnio::installed()) {
            return;
        }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let session = NEXT.fetch_add(1, Ordering::Relaxed);
        if on {
            SENSOR.set(session);
        }
        self.st.pawnio_busy = true;
        let link = self.link.clone();
        util::thread("cpu-sensor", move || {
            use crate::install::reader;
            if on {
                let task = reader::task(reader::Kind::PawnIo, setup);
                let connected = task.as_ref().is_ok_and(|t| reader::start(t, || SENSOR_READY.load(Ordering::Relaxed) == session).is_ok());
                link.send(jobs::Msg::PawnIoStarted { configured: task.is_ok(), connected });
            } else {
                link.send(jobs::Msg::PawnIoStopped(reader::disable(reader::Kind::PawnIo).is_ok()));
            }
        });
    }

    pub fn run_dialog(&mut self) {
        self.close(false);
        util::thread("run", || {
            taskbar::run_dialog();
        });
    }
    /// Switch something of the network on or off. Answers from before that do not count.
    fn switch(&mut self, c: net::Cmd) {
        self.switched += 1;
        let _ = self.to.net.send(c);
    }
    pub fn show_desktop(&mut self) {
        self.close(false);
        if !taskbar::toggle_desktop() {
            self.say(tr("Show desktop"), tr("That did not work"));
        }
    }
    pub fn act(&mut self, a: Act, at: At) {
        // A menu is gone once something was chosen from it.
        if at.slot == Slot::Menu {
            self.close_menu();
        }
        match a {
            Act::None | Act::Slide(_) => {}
            Act::BrowserDownloads(enable) => match smooth_platform::downloads::browser::configure(enable) {
                Ok(dir) => {
                    self.set(|c| c.alerts.browser_downloads = enable);
                    if enable {
                        util::open(&dir.to_string_lossy());
                    }
                }
                Err(e) => self.say(tr("That did not work"), &e.to_string()),
            },
            Act::RevealNotch => {
                self.st.notch_open = Some(at.monitor);
                self.cancel(Tick::NotchOpen);
                self.dirty |= topic::PILL;
            }
            Act::SettingsGroup(group) => {
                self.st.settings_group = group;
                self.st.settings_nav = None;
                self.show_focus(None);
                self.hover = None;
                self.dirty |= topic::VIEW;
            }
            Act::SettingsNav(page, first) => self.scroll_settings_nav(page, first),
            Act::FindSetting(page, island, y) => {
                self.st.settings_nav = None;
                self.st.island_options = island;
                self.st.setting_scroll.set(Some(y));
                self.open(What::Settings(page), Some(at.monitor), None);
            }
            Act::Open(What::Menu(m)) => {
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if matches!(at.slot, Slot::Bar(i) if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i))) {
                    self.close(false);
                }
                self.open_menu(What::Menu(m), at.monitor, at.x, at.y)
            }
            // It must not take the keyboard from whatever the screenshot is for.
            Act::Open(What::Shot) => self.open_soft(What::Shot, at.monitor, at.from),
            Act::Open(w) => {
                if at.slot == Slot::Bar(smooth_core::config::Island::Pill) && self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Timer(_) | To::Event(_) | To::Stats)) {
                    self.dismiss(0);
                }
                let from = matches!(w, What::Windows(_)).then_some(at.from);
                self.open(w, Some(at.monitor), from)
            }
            Act::Toggle(w) => {
                if at.slot == Slot::Bar(smooth_core::config::Island::Pill) && self.panel().is_none() {
                    self.pill_target();
                }
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    if w == What::Widget(smooth_core::config::Island::Printers) {
                        let i = self.st.printers.on_bar();
                        self.st.printers.select(i);
                    }
                    let from = (self.st.cfg.bar.floating_panels && panel_owner(&w).is_some() || matches!(w, What::Widget(smooth_core::config::Island::Apps))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close if at.slot == Slot::Settings => self.close_settings(),
            Act::Close => self.close(true),
            Act::MinimizeSettings => {
                if let Some(h) = self.screen(at.monitor).and_then(|s| s.settings_hwnd()) {
                    wins::minimize(h);
                }
            }

            Act::App(id) => self.app(&id, at.monitor),
            Act::Seek(to) => {
                if let Some(t) = self.st.track.as_mut().filter(|t| t.can_seek) {
                    (t.position, t.at) = (to, Instant::now());
                    let _ = self.to.media.send(media::Cmd::Seek(to));
                    self.dirty |= topic::MEDIA;
                }
            }
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) => self.launch(id, false),
            Act::Admin(id) => self.launch(id, true),
            Act::NewWindow(id) => self.launch(id, false),
            Act::Group(first, second) => {
                let pins = self.st.pins().to_vec();
                self.set(|c| {
                    if let Some(second) = second {
                        c.bar.pins = Some(pins);
                        c.bar.group(&first, &second);
                    } else {
                        c.bar.folders.retain(|g| !g.contains(&first));
                    }
                });
            }
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id.clone());
                }
                self.set(|c| {
                    c.bar.hidden_apps.retain(|p| p != &id);
                    c.bar.pins = Some(v);
                });
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| {
                    c.bar.remove_from_folder(&id);
                    c.bar.pins = Some(v);
                });
            }
            Act::StartPin(id, on) => {
                let mut v = crate::views::start::pinned(&self.st);
                v.retain(|p| *p != id);
                if on {
                    v.push(id);
                }
                self.set(|c| c.bar.start_pins = Some(v));
            }
            Act::Uninstall(id) => {
                self.expect();
                self.close(false);
                if let Some(a) = self.st.app(&id).cloned() {
                    if matches!(a.remove, Remove::Package(_)) {
                        self.say(&tr("Uninstalling {}").replace("{}", &a.name), "");
                    }
                    jobs::uninstall(&self.link, a);
                }
            }
            Act::HideApp(id) => self.set(|c| {
                c.bar.remove_from_folder(&id);
                c.bar.hidden_apps.push(id);
            }),
            Act::ChooseIcon(id) => {
                self.close(false);
                jobs::choose_icon(&self.link, id, self.to.index.as_ref().map(|i| i.picker()));
            }
            Act::ResetIcon(id) => self.set(|c| {
                c.bar.icons.remove(&id);
            }),
            Act::CloseApp(id) => {
                for h in self.windows_of(&id, at.monitor) {
                    wins::close(h);
                }
            }
            Act::EndTask(id) => {
                let mut pids: Vec<u32> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.pid).collect();
                pids.sort_unstable();
                pids.dedup();
                let failed = pids.into_iter().filter(|p| !wins::end_task(*p)).count();
                if failed > 0 {
                    self.say(tr("Windows did not allow it"), &self.st.app_name(&id));
                }
            }
            Act::EndProcess(pid) => {
                if !wins::end_task(pid) {
                    self.say(tr("Windows did not allow it"), "");
                }
            }
            Act::Window(h) => {
                self.close(false);
                wins::activate(h);
            }
            Act::ShowDesktop => self.show_desktop(),
            Act::RunDialog => self.run_dialog(),
            Act::TaskView => {
                self.close(false);
                let link = self.link.clone();
                util::thread("task-view", move || {
                    if taskbar::task_view().is_err() {
                        link.send(jobs::Msg::TaskViewUnavailable);
                    }
                });
            }
            Act::Terminal(admin) => {
                self.expect();
                self.close(false);
                util::thread("terminal", move || {
                    let alias = std::env::var_os("LOCALAPPDATA").map(|dir| std::path::PathBuf::from(dir).join(r"Microsoft\WindowsApps\wt.exe"));
                    if let Some(wt) = alias.filter(|p| p.exists()) {
                        util::run(&wt.to_string_lossy(), "", admin);
                    } else if let Ok(root) = std::env::var("SystemRoot") {
                        util::run(&format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"), "", admin);
                    }
                });
            }
            Act::CloseWindow(h) => {
                wins::close(h);
                self.st.wins.retain(|x| x.hwnd != h);
                self.st.switch.retain(|x| *x != h);
                self.switch_all.retain(|x| *x != h);
                self.st.selected = self.st.selected.min(self.st.switch.len().saturating_sub(1));
                self.dirty |= topic::ALL;
                self.after(Tick::Windows, 200);
            }

            Act::Media(c) => {
                if c == media::Cmd::Toggle {
                    // Do not wait for the player to answer.
                    if let Some(t) = &mut self.st.track {
                        (t.position, t.at, t.playing) = (t.now(), Instant::now(), !t.playing);
                        if let Some(k) = &mut self.st.keys {
                            k.hold = true;
                        }
                        self.dirty |= topic::MEDIA;
                    }
                }
                let _ = self.to.media.send(c);
            }
            Act::Timer(s) => self.timer(Timer::new(s, false)),
            Act::Focus => self.timer(Timer::new(self.st.cfg.home.focus_minutes * 60, true)),
            Act::Stopwatch => self.timer(Timer::up(Duration::ZERO)),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    if t.paused.is_some() {
                        t.go_on();
                    } else {
                        t.paused = Some(t.left());
                    }
                }
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }
            Act::TimerStop => {
                self.st.timer = None;
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }

            Act::Join(link) => {
                if self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Event(_))) {
                    self.dismiss(0);
                }
                self.act(Act::Url(link), at);
            }
            Act::Snooze => {
                if let Some(Toast { to: To::Timer(focus), .. }) = self.st.toast {
                    self.dismiss(0);
                    self.timer(Timer::new(5 * 60, focus));
                }
            }
            Act::Tab(t) => {
                self.set_field(None);
                self.st.tab = t;

                self.dirty |= topic::VIEW;
            }
            Act::Only(key) => {
                self.st.only = key;
                self.dirty |= topic::VIEW;
            }
            Act::Paste(id) => self.paste(id),
            Act::StashCopy(id) => self.copy_item(id),
            Act::Words(path) => {
                self.close(true);
                jobs::words(&self.link, path);
            }
            Act::Sort(s) => self.sort_clips(s),
            Act::Edit(p) => self.draw_on(p),
            Act::StashPin(id) => {
                if let Some(i) = self.st.stash.items.iter_mut().find(|i| i.id == id) {
                    i.pinned ^= true;
                }
                self.forget_pictures(vec![]);
            }
            Act::StashDelete(id) => {
                let gone = self.st.stash.remove(id);
                self.forget_pictures(gone);
            }
            Act::StashClear => {
                let gone = self.st.stash.clear();
                self.forget_pictures(gone);
            }
            Act::TodoDone(i) => {
                if let Some(t) = self.st.todos.get_mut(i) {
                    t.done ^= true;
                }
                self.todos_changed();
            }
            Act::TodoDelete(i) => {
                if i < self.st.todos.len() {
                    self.st.todos.remove(i);
                }
                self.todos_changed();
            }
            Act::Agent(id) => {
                if self.st.toast.as_ref().is_some_and(|t| t.to == To::Thread(id.clone())) {
                    self.st.toast = None;
                    self.dirty |= topic::NOTES;
                }
                if let Some(link) = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::link(&r, &id)) {
                    self.act(Act::Url(link), at);
                }
            }
            Act::OpenNoticeWindow(h, pid) => {
                let Some(t) = self.st.toast.as_ref().filter(|t| t.to == To::Window(h, pid)) else { return };
                if h != 0 && pid != 0 && wins::pid(util::hwnd(h)) == pid && self.st.wins.iter().any(|w| w.hwnd == h && w.pid == pid) {
                    self.dismiss(t.note.id);
                    self.close(false);
                    wins::activate(h);
                } else {
                    self.say(tr("Not available"), "");
                }
            }
            Act::NoteOpen(id) => {
                let note = self.st.notes.iter().find(|n| n.id == id).or_else(|| self.st.toast.as_ref().map(|t| &t.note).filter(|n| n.id == id)).cloned();
                self.dismiss(id);
                let Some(mut n) = note else { return };
                match n.click.take() {
                    Some(Click::Open(l)) => self.act(Act::Url(l), at),
                    Some(Click::Electron(words)) if !n.aumid.is_empty() => {
                        let id = self.st.sender(&n);
                        self.expect();
                        self.close(false);
                        let link = self.link.clone();
                        let front = wins::foreground();
                        let open = self.st.owner.values().any(|owner| owner == &id);
                        util::thread("notification-click", move || {
                            if notify::click_electron(&n.aumid, &words) {
                                // A running client may accept a click but stay minimized. Never launch it twice.
                                if !open {
                                    return;
                                }
                                std::thread::sleep(Duration::from_secs(1));
                                if wins::foreground() != front {
                                    return;
                                }
                            }
                            link.send(jobs::Msg::Unheard(id));
                        });
                    }
                    _ if !n.aumid.is_empty() => self.show(&self.st.sender(&n)),
                    _ => {}
                }
            }
            Act::NoteDismiss(id) => self.dismiss(id),
            Act::NotesClear => {
                self.to.notes(notify::Cmd::Clear);
                self.st.notes.clear();
                self.st.chat_badges = Default::default();
                self.st.toast = None;
                self.dirty |= topic::NOTES;
            }
            Act::CopyCode => {
                if let Some(c) = self.st.code.clone() {
                    if self.copy_code(&c.digits) {
                        self.st.code = Some(Code { copied: true, until: Instant::now() + Duration::from_millis(1800), ..c });
                        self.dirty |= topic::PILL;
                    }
                }
            }

            Act::Day(d) => {
                self.st.day = d;
                self.dirty |= topic::VIEW;
            }
            Act::Forecast(n) => {
                self.st.forecast = n;
                self.dirty |= topic::VIEW;
            }
            Act::Month => {
                if self.panel() == Some(&What::Calendar) {
                    self.st.calendar_month ^= true;
                } else {
                    self.st.month ^= true;
                }
                self.dirty |= topic::VIEW;
            }
            Act::EventDelete(i) => {
                if i < self.st.own.len() {
                    self.st.own.remove(i);
                }
                self.events_changed();
            }
            Act::Field(f) => self.set_field(Some(f)),
            Act::RebuildIndex => self.rebuild_index(true),
            Act::RefreshCalendar(i) => {
                if let Some(c) = self.st.calendars.get_mut(i) {
                    c.checked = None;
                    self.later(Tick::Calendars, 0);
                }
            }
            Act::Ha(action) => self.ha_action(action),
            Act::Discover(index) => {
                let account = match index {
                    Some(i) => self.st.cfg.feeds.caldav.get(i).cloned(),
                    None => self.caldav_account(),
                };
                if let Some(a) = account {
                    self.st.calendar_request += 1;
                    self.st.discovery = Discovery::Searching(self.st.calendar_request);
                    jobs::discover(&self.link, self.st.calendar_request, a);
                    self.dirty |= topic::VIEW;
                }
            }
            Act::EndDiscovery => {
                self.st.discovery = Discovery::Idle;
                self.dirty |= topic::VIEW;
            }
            Act::Submit(f) => self.submit(f),
            Act::Result(i) => {
                if let Some(h) = self.st.results.get(i).cloned() {
                    self.act(h.act, at);
                }
            }

            Act::Session(s) => {
                self.close(false);
                self.save();
                match s {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::SignOut => util::session::sign_out(),
                    Session::Restart => util::session::restart(),
                    Session::ShutDown => util::session::shut_down(),
                }
            }

            Act::Wifi(on) => {
                self.st.net.wifi = Some(on);
                self.switch(net::Cmd::WifiPower(on));
                if on {
                    self.after(Tick::Rescan, 0);
                }
                self.dirty |= topic::NET;
            }
            Act::RefreshWifi => self.after(Tick::Rescan, 0),
            Act::Bluetooth(on) => {
                self.st.net.bluetooth = Some(on);
                self.switch(net::Cmd::BluetoothPower(on));
                self.dirty |= topic::NET;
            }
            Act::Device(id, connect) => {
                let _ = self.to.net.send(net::Cmd::Ask(id, connect));
            }
            Act::Connect(ssid, ask) => {
                if ask {
                    self.st.drafts.insert(Field::WifiPassword, TextBox::default());
                    self.st.wifi_ask = Some(ssid);
                    self.set_field(Some(Field::WifiPassword));
                    self.dirty |= topic::VIEW;
                } else {
                    self.st.wifi_ask = None;
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, None));
                }
            }
            Act::Disconnect => {
                let _ = self.to.net.send(net::Cmd::Disconnect);
            }
            Act::Output(id) => {
                self.st.sound.device.clone_from(&id);
                let _ = self.to.audio.send(audio::Cmd::Device(id));
                self.dirty |= topic::SOUND;
            }
            Act::Mixer => {
                self.st.mixer ^= true;
                let _ = self.to.audio.send(audio::Cmd::Watch(self.st.mixer));
                self.dirty |= topic::SOUND;
            }
            Act::Mute => {
                self.st.sound.muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.dirty |= topic::SOUND;
            }
            Act::MuteApp(exe, on) => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.exe == exe) {
                    s.muted = on;
                }
                let _ = self.to.audio.send(audio::Cmd::SessionMute(exe, on));
                self.dirty |= topic::SOUND;
            }
            Act::Mode(m) => {
                let _ = self.to.power.send(power::Pick::Mode(m));
                self.dirty |= topic::POWER;
            }
            Act::Plan(id) => {
                let _ = self.to.power.send(power::Pick::Plan(id));
                self.dirty |= topic::POWER;
            }

            Act::Tray(i) => {
                let again = self.tray_click.take().is_some_and(|(k, t)| k == i && t.elapsed() < tray::double_click_time());
                if !again {
                    self.tray_click = Some((i, Instant::now()));
                    self.later(Tick::TrayClick, tray::double_click_time().as_millis() as u64);
                }
                self.tray_icon(i, at, if again { tray::Click::Double } else { tray::Click::Left });
            }
            Act::TrayMenu(i) => self.tray_icon(i, at, tray::Click::Right),

            Act::Wallpaper(p) => util::thread("set wallpaper", move || {
                wallpaper::set(&p);
            }),
            Act::ScreenDay(d) => {
                self.st.screen_day = d.clamp(-59, 0);
                self.dirty |= topic::VIEW | topic::SCREEN;
            }
            Act::ShellSettings(tab) => {
                if let Some(exe) = smooth_platform::shell_modules::manager() {
                    if let Err(e) = std::process::Command::new(exe).arg("--tab").arg(tab.to_string()).spawn() {
                        eprintln!("Smooth Shell: {e}");
                    }
                }
            }
            Act::Url(u) => {
                self.expect();
                self.close(false);
                let shot = u.starts_with("ms-screenclip:");
                util::thread("open", move || {
                    if shot {
                        // Our own panel should not be in the picture.
                        std::thread::sleep(Duration::from_millis(350));
                    }
                    smooth_platform::vault::lend(&u);
                    util::open(&u);
                });
            }
            Act::Reveal(p) => {
                self.expect();
                self.close(false);
                util::thread("open", move || {
                    smooth_platform::vault::lend(&p);
                    util::reveal(&p)
                });
            }
            Act::Copy(t) => {
                if self.copy(&t) {
                    self.close(true);
                    self.say(tr("Copied"), &t);
                }
            }
            Act::Town(t) => {
                self.st.drafts.insert(Field::Town, TextBox::default());
                self.set_field(None);
                self.set(|c| c.weather.town = Some(t));
            }
            Act::IslandOptions(i) => {
                self.st.island_options = (self.st.island_options != Some(i)).then_some(i);
                self.dirty |= topic::VIEW;
            }
            Act::PrinterProtocol(protocol) => {
                if self.st.printers.protocol != protocol {
                    self.set_field(None);
                    self.st.drafts.remove(&Field::PrinterKey);
                    self.st.drafts.remove(&Field::PrinterUser);
                    self.st.printers.protocol = protocol;
                    self.st.printers.invalid = false;
                }
                self.dirty |= topic::VIEW;
            }
            Act::EditPrinter(i) => self.edit_printer(i),
            Act::OpenPrinter(i) => {
                if self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Printer { index, .. } if index == i)) {
                    self.dismiss(0);
                    let widget = What::Widget(smooth_core::config::Island::Printers);
                    self.st.printers.select(i);
                    // Opening the widget already schedules a poll.
                    if self.panel() == Some(&widget) {
                        self.later(Tick::Printers, 0);
                    }
                    self.open(widget, Some(at.monitor), None);
                }
            }
            Act::SelectPrinter(i) => {
                self.st.printers.select(i);
                self.later(Tick::Printers, 0);
                self.dirty |= topic::PRINTERS;
            }
            Act::NetworkRates(live) => {
                if self.st.rate_mode != live {
                    self.st.rate_mode = live;
                    if live && self.st.cfg.bar.network_reader {
                        self.network_reader(true, false);
                    }
                    self.later(Tick::Stats, 0);
                    self.dirty |= topic::STATS;
                }
            }
            Act::NetworkReader(on) => self.network_reader(on, true),
            Act::PawnIo(on) => {
                use smooth_platform::pawnio;
                use windows::core::{w, HSTRING};
                use windows::Win32::UI::WindowsAndMessaging::*;
                if on && !pawnio::installed() {
                    let ask = HSTRING::from(tr("Download and run the official PawnIO driver installer?"));
                    if unsafe { MessageBoxW(None, &ask, w!("Smooth · PawnIO"), MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND) } == IDYES {
                        let link = self.link.clone();
                        util::thread("pawnio-setup", move || link.send(jobs::Msg::PawnIoDriver(pawnio::install())));
                    }
                } else {
                    self.set_pawnio(on, true);
                }
                self.dirty |= topic::VIEW;
            }
            Act::ConfirmHome(on) => {
                self.st.printers.confirm = on;
                self.st.printers.feedback = None;
                self.dirty |= topic::PRINTERS;
            }
            Act::HomePrinter(i) => self.home_printer(i),
            Act::RefreshPrinters => self.later(Tick::Printers, 0),
            Act::RemovePrinter(i) => {
                self.edit_printer(None);
                self.set(|c| {
                    if i < c.bar.printers.len() {
                        c.bar.printers.remove(i);
                    }
                });
            }
            Act::Set(f) => self.set(|c| f(c)),
            Act::CounterStrike(on) => match smooth_platform::web::cs2::configure(on) {
                Ok(()) => self.set(|c| c.games.cs2 = on),
                Err(e) => self.say("Counter-Strike 2", &e.to_string()),
            },
            Act::StrictTaskbar(on) => {
                if on && !self.run.trial && !self.run.hands_off {
                    if let Err(e) = crate::install::set_autostart(true) {
                        self.say(tr("That did not work"), &e.message());
                        return;
                    }
                    self.st.autostart = true;
                }
                self.set(|c| c.general.strict_taskbar = on);
            }
            Act::Autostart(on) => {
                if let Err(e) = crate::install::set_autostart(on) {
                    self.say(tr("That did not work"), &e.message());
                }
                self.st.autostart = crate::install::autostart();
                self.dirty |= topic::VIEW;
            }
            Act::Cli(codex, enable) => {
                if let Err(e) = crate::install::cli::set(codex, enable) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.cli = [true, false].map(crate::install::cli::ready);
                self.dirty |= topic::VIEW;
            }
            Act::KeepSettings => {
                self.close(false);
                jobs::keep_settings(&self.link, self.st.cfg.clone(), self.to.index.as_ref().map(|i| i.picker()));
            }
            Act::LoadSettings => {
                self.close(false);
                jobs::load_settings(&self.link, self.to.index.as_ref().map(|i| i.picker()));
            }
            Act::Claude(to) => {
                let done = if to == Claude::Code { crate::install::claude_setup() } else { crate::install::claude_undo() };
                match &done {
                    Ok(()) if to == Claude::Code => self.say("Claude Code", tr("Connected. The limits appear after its next answer.")),
                    Ok(()) => {}
                    Err(e) => self.say(tr("That did not work"), e),
                }
                if done.is_ok() || to == Claude::Off {
                    self.set(|c| c.ai.claude = to != Claude::Off);
                }
                self.after(Tick::Limits, 0);
                self.st.claude_ready = crate::install::claude_ready();
                self.dirty |= topic::VIEW | topic::LIMITS;
            }
            Act::LookForUpdate => self.look_for_update(),
            Act::Update(version) => self.begin_update(version),
            Act::DismissUpdate(version) => {
                self.dismiss_update(version);
                if at.slot == Slot::Settings {
                    self.close_settings();
                }
            }
            Act::ColorPicker => {
                self.close(false);
                crate::pick::colour(&self.link);
            }
            Act::Quit => self.quit(),
            Act::RestartExplorer => util::thread("explorer", || {
                let mut pids: Vec<u32> = taskbar::explorer_bars().into_iter().map(wins::pid).collect();
                pids.dedup();
                for p in pids {
                    wins::end(p);
                }
                // Windows usually starts it again by itself.
                std::thread::sleep(Duration::from_secs(3));
                if taskbar::explorer_bars().is_empty() {
                    util::run("explorer.exe", "", false);
                }
            }),
        }
    }

    fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, monitor: isize) {
        let w = self.windows_of(id, monitor);
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| self.st.wins.iter().any(|x| x.hwnd == w[i] && x.minimized));
        let Some(first) = w.first().copied() else {
            return self.launch(id.to_string(), false);
        };
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                // The one at the very back comes next, so clicking again goes through all of them.
                wins::activate(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                wins::activate(first);
            }
        }
    }
    /// A click on something an app said: bring it forward. Unlike a click on its icon, this never puts it away.
    pub fn show(&mut self, id: &str) {
        // On whatever screen it is.
        let all: Vec<isize> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd).is_some_and(|o| o == id)).map(|w| w.hwnd).collect();
        let Some(w) = smooth_core::tasks::to_show(&all, self.st.active) else {
            return self.launch(id.to_string(), false);
        };
        self.close(false);
        self.poke(id, Poke::Hop(STEP));
        wins::activate(w);
    }
    fn launch(&mut self, id: String, admin: bool) {
        self.expect();
        self.close(false);
        self.starts(&id);
        util::thread("launch", move || {
            apps::launch(&id, admin);
        });
    }
    /// Files were dropped on an app: it opens them.
    pub fn open_files(&mut self, id: String, files: Vec<String>) {
        self.expect();
        self.close(false);
        self.starts(&id);
        let exe = self.st.wins.iter().find(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.exe.clone()).unwrap_or_default();
        let (link, name) = (self.link.clone(), self.st.app_name(&id));
        util::thread("open", move || {
            if !apps::open_files(&id, &exe, &files) {
                link.send(crate::jobs::Msg::NotOpened(name));
            }
        });
    }
    fn timer(&mut self, t: Timer) {
        self.st.timer = Some(t);
        self.cancel(Tick::Second);
        self.dirty |= topic::TIMER;
        if self.panel() == Some(&What::Start) {
            self.close(true);
        }
    }
    fn dismiss(&mut self, id: u32) {
        if let Some(note) = self.st.notes.iter().find(|n| n.id == id).or_else(|| self.st.toast.as_ref().map(|t| &t.note).filter(|n| n.id == id)) {
            self.st.chat_badges.dismiss(note);
        }
        if id != 0 {
            self.to.notes(notify::Cmd::Remove(id));
            self.st.notes.retain(|n| n.id != id);
        }
        if let Some(t) = self.st.toast.take_if(|t| t.note.id == id) {
            if matches!(t.to, To::Timer(_)) {
                audio::ring(false);
            }
            self.next_notice();
        }
        self.dirty |= topic::NOTES;
    }
    fn tray_icon(&mut self, i: usize, at: At, c: tray::Click) {
        // Keyboard users can have their pointer on an entirely different monitor.
        if let (Some(t), Some(screen)) = (self.st.tray.get(i).cloned(), self.screen(at.monitor)) {
            let point = |x: f32, y: f32| (screen.m.x + (x * screen.scale).round() as i32, screen.m.y + (y * screen.scale).round() as i32);
            let (x, y) = point(at.x, at.y);
            let ((left, top), (right, bottom)) = (point(at.from.x, at.from.y), point(at.from.right(), at.from.bottom()));
            // Some programs open their menu with the left button too.
            if c == tray::Click::Right || self.shown.panel.is_none() {
                self.begin_tray_menu(screen.input, t.hwnd, tray::owner_pid(&t));
            }
            tray::click(&t, c, x, y, RECT { left, top, right, bottom });
        }
    }
    pub fn copy(&self, t: &str) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        clipboard::write(self.link_host(), &clipboard::Clip::Text(t.into()))
    }
    fn copy_code(&self, t: &str) -> bool {
        self.run.hands_off || clipboard::write_secret(self.link_host(), t)
    }
    fn todos_changed(&mut self) {
        self.unsaved.todos = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    fn events_changed(&mut self) {
        self.unsaved.own = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::AGENDA;
    }

    fn caldav_account(&mut self) -> Option<smooth_core::config::CalDav> {
        let url = self.st.draft(Field::CalDavUrl).trim();
        let user = self.st.draft(Field::CalDavUser).trim();
        let Ok(account) = smooth_platform::web::caldav::account(url, user, self.st.draft(Field::CalDavPassword)) else {
            self.say(tr("Check the HTTPS calendar URL, user name and password"), "");
            return None;
        };
        self.set_field(None);
        self.st.drafts.remove(&Field::CalDavPassword);
        Some(account)
    }

    /// Enter in a field, or the button next to it.
    pub fn submit(&mut self, f: Field) {
        let text = self.st.draft(f).trim().to_string();
        let clear = |a: &mut App| {
            a.st.drafts.insert(f, TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            Field::Search | Field::Filter | Field::Clips | Field::SettingsSearch => {}
            Field::Todo | Field::Agenda => {
                let today = self.st.today();
                // On another day's page a day has to be named only to mean a different one.
                let page = if f == Field::Agenda { self.st.day } else { today };
                let Some(e) = quickadd::parse(&text, today, page) else { return };
                let day = e.day;
                match (f, e.minutes) {
                    (Field::Todo, None) => {
                        self.st.todos.push(Todo { text: e.title, done: false, day });
                        self.todos_changed();
                    }
                    (_, m) => {
                        self.st.own.push(OwnEvent { title: e.title, start: day.at(m.unwrap_or(0)) });
                        self.events_changed();
                        if f == Field::Todo {
                            self.st.day = day;
                        }
                    }
                }
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(Timer::new(s, false));
                }
            }
            Field::WifiPassword => {
                if let Some(ssid) = self.st.wifi_ask.take() {
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, Some(self.st.draft(f).to_string())));
                }
                clear(self);
                self.set_field(None);
                self.dirty |= topic::VIEW;
            }
            Field::Town => {
                if let Some(t) = self.st.towns.first().cloned() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| c.weather.town = Some(t));
                }
            }
            Field::Calendar => {
                let url = text.replacen("webcal://", "https://", 1);
                if url.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if url.starts_with("https://") {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.feeds.calendars.contains(&url) {
                            c.feeds.calendars.push(url)
                        }
                    });
                }
            }
            Field::HaUrl => self.ha_action(crate::ha::Action::Choose(self.st.draft(f).into())),
            Field::HaIds => self.set_field(Some(Field::HaToken)),
            Field::HaToken => self.ha_action(crate::ha::Action::Manual),
            Field::HaSearch => self.set_field(None),
            Field::PrinterName => self.set_field(Some(Field::PrinterUrl)),
            Field::PrinterUrl => {
                use smooth_core::config::PrinterProtocol::*;
                self.set_field(Some(match self.st.printers.protocol {
                    Prusalink | Bambu | Repetier => Field::PrinterUser,
                    Creality => Field::PrinterCamera,
                    _ => Field::PrinterKey,
                }));
            }
            Field::PrinterUser => self.set_field(Some(Field::PrinterKey)),
            Field::PrinterKey => self.set_field(Some(Field::PrinterCamera)),
            Field::PrinterCamera => self.save_printer(),
            Field::CalDavUrl => self.set_field(Some(Field::CalDavUser)),
            Field::CalDavUser => self.set_field(Some(Field::CalDavPassword)),
            Field::CalDavPassword => {
                if let Some(account) = self.caldav_account() {
                    self.st.drafts.remove(&Field::CalDavUrl);
                    self.st.drafts.remove(&Field::CalDavUser);
                    self.set(|c| c.feeds.add_caldav(account));
                }
            }
            Field::Limits => {
                // Explorer copies paths in quotes.
                let from = text.trim().trim_matches('"').to_string();
                if from.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if from.starts_with("https://") || std::path::Path::new(&from).is_file() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.ai.sources.contains(&from) {
                            c.ai.sources.push(from)
                        }
                    });
                } else if !from.is_empty() {
                    self.say(tr("There is no such file"), &from);
                }
            }
            Field::Name | Field::Font | Field::Github | Field::TorrentPort => self.set_field(None),
        }
    }
    /// Fields that hold a setting take effect when they are left.
    pub fn commit_field(&mut self) {
        let Some(f) = self.st.field else { return };
        let t = self.st.draft(f).trim().to_string();
        match f {
            Field::Name => self.set(|c| c.general.name = t),
            Field::Font => self.set(|c| c.look.font = t),
            Field::TorrentPort => {
                if let Ok(port) = t.parse::<u16>() {
                    self.set(|c| c.alerts.torrent_port = port);
                }
            }
            Field::Github => {
                // A pasted address of the profile is fine too.
                let name = t.trim_end_matches('/').rsplit(['/', '@']).next().unwrap_or("").to_string();
                self.set(|c| c.feeds.github = name)
            }
            _ => {}
        }
    }

    /// The colour under the pointer, and the click that takes it.
    pub fn picked(&mut self, p: Option<(smooth_core::color::Color, i32, i32, bool)>) {
        self.shown.picker = None;
        self.dirty |= topic::VIEW;
        let Some((c, x, y, taken)) = p else { return };
        let hex = c.hex();
        if taken {
            self.copy(&hex);
            self.keep(StashKind::Text(hex.clone()));
            self.say(tr("Copied"), &hex);
        } else {
            self.cursor_tip(hex, x, y);
        }
    }

    /// To-dos ticked off before today have done their duty.
    pub fn tidy(&mut self) {
        let today = self.st.today();
        self.st.todos.retain(|t| !(t.done && t.day < today));
        let old = self.st.now - 90 * 86400;
        self.st.own.retain(|e| e.start > old);
    }
}
