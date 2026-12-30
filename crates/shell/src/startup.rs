//! First visible bar and its disposable, per-user preview.
use crate::{app::file, icons::SIZE, jobs::Loader, state::State};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::{store, tasks};
use smooth_platform::{util, vault};
use std::io::Read;
use std::sync::{atomic::Ordering::Relaxed, Arc, OnceLock};
use std::time::Instant;
use windows::Win32::{Graphics::Dwm::DwmFlush, UI::WindowsAndMessaging::PostMessageW};

pub struct Timing {
    since: Instant,
    submitted: Option<u128>,
    presented: Arc<OnceLock<Option<u128>>>,
    pub cached_icons: usize,
}

impl Timing {
    pub fn new(since: Instant) -> Self {
        Self { since, submitted: None, presented: Default::default(), cached_icons: 0 }
    }

    pub fn observe(&mut self, gfx: &Gfx, host: isize) {
        if self.submitted.is_some() {
            return;
        }
        self.submitted = Some(self.since.elapsed().as_millis());
        let Ok(commit) = gfx.compositor.RequestCommitAsync() else {
            let _ = self.presented.set(None);
            return;
        };
        let since = self.since;
        let done = self.presented.clone();
        util::thread("first-frame", move || {
            // A compositor fence estimates presentation, not physical scanout.
            let elapsed = commit.join().and_then(|_| unsafe { DwmFlush() }).ok().map(|_| since.elapsed().as_millis());
            let _ = done.set(elapsed);
            unsafe {
                let _ = PostMessageW(Some(util::hwnd(host)), crate::win::WAKE, Default::default(), Default::default());
            }
        });
    }

    pub fn pending(&self) -> bool {
        self.submitted.is_some() && self.presented.get().is_none()
    }

    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({"first_submit_ms":self.submitted, "first_visible_ms":self.presented.get(), "cached_icons":self.cached_icons})
    }
}

const LIMIT: usize = 4 * 1024 * 1024;
const MAX_APPS: usize = 128;

// One JSON line describes the raw BGRA buffers that follow. No window handles,
// titles, live badges or notification images belong in the preview.
fn snapshot(st: &State, size: i32) -> Option<Vec<u8>> {
    let icons = st.icons.borrow();
    let mut images = Vec::new();
    let mut pixels = Vec::new();
    for task in st.tasks.iter().take(MAX_APPS) {
        let key = st.cfg.bar.icons.get(&task.id).unwrap_or(&task.id);
        let Some(Some(image)) = icons.get(key) else { continue };
        if image.w > 96 || image.h > 96 || pixels.len() + image.bgra.len() > LIMIT / 2 {
            continue;
        }
        images.push((key, image.w, image.h));
        pixels.extend_from_slice(&image.bgra);
    }
    let order = &st.order[..st.order.len().min(MAX_APPS)];
    let pins = st.pins();
    let mut bytes = serde_json::to_vec(&(size, st.cfg.bar.pins.is_none(), &pins[..pins.len().min(MAX_APPS)], order, images)).ok()?;
    bytes.push(b'\n');
    bytes.extend(pixels);
    (bytes.len() <= LIMIT).then_some(bytes)
}

fn decode(st: &mut State, bytes: &[u8], size: i32) -> Option<()> {
    type Header = (i32, bool, Vec<String>, Vec<String>, Vec<(String, u32, u32)>);
    let at = bytes.iter().position(|b| *b == b'\n')?;
    let (px, automatic, pins, order, images): Header = serde_json::from_slice(&bytes[..at]).ok()?;
    if pins.len() > MAX_APPS || order.len() > MAX_APPS || images.len() > MAX_APPS {
        return None;
    }
    let mut rest = &bytes[at + 1..];
    let mut icons = std::collections::HashMap::new();
    for (key, w, h) in images {
        if !(1..=96).contains(&w) || !(1..=96).contains(&h) {
            return None;
        }
        let (bgra, tail) = rest.split_at_checked((w * h * 4) as usize)?;
        rest = tail;
        if px == size {
            icons.insert(key, Some(Bitmap::new(w, h, bgra.to_vec())));
        }
    }
    if !rest.is_empty() {
        return None;
    }
    if automatic && st.cfg.bar.pins.is_none() {
        st.taskbar_pins.clone_from(&pins);
    }
    if pins == st.pins() {
        st.order = order;
    }
    *st.icons.get_mut() = icons;
    Some(())
}

