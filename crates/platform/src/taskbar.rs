//! Hiding the Windows taskbar, and always being able to bring it back.
//!
//! Before anything is hidden the original state is written to a file. As long as that file
//! exists the taskbar is ours to restore: on exit, by the guard process, or on the next start.
use crate::util::data_dir;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTogglePattern, UIA_TogglePatternId};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn note() -> PathBuf {
    data_dir().join("taskbar.txt")
}

/// Explorer's taskbars. The tray host of this app has the same class name and must not be touched.
pub fn explorer_bars() -> Vec<HWND> {
    bars(false)
}

fn bars(visible_only: bool) -> Vec<HWND> {
    let mut out = vec![];
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                after = Some(h);
                if visible_only && !IsWindowVisible(h).as_bool() {
                    continue;
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != GetCurrentProcessId() && crate::util::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\explorer.exe")) {
                    out.push(h);
                }
            }
        }
    }
    out
}

// Commands of Explorer's taskbar. Microsoft does not document the numbers. The official ways look for the first taskbar and may find
// ours, or end in a message that no program can open this.
const RUN: usize = 401;
const SHOW_DESKTOP: usize = 407;

fn command(bar: HWND, id: usize) -> bool {
    unsafe { PostMessageW(Some(bar), WM_COMMAND, WPARAM(id), LPARAM(0)).is_ok() }
}
/// Hide all windows, or bring back those that were hidden. Explorer keeps track of them.
pub fn toggle_desktop() -> bool {
    crate::shell_modules::switcher("--desktop") || explorer_bars().first().is_some_and(|b| command(*b, SHOW_DESKTOP))
}
fn task_view_button() -> Result<IUIAutomationElement> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::*;

    let bar = explorer_bars().into_iter().next().ok_or_else(|| Error::from(E_FAIL))?;
    unsafe {
        // The hidden taskbar's UI Automation tree starts at its XAML bridge.
        let bridge = FindWindowExW(Some(bar), None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None)?;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = ui.ElementFromHandle(bridge)?;
        let condition = ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("TaskViewButton"))?;
        root.FindFirst(TreeScope_Descendants, &condition)
    }
}
/// Toggle Explorer's own Task View button on a COM worker, even while the taskbar is hidden.
pub fn task_view() -> Result<()> {
    if crate::shell_modules::switcher("") {
        return Ok(());
    }
    unsafe { task_view_button()?.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle() }
}

fn task_view_rect(r: RECT, m: &crate::util::Monitor, top: bool, height: i32) -> Option<RECT> {
    if height <= 0 || height >= m.h || r != (RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h }) {
        return None;
    }
    let strip = strip_rect(m, top, height);
    Some(if top { RECT { top: strip.bottom, ..r } } else { RECT { bottom: strip.top, ..r } })
}

