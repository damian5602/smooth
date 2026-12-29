use super::{chromium, Browsers, Transfers, FIREFOX};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Instant, SystemTime};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

#[derive(Default)]
pub(super) struct Files {
    chromium: chromium::Index,
    parts: HashMap<String, Part>,
    pub(super) pending: bool,
}

pub(super) struct Entry {
    pub source: &'static str,
    pub current: PathBuf,
    pub target: PathBuf,
    pub total: u64,
}

struct Part {
    source: &'static str,
    target: PathBuf,
    before: Option<(u64, SystemTime)>,
    done: u64,
    total: u64,
    at: Instant,
}

pub(super) fn local(path: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(root) = path.to_str().and_then(|s| s.get(..3)) else { return false };
    path.is_absolute() && root.as_bytes()[1] == b':' && matches!(unsafe { GetDriveTypeW(&windows::core::HSTRING::from(root)) }, 2 | 3 | 6)
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = fs::symlink_metadata(path).ok()?;
    m.is_file().then_some((m.len(), m.modified().ok()?))
}

fn read(path: &Path, limit: u64) -> Option<String> {
    let mut text = String::new();
    File::open(path).ok()?.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() <= limit as usize).then_some(text)
}

fn firefox(root: &Path, transfers: &mut Transfers) -> Vec<Entry> {
    let mut entries = vec![];
    let ini = read(&root.join("profiles.ini"), 128 * 1024).unwrap_or_default();
    for path in ini.lines().filter_map(|line| line.trim().strip_prefix("Path=")).take(32) {
        let profile = root.join(path);
        if !local(&profile) || profile.components().any(|c| c == Component::ParentDir) {
            continue;
        }
        let Some(text) = read(&profile.join("downloads.json"), 4 * 1024 * 1024) else { continue };
        let Ok(data) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(list) = data["list"].as_array() else { continue };
        for row in list.iter().take(256) {
            if row["source"]["isPrivate"] == true || row["isPrivate"] == true {
                continue;
            }
            let target = &row["target"];
            let (Some(path), Some(id)) = (target["path"].as_str(), target["partFilePath"].as_str()) else { continue };
            let (path, part) = (Path::new(path), Path::new(id));
            if !local(path) || !local(part) || !id.ends_with(".part") {
                continue;
            }
            if row["canceled"] == true || !row["errorObj"].is_null() {
                transfers.end(FIREFOX, id, (row["canceled"] != true).then_some(true));
                continue;
            }
            if row["succeeded"] == true {
                continue;
            }
            entries.push(Entry { source: FIREFOX, current: part.into(), target: path.into(), total: row["totalBytes"].as_u64().unwrap_or(0) });
        }
    }
    entries
}

impl Files {
    pub(super) fn poll(&mut self, transfers: &mut Transfers, options: Browsers) {
        let now = Instant::now();
        let root = options.firefox.then(|| std::env::var_os("APPDATA")).flatten().map(|p| PathBuf::from(p).join(r"Mozilla\Firefox"));
        if options.chromium {
            self.chromium.refresh(now);
        } else {
            self.chromium = chromium::Index::default();
        }
        self.parts.retain(|id, old| {
            let enabled = if old.source == FIREFOX { root.is_some() } else { options.chromium };
            if !enabled {
                transfers.end(old.source, id, None);
            }
            enabled
        });
        self.scan(transfers, root.as_deref(), now);
    }

