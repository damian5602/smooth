//! Picking a file, and picking a colour from the screen.
use crate::jobs::{Link, Msg};
use smooth_core::color::Color;
use smooth_core::i18n::tr;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering::SeqCst};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Blocks, so call it on its own thread.
fn ask(kind: &GUID, name: &str, pattern: PCWSTR, suggest: PCWSTR) -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileDialog = CoCreateInstance(kind, None, CLSCTX_ALL).ok()?;
        let name = HSTRING::from(name);
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: pattern }]).ok()?;
        if !suggest.is_null() {
            d.SetFileName(suggest).ok()?;
            d.SetDefaultExtension(w!("toml")).ok()?;
        }
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(smooth_platform::util::take)
    }
}
// A cancellation must not bring up a second picker.
fn reply(mode: &str, code: Option<i32>, output: Vec<u8>) -> std::result::Result<Option<String>, ()> {
    if code == Some(2) {
        return Ok(None);
    }
    if code != Some(0) {
        return Err(());
    }
    let name = String::from_utf8(output).map_err(|_| ())?;
    let path = std::path::Path::new(&name);
    let ext = path.extension().and_then(|s| s.to_str()).ok_or(())?.to_ascii_lowercase();
    let accepted = match mode {
        "--picture" => matches!(ext.as_str(), "png" | "ico" | "jpg" | "jpeg" | "webp" | "bmp"),
        "--open" | "--save" => ext == "toml",
        _ => false,
    };
    if !accepted || !path.is_absolute() || name.contains(['\r', '\n', '\0']) {
        return Err(());
    }
    Ok(Some(name))
}

fn choose(mode: &str, native: impl FnOnce() -> Option<String>) -> Option<String> {
    if let Some(exe) = smooth_platform::shell_modules::file_picker() {
        if let Ok(output) = std::process::Command::new(exe).arg(mode).output() {
            if let Ok(selected) = reply(mode, output.status.code(), output.stdout) {
                return selected;
            }
        }
    }
    native()
}

pub fn picture() -> Option<String> {
    choose("--picture", || ask(&FileOpenDialog, tr("Picture"), w!("*.png;*.ico;*.jpg;*.jpeg;*.webp;*.bmp"), PCWSTR::null()))
}
/// A file with settings, to write into or to read from.
pub fn settings(save: bool) -> Option<String> {
    let (kind, suggest) = if save { (&FileSaveDialog, w!("Smooth.toml")) } else { (&FileOpenDialog, PCWSTR::null()) };
    choose(if save { "--save" } else { "--open" }, || ask(kind, tr("Settings"), w!("*.toml"), suggest))
}

/// Where the pointer is while a colour is being picked: x above, y below.
static AT: AtomicI64 = AtomicI64::new(0);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
const IDLE: u8 = 0;
const LOOKING: u8 = 1;
const TAKEN: u8 = 2;
const DROPPED: u8 = 3;

fn under(x: i32, y: i32) -> Color {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        smooth_core::color::rgb((c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff))
    }
}
fn finish(state: u8) -> LRESULT {
    STATE.store(state, SeqCst);
    unsafe { PostQuitMessage(0) };
    LRESULT(1)
}
// Reading a pixel can take a whole frame, and every movement of the mouse waits for this
// function. So it only writes down where the pointer is.
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && STATE.load(SeqCst) == LOOKING {
            let p = (*(l.0 as *const MSLLHOOKSTRUCT)).pt;
            AT.store((p.x as i64) << 32 | p.y as u32 as i64, SeqCst);
            match w.0 as u32 {
                // Both the press and the release are ours, so nothing under the pointer is clicked.
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => return LRESULT(1),
                WM_LBUTTONUP => return finish(TAKEN),
                WM_RBUTTONUP => return finish(DROPPED),
                _ => {}
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode == VK_ESCAPE.0 as u32 {
            return finish(DROPPED);
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Follow the pointer until a click, Esc or the right button.
pub fn colour(link: &Link) {
    if STATE.compare_exchange(IDLE, LOOKING, SeqCst, SeqCst).is_err() {
        return;
    }
    let (x, y) = smooth_platform::util::cursor();
    AT.store((x as i64) << 32 | y as u32 as i64, SeqCst);
    smooth_platform::util::thread("colour hook", || unsafe {
        let hooks = [SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0), SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0)];
        if hooks.iter().all(|h| h.is_ok()) {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        } else {
            STATE.store(DROPPED, SeqCst);
        }
        for h in hooks.into_iter().flatten() {
            let _ = UnhookWindowsHookEx(h);
        }
    });
    let link = link.clone();
    smooth_platform::util::thread("colour", move || {
        let mut last = None;
        loop {
            let state = STATE.load(SeqCst);
            let at = AT.load(SeqCst);
            let (x, y) = ((at >> 32) as i32, at as i32);
            if state == DROPPED {
                link.send(Msg::Picked(None));
                break;
            }
            // What is under a resting pointer may change as well.
            let color = under(x, y);
            // Screen reads can take a frame. Place the preview at the latest pointer position.
            let (x, y) = if state == TAKEN {
                (x, y)
            } else {
                let latest = AT.load(SeqCst);
                ((latest >> 32) as i32, latest as i32)
            };
            let now = (color, x, y, state == TAKEN);
            if last != Some(now) {
                last = Some(now);
                link.send(Msg::Picked(last));
            }
            if state == TAKEN {
                break;
            }
            let delay = if AT.load(SeqCst) == at { 8 } else { 1 };
            std::thread::sleep(std::time::Duration::from_millis(delay));
        }
        STATE.store(IDLE, SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::reply;
    #[test]
    fn picker_distinguishes_cancel_from_failure_and_validates_the_result() {
        assert_eq!(reply("--open", Some(2), vec![]), Ok(None));
        assert!(reply("--open", Some(1), vec![]).is_err());
        assert!(reply("--save", Some(0), b"relative.toml".to_vec()).is_err());
        assert!(reply("--open", Some(0), br"C:\bad.exe".to_vec()).is_err());
        let name = r"C:\Zdjęcia\Łódź.PNG";
        assert_eq!(reply("--picture", Some(0), name.as_bytes().to_vec()), Ok(Some(name.into())));
    }
}