/// Task View sits above even topmost windows. Leave room for Smooth on each screen it covers.
/// Explorer destroys these windows when Task View closes.
pub fn fit_task_view(front: isize, screens: &[(crate::util::Monitor, i32)], top: bool) -> Result<bool> {
    use crate::{util, wins};
    unsafe {
        // Win+Tab can activate the window before it is shown. The button can report it before activation.
        let until = Instant::now() + Duration::from_millis(250);
        while wins::foreground() != front || !IsWindowVisible(util::hwnd(front)).as_bool() {
            if Instant::now() >= until || !wins::exists(front) {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // Match Explorer's localised button name so Alt+Tab and other shell surfaces stay untouched.
        let name = task_view_button()?.CurrentName()?.to_string();
        if name.is_empty() || wins::foreground() != front || !wins::explorer_island(front) || wins::title(front) != name {
            return Ok(false);
        }
        let owner = wins::pid(util::hwnd(front));
        let title = HSTRING::from(name);
        let mut after = None;
        let mut fitted = false;
        while let Ok(h) = FindWindowExW(None, after, w!("XamlExplorerHostIslandWindow"), &title) {
            after = Some(h);
            let mut r = RECT::default();
            if wins::pid(h) != owner || !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
                continue;
            }
            if let Some(q) = screens.iter().find_map(|(m, height)| task_view_rect(r, m, top, *height)) {
                fitted |= SetWindowPos(h, None, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_ok();
            }
        }
        Ok(fitted)
    }
}
/// Open the window that runs a command, and bring it to the front. Waits for it, so not for the interface.
pub fn run_dialog() -> bool {
    if crate::shell_modules::switcher("--run") {
        return true;
    }
    let Some(bar) = explorer_bars().first().copied() else { return false };
    let mut explorer = 0;
    unsafe { GetWindowThreadProcessId(bar, Some(&mut explorer)) };
    let dialogs = || {
        let (mut out, mut after) = (vec![], None);
        while let Ok(h) = unsafe { FindWindowExW(None, after, w!("#32770"), None) } {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid == explorer && unsafe { IsWindowVisible(h) }.as_bool() {
                out.push(h);
            }
            after = Some(h);
        }
        out
    };
    let before = dialogs();
    if !command(bar, RUN) {
        return false;
    }
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(20));
        if let Some(h) = dialogs().into_iter().find(|h| !before.contains(h)) {
            crate::util::foreground(h);
            return true;
        }
    }
    false
}

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, ..Default::default() }
}
fn set_state(state: u32) {
    if let Some(h) = explorer_bars().first() {
        let mut d = data(*h);
        d.lParam = LPARAM(state as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Watch {
    Off,
    WaitingForExplorer,
    Watching,
}

/// Whoever asks Explorer for something waits for its answer, and on some computers that takes very long. So a thread
/// of its own does the asking, one thing after the other, and the interface never stands still for it.
fn ask(what: impl FnOnce(&mut Watch) + Send + 'static) {
    type Job = Box<dyn FnOnce(&mut Watch) + Send>;
    static ASKER: OnceLock<Sender<Job>> = OnceLock::new();
    let asker = ASKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        crate::util::thread("taskbar", move || {
            let mut watch = Watch::Off;
            while let Ok(job) = rx.recv() {
                job(&mut watch);
                let mut next = Instant::now() + Duration::from_secs(1);
                while watch != Watch::Off {
                    let wait = next.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        match rx.recv_timeout(wait) {
                            Ok(job) => {
                                job(&mut watch);
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => (),
                        }
                    }
                    if watch == Watch::WaitingForExplorer {
                        watch = hide_once(true);
                    } else {
                        cover();
                    }
                    next = Instant::now() + Duration::from_secs(1);
                }
            }
        });
        tx
    });
    let _ = asker.send(Box::new(what));
}
/// Wait until all that was asked so far is done, but not for longer than that.
pub fn finish(time: Duration) -> bool {
    let (tx, rx) = channel();
    ask(move |_| {
        let _ = tx.send(());
    });
    let since = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Timeout) if since.elapsed() < time => unsafe {
                // Explorer may be waiting for one of our windows itself. This lets them answer, and nothing else.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
            },
            Err(_) => return false,
        }
    }
}

/// It is being given back, so nobody may hide it again.
static RETURNED: AtomicBool = AtomicBool::new(false);

pub fn hidden() -> bool {
    note().exists()
}
pub fn hide(strict: bool, done: impl FnOnce() + Send + 'static) {
    ask(move |watch| {
        *watch = hide_once(strict);
        done();
    });
}