    fn scan(&mut self, transfers: &mut Transfers, root: Option<&Path>, now: Instant) {
        self.pending = false;
        let mut previous = std::mem::take(&mut self.parts);
        let firefox = root.map(|p| firefox(p, transfers)).unwrap_or_default();
        for entry in firefox.iter().chain(&self.chromium.files) {
            let Entry { source, current: part, target: path, total } = entry;
            let (source, total) = (*source, *total);
            let Some(id) = part.to_str() else { continue };
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if self.parts.contains_key(id) {
                continue;
            }
            // Native Messaging owns numeric IDs. Prefer it if both readers see this transfer.
            if source != FIREFOX && transfers.active.iter().any(|((s, key), t)| *s == source && key.parse::<u64>().is_ok() && t.item.name.chars().eq(name.chars().take(120))) {
                previous.remove(id);
                transfers.end(source, id, None);
                continue;
            }
            // Windows directory entries can report an old length until the writer closes its handle.
            let Some(done) = File::options().access_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(part).and_then(|f| f.metadata()).ok().filter(|m| m.is_file()).map(|m| m.len()) else {
                continue;
            };
            let mut sample = Part { source, target: path.to_owned(), before: None, done, total, at: now };
            if let Some(old) = previous.remove(id).filter(|old| old.source == source && old.target == *path && old.done <= done) {
                sample.before = old.before;
                let elapsed = now.duration_since(old.at).as_secs_f64();
                if done > old.done && elapsed > 0. {
                    let fraction = (total > 0 && done <= total).then(|| done as f64 / total as f64);
                    let track = transfers.observe(source, id, name, None);
                    // Browsers write in bursts. Smooth the rate, never the number of bytes received.
                    let measured = (done - old.done) as f64 / elapsed;
                    let speed = match track.item.speed {
                        Some(last) if last > 0 => last as f64 + (measured - last as f64) * (elapsed / 5.).min(1.),
                        _ => measured,
                    } as u64;
                    track.item.bytes = Some((done, total));
                    track.item.speed = Some(speed);
                    track.changed = now;
                    track.item.percent = fraction.map(super::percent);
                    track.item.eta = (speed > 0 && done < total).then(|| (total - done).div_ceil(speed) as i64);
                } else {
                    sample.at = old.at;
                    if elapsed > 15. {
                        transfers.end(source, id, None);
                    } else if elapsed >= 2. {
                        if let Some(track) = transfers.active.get_mut(&(source, id.into())) {
                            track.item.speed = Some(0);
                            track.item.eta = None;
                        }
                    }
                }
            } else {
                // Confirm growth before showing a leftover partial file from a closed browser.
                sample.before = stamp(path);
                self.pending = true;
                transfers.end(source, id, None);
            }
            self.parts.insert(id.to_owned(), sample);
        }
        // Browsers remove completed entries. Require a changed final file as well as a missing part.
        for (id, old) in previous {
            let final_file = stamp(&old.target);
            let complete =
                final_file != old.before && final_file.is_some_and(|(len, _)| len > 0 && len >= old.done && (old.total == 0 || len == old.total)) && matches!(Path::new(&id).try_exists(), Ok(false));
            transfers.end(old.source, &id, complete.then_some(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    #[ignore = "requires an Opera GX download in the Windows Downloads folder"]
    fn live_opera_gx() {
        let mut files = Files::default();
        let mut transfers = Transfers::default();
        let mut seen = false;
        for _ in 0..50 {
            files.poll(&mut transfers, Browsers { chromium: true, ..Default::default() });
            for t in transfers.active.values().filter(|t| t.item.source == "Opera GX") {
                let item = &t.item;
                println!("Opera GX: {:?} bytes, {:?}%, ETA {:?} s", item.bytes, item.percent, item.eta);
                seen |= item.bytes.is_some_and(|(received, _)| received > 0);
            }
            if transfers.notices.iter().any(|(item, failed)| item.source == "Opera GX" && !failed) {
                println!("Opera GX completion detected");
                break;
            }
            std::thread::sleep(Duration::from_millis(750));
        }
        assert!(seen, "no growing Opera GX transfer");
    }

    #[test]
    fn opera_gx_bursts_keep_progress_and_eta_until_a_real_stall() {
        let root = std::env::temp_dir().join(format!("smooth-opera-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let current = root.join("test.dat.opdownload");
        let target = root.join("test.dat");
        let mut files = Files::default();
        files.chromium.files.push(Entry { source: "Opera GX", current: current.clone(), target: target.clone(), total: 1000 });
        let mut transfers = Transfers::default();
        let start = Instant::now();
        for (seconds, bytes, speed, eta) in [(0, 0, 0, None), (1, 100, 100, Some(9)), (2, 105, 81, Some(12)), (3, 105, 81, Some(12)), (4, 105, 0, None)] {
            fs::write(&current, vec![0; bytes]).unwrap();
            files.scan(&mut transfers, None, start + Duration::from_secs(seconds));
            if seconds > 0 {
                let item = &transfers.active.values().next().unwrap().item;
                assert_eq!((item.percent, item.speed, item.eta), (Some(bytes as f64 / 10.), Some(speed), eta));
            }
        }
        fs::write(&current, [0; 1000]).unwrap();
        fs::rename(&current, &target).unwrap();
        files.scan(&mut transfers, None, start + Duration::from_secs(5));
        assert_eq!(transfers.notices.len(), 1);
        assert_eq!(transfers.notices[0].0.source, "Opera GX");
        assert!(!transfers.notices[0].1);
        fs::remove_file(target).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn native_messages_take_priority_and_disabling_stops_tracking() {
        let root = std::env::temp_dir().join(format!("smooth-part-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let current = root.join("demo.crdownload");
        let mut t = Transfers::default();
        let mut files = Files::default();
        files.chromium.files.push(Entry { source: "Chrome", current: current.clone(), target: root.join("demo.zip"), total: 4 });
        let now = Instant::now();
        for n in 1..=2 {
            fs::write(&current, vec![1; n]).unwrap();
            files.scan(&mut t, None, now + Duration::from_secs(n as u64));
        }
        assert_eq!(t.active.values().next().unwrap().item.percent, Some(50.));
        t.observe("Chrome", "123", "demo.zip", Some(0.75));
        files.scan(&mut t, None, now + Duration::from_secs(3));
        assert_eq!(t.active.len(), 1);
        assert!(files.parts.is_empty());
        t.active.clear();
        files.scan(&mut t, None, now + Duration::from_secs(4));
        fs::write(&current, [1; 3]).unwrap();
        files.scan(&mut t, None, now + Duration::from_secs(5));
        assert_eq!(t.active.len(), 1);
        files.poll(&mut t, Browsers::default());
        assert!(t.active.is_empty() && t.notices.is_empty());
        fs::remove_file(current).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn tracks_growth_and_confirms_completion_only_after_rename() {
        let root = std::env::temp_dir().join(format!("smooth-firefox-test-{}", std::process::id()));
        let profile = root.join("Profiles/test");
        fs::create_dir_all(&profile).unwrap();
        let data = profile.join("downloads.json");
        let target = root.join("Example.zip");
        let part = root.join("Example.random.zip.part");
        let ini = root.join("profiles.ini");
        fs::write(&ini, "[Profile0]\nIsRelative=1\nPath=Profiles/test\n").unwrap();
        let mut row = json!({"target":{"path":target,"partFilePath":part},"totalBytes":100});
        let write = |v: &Value| fs::write(&data, json!({"list":[v]}).to_string()).unwrap();
        let mut t = Transfers::default();
        let mut reader = Files::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let size = |n| fs::write(&part, vec![1u8; n]).unwrap();
        write(&row);
        size(10);
        reader.scan(&mut t, Some(&root), at(0));
        assert!(reader.pending && t.active.is_empty());
        reader.scan(&mut t, Some(&root), at(1));
        assert!(!reader.pending && t.active.is_empty());
        size(30);
        reader.scan(&mut t, Some(&root), at(2));
        let item = &t.active.values().next().unwrap().item;
        assert_eq!((item.source, item.name.as_str()), ("Firefox", "Example.zip"));
        assert_eq!((item.percent, item.bytes, item.speed, item.eta), (Some(30.), Some((30, 100)), Some(10), Some(7)));
        size(100);
        fs::rename(&part, &target).unwrap();
        fs::remove_file(&data).unwrap();
        reader.scan(&mut t, Some(&root), at(3));
        reader.scan(&mut t, Some(&root), at(4));
        assert!(t.active.is_empty());
        assert_eq!(t.notices.len(), 1);
        assert!(!t.notices.pop().unwrap().1);
        row["totalBytes"] = json!(-1);
        write(&row);
        size(10);
        reader.scan(&mut t, Some(&root), at(5));
        size(20);
        reader.scan(&mut t, Some(&root), at(6));
        let item = &t.active.values().next().unwrap().item;
        assert_eq!((item.percent, item.eta, item.bytes, item.speed), (None, None, Some((20, 0)), Some(10)));
        fs::remove_file(&part).unwrap();
        reader.scan(&mut t, Some(&root), at(7));
        assert!(t.active.is_empty() && t.notices.is_empty());
        for (i, key) in ["canceled", "errorObj", "isPrivate"].into_iter().enumerate() {
            let when = 8 + i as u64 * 3;
            write(&row);
            size(1);
            reader.scan(&mut t, Some(&root), at(when));
            let mut changed = row.clone();
            changed[key] = json!(true);
            if key == "isPrivate" {
                write(&changed);
            }
            size(3);
            reader.scan(&mut t, Some(&root), at(when + 1));
            assert_eq!(t.active.is_empty(), key == "isPrivate");
            write(&changed);
            reader.scan(&mut t, Some(&root), at(when + 2));
            assert!(t.active.is_empty());
            assert_eq!(t.notices.pop().map(|n| n.1), (key == "errorObj").then_some(true));
        }
        for f in [data, target, part, ini] {
            fs::remove_file(f).unwrap();
        }
        fs::remove_dir(&profile).unwrap();
        fs::remove_dir(root.join("Profiles")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
