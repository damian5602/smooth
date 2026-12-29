//! Epic Games Launcher v2. Queue state is authoritative, the accessibility tree supplies live progress.
use super::{Tail, Transfers, EPIC};
use std::{collections::HashMap, fs, path::Path};
use windows::core::{w, Result};
use windows::Win32::{
    Foundation::HWND,
    System::{Com::*, Variant::VARIANT},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub(super) struct Queue {
    log: Tail,
    names: HashMap<String, String>,
    active: HashMap<String, String>,
    paused: std::collections::HashSet<String>,
}

fn window() -> Option<HWND> {
    unsafe {
        let hwnd = FindWindowW(None, w!("Epic Games Launcher")).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (super::launcher(&crate::util::process_path(pid)?) == Some(EPIC)).then_some(hwnd)
    }
}

fn labels(hwnd: HWND) -> Result<Vec<String>> {
    unsafe {
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(500)?;
        ui.SetTransactionTimeout(500)?;
        let root = ui.ElementFromHandle(hwnd)?;
        let filter = |id: UIA_CONTROLTYPE_ID| ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id.0));
        let wanted = ui.CreateOrCondition(&filter(UIA_TextControlTypeId)?, &filter(UIA_ButtonControlTypeId)?)?;
        let cache = ui.CreateCacheRequest()?;
        cache.AddProperty(UIA_NamePropertyId)?;
        let rows = root.FindAllBuildCache(TreeScope_Descendants, &wanted, &cache)?;
        (0..rows.Length()?.min(2000)).map(|i| Ok(rows.GetElement(i)?.CachedName()?.to_string())).collect()
    }
}
fn eta(text: &str) -> Option<i64> {
    let mut seconds = 0;
    let mut parts = text.split_whitespace();
    while let Some(n) = parts.next() {
        let value = n.parse::<i64>().ok().filter(|v| (0..=604800).contains(v))?;
        seconds += value
            * match parts.next()? {
                "h" | "hr" | "godz." | "godz" => 3600,
                "min" | "m" => 60,
                "s" | "sec" => 1,
                _ => return None,
            };
    }
    (1..=604800).contains(&seconds).then_some(seconds)
}
fn fraction(text: &str) -> Option<f64> {
    let n = text.strip_suffix('%')?.trim().replace(',', ".").parse::<f64>().ok()?;
    (0.0..=100.0).contains(&n).then_some(n / 100.)
}
fn progress(rows: &[String], title: &str) -> Option<(f64, Option<i64>)> {
    for (i, s) in rows.iter().enumerate() {
        if s == title {
            for j in i + 1..(i + 4).min(rows.len()) {
                if let Some(value) = fraction(&rows[j]) {
                    return Some((value, rows.get(j + 1).and_then(|s| eta(s))));
                }
            }
        }
    }
    rows.iter().find_map(|s| Some((fraction(s.rsplit_once(title)?.1.strip_prefix(' ')?)?, None)))
}
impl Queue {
    fn line(&mut self, line: &str, transfers: &mut Transfers) {
        if let Some((_, tail)) = line.split_once("tray active title=\"") {
            if let Some((title, rest)) = tail.split_once("\" overridden=") {
                if let Some(id) = rest.split_once("category=Tray.ActiveSet app_id=").and_then(|(_, v)| v.split_whitespace().next()?.rsplit(':').next()) {
                    if self.names.len() >= 64 {
                        self.names.clear();
                    }
                    self.names.insert(id.to_owned(), title.to_owned());
                }
            }
        } else if let Some((_, event)) = line.split_once("category=Download.QueueOperation") {
            let Some((action, rest)) = event.split_once(" download_key=game:") else { return };
            let Some(id) = rest.split_whitespace().next().and_then(|s| s.rsplit(':').next()) else { return };
            match action {
                "Paused" | "Cancelled" => {
                    self.paused.insert(id.to_owned());
                }
                "Started" | "Resumed" => {
                    self.paused.remove(id);
                }
                _ => {}
            }
        } else if line.contains("category=Download.Ended ") {
            let field = |key: &str| line.split_once(key)?.1.split('"').next();
            let Some(id) = field(" app_name=\"") else { return };
            let Some(op) = field(" operation_id=\"") else { return };
            if self.active.get(id).is_some_and(|s| s == op) {
                self.paused.insert(id.to_owned());
                let failed = match field(" outcome=\"") {
                    Some("success" | "completed" | "succeeded") => Some(false),
                    Some("failed" | "error") => Some(true),
                    _ => None,
                };
                transfers.end(EPIC, &format!("egl:{id}"), failed);
            }
        }
    }
    pub(super) fn poll(&mut self, root: &Path, t: &mut Transfers) {
        let file = root.join("download/queue.json");
        if !file.is_file() && self.active.is_empty() {
            return;
        }
        let hwnd = window();
        let data = fs::metadata(&file).ok().filter(|m| m.len() <= 1024 * 1024).and_then(|_| fs::read(&file).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let Some(ops) = data.as_ref().and_then(|v| v["operations"].as_array()) else {
            if hwnd.is_none() {
                self.clear(t);
            }
            return;
        };
        if ops.is_empty() && self.active.is_empty() {
            self.paused.clear();
            return;
        }
        if let Some(log) = fs::read_dir(root.join("logs"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|s| s.to_str()).is_some_and(|n| n.starts_with("EpicGamesLauncher_") && n.ends_with(".log")))
            .max()
        {
            let previous = self.log.created;
            if let Some(text) = self.log.read(&log) {
                if previous != self.log.created {
                    self.paused.clear();
                }
                for line in text.lines() {
                    self.line(line, t);
                }
            }
        }
        self.paused.retain(|id| ops.iter().any(|op| op["app_id"]["appName"].as_str() == Some(id)));
        let Some(h) = hwnd else {
            self.clear(t);
            return;
        };
        let mut live = HashMap::new();
        let mut rows = None;
        for op in ops.iter().filter(|op| op["state"] == "Active" && matches!(op["kind"].as_str(), Some("Install" | "Update" | "Repair"))).take(16) {
            let (Some(id), Some(operation)) = (op["app_id"]["appName"].as_str(), op["operation_id"].as_str()) else { continue };
            if self.paused.contains(id) {
                continue;
            }
            let key = format!("egl:{id}");
            if self.active.get(id).is_some_and(|s| s != operation) {
                t.end(EPIC, &key, None);
            }
            let name = self.names.get(id).map(String::as_str).or_else(|| Path::new(op["dir"].as_str()?).file_name()?.to_str()).unwrap_or(id);
            let rows = rows.get_or_insert_with(|| labels(h).unwrap_or_default());
            let compact = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
            let title = compact(name);
            let name = rows.iter().find(|row| !title.is_empty() && row.len() < 256 && compact(row) == title).map_or(name, String::as_str);
            let current = progress(rows, name);
            let track = t.observe(EPIC, &key, name, current.map(|p| p.0));
            if let Some((_, Some(seconds))) = current {
                track.item.eta = Some(seconds);
            } else if track.changed.elapsed().as_secs() > 30 {
                track.item.eta = None;
            }
            if current.is_none() && track.changed.elapsed().as_secs() > 30 {
                track.item.percent = None;
                track.fraction = None;
            }
            live.insert(id.to_owned(), operation.to_owned());
        }
        for id in self.active.keys().filter(|id| !live.contains_key(*id)) {
            t.end(EPIC, &format!("egl:{id}"), None);
        }
        self.active = live;
    }
    fn clear(&mut self, t: &mut Transfers) {
        for (id, _) in self.active.drain() {
            t.end(EPIC, &format!("egl:{id}"), None);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_overrides_stale_active_queue() {
        let mut q = Queue::default();
        let mut t = Transfers::default();
        for (event, paused) in [("Paused", true), ("Started", false)] {
            q.line(&format!("category=Download.QueueOperation{event} download_key=game:ns:item:Garlic"), &mut t);
            assert_eq!(q.paused.contains("Garlic"), paused);
        }
        t.observe(EPIC, "egl:Garlic", "Enter the Gungeon", Some(0.5));
        t.epic_line("LogExit: Exiting");
        assert_eq!(t.active.len(), 1);
    }
    #[test]
    fn only_a_confirmed_finish_creates_an_alert() {
        let mut q = Queue::default();
        let mut t = Transfers::default();
        q.active.insert("Example".into(), "new".into());
        t.observe(EPIC, "egl:Example", "Example", None);
        for id in ["old", "new", "new"] {
            q.line(&format!(r#"category=Download.Ended app_name="Example" operation_id="{id}" outcome="success""#), &mut t);
        }
        assert_eq!(t.notices.len(), 1);
        assert!(!t.notices[0].1);
    }
    #[test]
    fn matches_the_game_not_disk_usage() {
        let rows = ["Enter the Gungeon", "Pobieranie", "3%", "28 min 49 s", "Dysk", "71%"].map(String::from);
        assert_eq!(progress(&rows, "Enter the Gungeon"), Some((0.03, Some(1729))));
        assert_eq!(progress(&rows, "Another game"), None);
        assert_eq!(progress(&["Pobieranie: Enter the Gungeon 21%".into()], "Enter the Gungeon"), Some((0.21, None)));
    }
    #[test]
    #[ignore = "requires a paused Epic v2 download"]
    fn live_epic_paused() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut t = Transfers::default();
        let mut q = Queue::default();
        q.poll(&Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()).join("com.epicgames.eglv2"), &mut t);
        assert!(!q.paused.is_empty());
        assert!(q.paused.iter().all(|id| !t.active.contains_key(&(EPIC, format!("egl:{id}")))));
        assert!(t.notices.is_empty());
    }
    #[test]
    #[ignore = "requires an active Epic v2 download"]
    fn live_epic() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut t = Transfers::default();
        Queue::default().poll(&Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()).join("com.epicgames.eglv2"), &mut t);
        for track in t.active.values() {
            println!("{:?}", track.item);
        }
        assert!(t.active.values().any(|t| t.item.percent.is_some()));
    }
}