fn hide_once(strict: bool) -> Watch {
    if crate::shell_modules::session() && explorer_bars().is_empty() {
        return Watch::Off;
    }
    // At logon an absent Explorer would report a bogus initial auto-hide state.
    if strict && !hidden() && explorer_bars().is_empty() {
        return Watch::WaitingForExplorer;
    }
    let state = (!hidden()).then(|| unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32);
    if state.is_some_and(|s| smooth_core::store::write_atomic(&note(), s.to_string().as_bytes()).is_err()) {
        return Watch::Off;
    }
    RETURNED.store(false, SeqCst);
    cover();
    set_state(ABS_AUTOHIDE);
    cover();
    if strict {
        Watch::Watching
    } else {
        Watch::Off
    }
}
/// Hide what Explorer has shown again.
pub fn cover() {
    if RETURNED.load(SeqCst) || !hidden() {
        return;
    }
    for h in bars(true) {
        // Never block the interface on an unresponsive Explorer.
        unsafe {
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
    }
}
/// After Explorer restarted: its new taskbar knows nothing of the old one.
pub fn cover_again() {
    cover();
    ask(|_| {
        if !RETURNED.load(SeqCst) && hidden() {
            set_state(ABS_AUTOHIDE);
            cover();
        }
    });
}
/// Put everything back, without waiting for Explorer longer than that. The guard does what is not done by then.
pub fn give_back(time: Duration) {
    ask(|watch| {
        *watch = Watch::Off;
        restore();
    });
    if !time.is_zero() {
        finish(time);
    }
}
/// Put everything back. Safe to call at any time, from any process, but it waits for Explorer.
pub fn restore() {
    crate::tray::return_tasks();
    let Ok(t) = std::fs::read_to_string(note()) else { return };
    let bars = explorer_bars();
    if bars.is_empty() {
        // Explorer is not running; it will start with a visible taskbar and the note stays for later.
        return;
    }
    RETURNED.store(true, SeqCst);
    let show = || {
        for h in &bars {
            unsafe {
                let _ = ShowWindowAsync(*h, SW_SHOWNA);
            }
        }
    };
    show();
    set_state(t.trim().parse().unwrap_or(ABS_ALWAYSONTOP));
    // Not before Explorer has answered. If it never does, there still is something for the guard to go by.
    let _ = std::fs::remove_file(note());
    // Another copy that is still running may have hidden it in the meantime.
    show();
}

/// A taskbar that hides itself can come back stuck in view, until the pointer passes over it.
/// Called once things have calmed down after `restore`.
pub fn settle() {
    let stuck = || unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        explorer_bars().into_iter().any(|h| {
            let mut r = RECT::default();
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let ok = IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool();
            let s = m.rcMonitor;
            let inside = (r.right.min(s.right) - r.left.max(s.left)).max(0) * (r.bottom.min(s.bottom) - r.top.max(s.top)).max(0);
            // In use, or meant to be there: not stuck.
            ok && inside * 2 > (r.right - r.left) * (r.bottom - r.top) && !PtInRect(&r, p).as_bool()
        })
    };
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(HWND::default())) } as u32;
    if state & ABS_AUTOHIDE != 0 && !hidden() && stuck() {
        set_state(ABS_ALWAYSONTOP);
        set_state(state);
    }
}

/// The screen-edge rectangle a strip reserves on `m`.
pub fn strip_rect(m: &crate::util::Monitor, top: bool, height: i32) -> RECT {
    let h = height.max(0);
    let (from, to) = if top { (m.y, m.y + h) } else { (m.y + m.h - h, m.y + m.h) };
    RECT { left: m.x, top: from, right: m.x + m.w, bottom: to }
}

/// Whether `work` (`left, top, right, bottom`) still overlaps the reserved edge strip.
pub fn strip_uncovered(work: (i32, i32, i32, i32), m: &crate::util::Monitor, top: bool, height: i32) -> bool {
    if height <= 0 {
        return false;
    }
    if top {
        work.1 < m.y + height
    } else {
        work.3 > m.y + m.h - height
    }
}

/// Current work area of `monitor` as `(left, top, right, bottom)`.
pub fn work_area(monitor: isize) -> Option<(i32, i32, i32, i32)> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(HMONITOR(monitor as _), &mut info).as_bool() }.then(|| {
        let r = info.rcWork;
        (r.left, r.top, r.right, r.bottom)
    })
}