pub fn restore(st: &mut State) -> usize {
    if let Ok(cache) = std::fs::File::open(file("bar.cache")) {
        let mut bytes = Vec::new();
        if cache.take(LIMIT as u64 + 1).read_to_end(&mut bytes).is_ok() && bytes.len() <= LIMIT {
            if let Ok(data) = vault::unseal(bytes) {
                let _ = decode(st, &data, SIZE.load(Relaxed));
            }
        }
    }
    // Only pins are visible before enumeration. Keep the full order as a hint
    // for the first live window list, which drops any closed apps.
    st.tasks = tasks::arrange(&mut st.order.clone(), st.pins(), &[], &st.cfg.bar.hidden_apps);
    st.icons.get_mut().len()
}

pub fn reload_icons(st: &State, loader: &Loader) {
    st.icons.borrow_mut().retain(|key, _| {
        let Some(task) = st.tasks.iter().find(|t| st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id) == key) else { return false };
        // windows() already requests the icon of a newly opened executable.
        if key != &task.id || !key.contains(":\\") || task.windows.is_empty() {
            loader.load(key.clone(), task.windows.first().copied());
        }
        true
    });
}

pub fn save(st: &State, exiting: bool) {
    let Some(bytes) = snapshot(st, SIZE.load(Relaxed)) else { return };
    let write = move || {
        // Atomic writes share the same temporary file, including at shutdown.
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_writer) = WRITER.lock() else { return };
        if let Ok(bytes) = vault::seal(bytes) {
            let _ = store::write_atomic(&file("bar.cache"), &bytes);
        }
    };
    if exiting {
        write();
    } else {
        util::thread("bar-cache", write);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        State::new(Default::default(), util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None })
    }

    #[test]
    fn hidden_bar_has_no_fake_presentation_or_wait() {
        let timing = Timing::new(Instant::now());
        assert!(!timing.pending());
        assert!(timing.report()["first_visible_ms"].is_null());
    }

    #[test]
    fn preview_respects_new_pins_and_dpi_and_rejects_bad_pixels() {
        let mut st = state();
        st.taskbar_pins = vec!["a".into(), "b".into()];
        st.order = vec!["b".into(), "a".into()];
        st.tasks = tasks::arrange(&mut st.order, &st.taskbar_pins, &[], &[]);
        st.icons.get_mut().insert("a".into(), Some(Bitmap::new(1, 1, vec![4, 3, 2, 255])));
        let bytes = snapshot(&st, 64).unwrap();
        let mut warm = state();
        assert!(decode(&mut warm, &bytes[..bytes.len() - 1], 64).is_none());
        assert!(warm.pins().is_empty());
        assert!(decode(&mut warm, b"[64,true,[],[],[[\"x\",4294967295,2]]]\n", 64).is_none());
        decode(&mut warm, &bytes, 64).unwrap();
        assert_eq!(warm.order, st.order);
        assert_eq!(warm.pins(), st.pins());
        assert_eq!(warm.icon("a").unwrap().bgra, [4, 3, 2, 255]);
        let mut changed = state();
        changed.cfg.bar.pins = Some(vec!["other".into()]);
        decode(&mut changed, &bytes, 96).unwrap();
        assert_eq!(changed.pins(), ["other"]);
        assert!(changed.order.is_empty() && changed.icons.get_mut().is_empty());
    }
}