/// Reserves a strip along the screen edge, so maximised windows do not go under the bar.
const RESERVE: PCWSTR = w!("Smooth.WorkArea.1");
pub struct Strip {
    hwnd: isize,
    standalone: bool,
}
impl Strip {
    pub fn new(hwnd: isize, message: u32) -> Strip {
        if crate::shell_modules::session() && explorer_bars().is_empty() {
            return Strip { hwnd, standalone: true };
        }
        ask(move |_| {
            let mut d = data(crate::util::hwnd(hwnd));
            d.uCallbackMessage = message;
            unsafe { SHAppBarMessage(ABM_NEW, &mut d) };
        });
        Strip { hwnd, standalone: false }
    }
    pub fn set(&self, m: &crate::util::Monitor, top: bool, height: i32) {
        if self.standalone {
            // Recovery owns the reservation and can undo it even if the bar crashes.
            let value = if top { -height } else { height };
            let _ = unsafe { SetPropW(crate::util::hwnd(self.hwnd), RESERVE, Some(HANDLE(value as isize as _))) };
            return;
        }
        let rc = strip_rect(m, top, height);
        let edge = if top { ABE_TOP } else { ABE_BOTTOM };
        let hwnd = self.hwnd;
        ask(move |_| {
            let mut d = data(crate::util::hwnd(hwnd));
            d.uEdge = edge;
            d.rc = rc;
            // No ABM_QUERYPOS: the bar's place is fixed, only the reservation matters.
            unsafe { SHAppBarMessage(ABM_SETPOS, &mut d) };
        });
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        let h = self.hwnd;
        if self.standalone {
            let _ = unsafe { RemovePropW(crate::util::hwnd(h), RESERVE) };
            return;
        }
        ask(move |_| {
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut data(crate::util::hwnd(h))) };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "shows the real desktop twice, run with Smooth replacing the taskbar"]
    fn show_desktop_minimizes_and_restores_a_window() {
        unsafe {
            let h = CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), w!("Smooth test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 80, 80, 240, 100, None, None, None, None).unwrap();
            let settle = || {
                let until = Instant::now() + Duration::from_millis(800);
                while Instant::now() < until {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            settle();
            for minimized in [true, false] {
                assert!(toggle_desktop());
                settle();
                assert_eq!(IsIconic(h).as_bool(), minimized);
            }
            DestroyWindow(h).unwrap();
        }
    }

    #[test]
    fn strip_rect_and_work_area_check_top_and_bottom() {
        let m = crate::util::Monitor { id: 1, name: String::new(), x: -1920, y: 120, w: 1920, h: 1200, scale: 1.0, primary: false };
        let bottom = strip_rect(&m, false, 60);
        assert_eq!((bottom.left, bottom.top, bottom.right, bottom.bottom), (-1920, 1260, 0, 1320));
        let top = strip_rect(&m, true, 60);
        assert_eq!((top.left, top.top, top.right, top.bottom), (-1920, 120, 0, 180));

        // Full monitor work area leaves the strip uncovered.
        assert!(strip_uncovered((-1920, 120, 0, 1320), &m, false, 60));
        assert!(strip_uncovered((-1920, 120, 0, 1320), &m, true, 60));
        // Exact reservation or extra space reserved by another bar is covered.
        assert!(!strip_uncovered((-1920, 120, 0, 1260), &m, false, 60));
        assert!(!strip_uncovered((-1920, 120, 0, 1200), &m, false, 60));
        assert!(!strip_uncovered((-1920, 180, 0, 1320), &m, true, 60));
        assert!(!strip_uncovered((-1920, 220, 0, 1320), &m, true, 60));
        assert!(!strip_uncovered((-1920, 120, 0, 1320), &m, false, 0));
    }
    #[test]
    fn task_view_leaves_room_once_on_the_right_monitor() {
        let m = crate::util::Monitor { id: 2, name: String::new(), x: -1920, y: 120, w: 1920, h: 1200, scale: 1.5, primary: false };
        let full = RECT { left: -1920, top: 120, right: 0, bottom: 1320 };
        let bottom = task_view_rect(full, &m, false, 87).unwrap();
        assert_eq!(bottom, RECT { bottom: 1233, ..full });
        assert_eq!(task_view_rect(full, &m, true, 87), Some(RECT { top: 207, ..full }));
        assert_eq!(task_view_rect(bottom, &m, false, 87), None);
        assert_eq!(task_view_rect(RECT { left: 0, right: 1920, ..full }, &m, false, 87), None);
        assert_eq!(task_view_rect(full, &m, false, m.h), None);
    }
    #[test]
    #[ignore = "opens and dismisses Windows Task View, run with Smooth replacing the taskbar"]
    fn task_view_opens_over_smooth() {
        check_task_view(false);
    }
    #[test]
    #[ignore = "press Win+Tab when prompted with --nocapture, run with Smooth replacing the taskbar"]
    fn win_tab_leaves_room_for_smooth() {
        check_task_view(true);
    }
    fn check_task_view(keyboard: bool) {
        let toggle = || {
            let (tx, rx) = channel();
            crate::util::thread("task-view", move || tx.send(task_view()).unwrap());
            rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        };
        let active = || crate::wins::explorer_island(crate::wins::foreground());
        let (events, rx) = channel();
        crate::wins::watch(std::sync::Arc::new(move |event| {
            if let crate::wins::Change::Foreground(h) = event {
                if crate::wins::explorer_island(h) {
                    let _ = events.send(h);
                }
            }
        }));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!active());
        if keyboard {
            eprintln!("Press Win+Tab now");
        } else {
            toggle();
        }
        let front = rx.recv_timeout(Duration::from_secs(if keyboard { 10 } else { 2 })).unwrap_or_else(|_| {
            if active() {
                toggle();
            }
            panic!("Task View did not send a foreground event");
        });
        let screens: Vec<_> = crate::util::monitors().into_iter().map(|m| (m, 60)).collect();
        let (tx, rx) = channel();
        crate::util::thread("task-view-layout", move || tx.send(fit_task_view(front, &screens, false)).unwrap());
        let fitted = rx.recv_timeout(Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(500));
        let mut r = RECT::default();
        let measured = unsafe { GetWindowRect(crate::util::hwnd(front), &mut r) };
        let still_open = crate::wins::foreground() == front;
        if still_open {
            toggle();
        }
        for _ in 0..50 {
            if !active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(!active());
        assert!(still_open);
        fitted.unwrap().unwrap();
        measured.unwrap();
        // An installed Smooth may have reserved its own scaled strip before this test did.
        let m = crate::util::monitors().into_iter().find(|m| m.x == r.left && m.y == r.top).unwrap();
        let bottom = m.y + m.h;
        assert!(r.bottom < bottom && (r.bottom == bottom - 60 || work_area(m.id).is_some_and(|area| r.bottom == area.3)), "{r:?}");
    }
    #[test]
    #[ignore = "opens a window of Windows for a moment"]
    fn the_run_window_comes_to_the_front() {
        assert!(run_dialog());
        std::thread::sleep(Duration::from_millis(200));
        unsafe {
            let h = GetForegroundWindow();
            let mut name = [0; 20];
            let n = GetClassNameW(h, &mut name) as usize;
            assert_eq!(String::from_utf16_lossy(&name[..n]), "#32770");
            PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
    }
    #[test]
    fn nobody_waits_for_an_explorer_that_does_not_answer() {
        let (tx, rx) = channel::<()>();
        let (done, order) = channel();
        let first = done.clone();
        ask(move |_| {
            let _ = rx.recv();
            let _ = first.send(1);
        });
        ask(move |_| {
            let _ = done.send(2);
        });
        assert!(!finish(Duration::from_millis(30)), "it is still busy, and we go on");
        drop(tx);
        assert!(finish(Duration::from_secs(5)));
        assert_eq!(order.iter().collect::<Vec<_>>(), [1, 2]);
    }
}
