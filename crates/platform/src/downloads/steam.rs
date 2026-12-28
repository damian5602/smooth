//! Steam checkpoints the ACF mostly on pause. Its per-depot journal is appended during transfers.
use super::*;
use std::io::Read;

// Only the length-delimited fields of Steam's ContentManifestPayload are needed.
fn number(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&v, rest) = b.split_first()?;
        *b = rest;
        if shift == 63 && v > 1 {
            return None;
        }
        n |= ((v & 127) as u64) << shift;
        if v < 128 {
            return Some(n);
        }
    }
    None
}

fn fields(mut b: &[u8], mut visit: impl FnMut(u64, &[u8], u64) -> Option<()>) -> Option<()> {
    while !b.is_empty() {
        let key = number(&mut b)?;
        let mut value = 0;
        let size = match key & 7 {
            0 => {
                value = number(&mut b)?;
                0
            }
            1 => 8,
            2 => usize::try_from(number(&mut b)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (data, rest) = b.split_at_checked(size)?;
        visit(key, data, value)?;
        b = rest;
    }
    Some(())
}

type Chunks = HashMap<[u8; 20], u32>;

fn sizes(manifest: &[u8]) -> Option<Chunks> {
    if !manifest.starts_with(&0x71f617d0u32.to_le_bytes()) {
        return None;
    }
    let n = u32::from_le_bytes(manifest.get(4..8)?.try_into().ok()?) as usize;
    let mut chunks = Chunks::new();
    fields(manifest[8..].get(..n)?, |key, file, _| {
        if key != 10 {
            return Some(());
        }
        fields(file, |key, chunk, _| {
            if key != 50 {
                return Some(());
            }
            let (mut id, mut len) = (None, None);
            fields(chunk, |key, data, value| {
                match key {
                    10 => id = data.try_into().ok(),
                    40 => len = u32::try_from(value).ok(),
                    _ => {}
                }
                Some(())
            })?;
            chunks.insert(id?, len?);
            Some(())
        })
    })?;
    Some(chunks)
}

#[derive(Default)]
pub(super) struct Depot {
    manifest: u64,
    chunks: Chunks,
    offset: u64,
    bytes: u64,
}

impl Depot {
    fn read(&mut self, root: &Path, path: &Path, depot: u32) -> Option<u64> {
        let mut patch = File::open(path).ok()?;
        let mut header = [0; 24];
        patch.read_exact(&mut header).ok()?;
        if &header[..4] != b"MO42" {
            return None;
        }
        let manifest = u64::from_le_bytes(header[8..16].try_into().ok()?);
        if manifest == 0 {
            return None;
        }
        if self.manifest != manifest || patch.metadata().ok()?.len() < self.offset {
            let path = root.join("depotcache").join(format!("{depot}_{manifest}.manifest"));
            let mut file = File::open(path).ok()?;
            if file.metadata().ok()?.len() > 64 << 20 {
                return None;
            }
            let mut data = vec![];
            file.by_ref().take(64 << 20).read_to_end(&mut data).ok()?;
            *self = Self { manifest, chunks: sizes(&data)?, offset: 24, bytes: 0 };
        }
        patch.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut records = vec![];
        patch.take(24 * 262144).read_to_end(&mut records).ok()?;
        self.add(&records);
        Some(self.bytes)
    }

    fn add(&mut self, records: &[u8]) {
        for row in records.as_chunks::<24>().0 {
            // An ID can occur more than once. Ignore unfinished or unknown records.
            if row[20] == 4 {
                if let Some(size) = self.chunks.remove(&row[..20]) {
                    self.bytes += u64::from(size);
                }
            }
            self.offset += 24;
        }
    }
}

pub(super) fn written(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut counters = IO_COUNTERS::default();
        let result = GetProcessIoCounters(h, &mut counters);
        let _ = CloseHandle(h);
        result.ok()?;
        Some(counters.WriteTransferCount)
    }
}

/// Steam records the aggregate network rate roughly once per minute, in decimal megabits.
pub(super) fn download_rate(line: &str) -> Option<(i64, u64)> {
    let (stamp, rate) = line.strip_prefix('[')?.split_once("] Current download rate: ")?;
    let (date, time) = stamp.split_once(' ')?;
    let day = smooth_core::date::Date::parse(date)?;
    let mut parts = time.split(':').map(|s| s.parse::<u8>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    let mbps = rate.trim().strip_suffix(" Mbps")?.parse::<f64>().ok()?;
    if h >= 24 || m >= 60 || s >= 60 || parts.next().is_some() || !mbps.is_finite() || mbps < 0. {
        return None;
    }
    Some((day.at(i64::from(h) * 60 + i64::from(m)) + i64::from(s), (mbps * 125_000.).round() as u64))
}

pub(super) fn percent(fraction: f64) -> f64 {
    if fraction >= 1. {
        100.
    } else {
        (fraction * 10000. + 1e-8).floor().min(9999.) / 100.
    }
}

impl Track {
    fn estimate_writes(&mut self, sample: Option<(u32, u64)>, stage: u64) {
        self.estimate = None;
        let (Some((pid, written)), Some(fraction)) = (sample, self.fraction) else {
            self.write_base = None;
            return;
        };
        let (owner, start) = *self.write_base.get_or_insert((pid, written));
        if owner != pid || written < start {
            self.write_base = Some((pid, written));
            return;
        }
        // The process also writes logs. Bound the estimate to one observed journal batch.
        let delta = (written - start).min(64 << 20);
        if stage == 0 || delta < 256 << 10 || fraction >= 1. {
            return;
        }
        let value = percent(fraction + delta as f64 / stage as f64).min(99.99);
        if value > percent(fraction) {
            self.estimate = Some(value);
        }
    }
}

impl Monitor {
    pub(super) fn patches(&mut self, root: &Path, writes: Option<(u32, u64)>) {
        self.depots.retain(|(id, _), _| self.transfers.active.contains_key(&(STEAM, id.clone())));
        for ((source, id), t) in &mut self.transfers.active {
            if *source != STEAM || id.parse::<u32>().is_err() {
                continue;
            }
            t.estimate = None;
            let name = format!("appmanifest_{id}.acf");
            let Some(path) = self.manifests.keys().find(|p| p.file_name().is_some_and(|s| s == name.as_str())) else { continue };
            let Some(folder) = path.parent() else { continue };
            let Ok(text) = fs::read_to_string(path) else { continue };
            if t.item.name.is_empty() {
                if let Some(name) = vdf(&text, "name").first() {
                    t.item.name = name.chars().filter(|c| !c.is_control()).take(120).collect();
                }
            }
            let size = |key| vdf(&text, key).first().and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0);
            let Some(total) = t.steam_total.or_else(|| size("BytesToDownload")) else { continue };
            let prefix = format!("state_{id}_");
            let mut bytes = 0u64;
            let mut journal = false;
            for entry in fs::read_dir(folder.join("downloading")).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Some(depot) = name.to_string_lossy().strip_prefix(&prefix).and_then(|s| s.strip_suffix(".patch")).and_then(|s| s.parse::<u32>().ok()) else { continue };
                let state = self.depots.entry((id.clone(), depot)).or_default();
                if let Some(n) = state.read(root, &entry.path(), depot) {
                    journal = true;
                    bytes = bytes.saturating_add(n);
                }
            }
            let fraction = bytes as f64 / total as f64;
            if fraction > t.fraction.unwrap_or(0.) && fraction <= 1. {
                t.update(fraction, Instant::now());
            }
            t.estimate_writes(if journal { writes } else { None }, size("BytesToStage").unwrap_or(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Vec<u8> {
        let mut data = vec![0xd0, 0x17, 0xf6, 0x71, 28, 0, 0, 0, 10, 26, 50, 24, 10, 20];
        data.extend([7; 20]);
        data.extend([40, 90]);
        data
    }

    #[test]
    fn ark_is_shown_instead_of_its_redistributables() {
        let mut m = Monitor::default();
        m.transfers.steam_line("[ts] AppID 228980 update started : download 0/19214528, store 0/0");
        m.transfers.steam_line("[ts] AppID 346110 update started : download 0/61597446640, store 0/0");
        m.transfers.steam_manifest("\"appid\" \"228980\"\n\"StateFlags\" \"256\"\n\"BytesToDownload\" \"19214528\"\n\"BytesDownloaded\" \"0\"");
        m.transfers.steam_manifest("\"appid\" \"346110\"\n\"name\" \"ARK: Survival Evolved\"\n\"StateFlags\" \"1026\"\n\"BytesToDownload\" \"61616661168\"\n\"BytesDownloaded\" \"19214528\"");
        let list = m.report(&[], std::time::Instant::now()).active;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "ARK: Survival Evolved");
        assert_eq!(list[0].percent, Some(0.03));
        let t = m.transfers.active.values_mut().next().unwrap();
        assert_eq!(t.steam_total, Some(61597446640));
        t.estimate_writes(Some((1, 3282349034)), 177906291038);
        t.estimate_writes(Some((1, 3303620379)), 177906291038);
        assert_eq!(t.display(1).percent, Some(0.04));
        assert!(t.display(1).estimated);
        m.transfers.steam_line("[ts] AppID 228980 finished update, 1 mounted depots");
        assert!(m.report(&[], std::time::Instant::now()).notices.is_empty());
    }

    #[test]
    fn writes_only_estimate_between_checkpoints_and_never_finish_a_game() {
        let mut transfers = Transfers::default();
        let track = transfers.observe(STEAM, "945360", "Among Us", Some(584633856. / 693574192.));
        let stage = 1171334782;
        track.estimate_writes(Some((7, 2717873724)), stage);
        assert!(!track.display(0).estimated);
        track.estimate_writes(Some((7, 2727310919)), stage);
        let d = track.display(1);
        assert!(d.estimated);
        assert_eq!(d.percent, Some(85.09));
        track.update(635993360. / 693574192., Instant::now());
        assert_eq!(track.display(0).percent, Some(91.69));
        assert!(!track.display(0).estimated);
        track.estimate_writes(Some((7, 2772674265)), stage);
        track.estimate_writes(Some((8, 10000000)), stage);
        assert!(!track.display(1).estimated);
        track.update(0.99, Instant::now());
        track.estimate_writes(Some((8, 10000000)), stage);
        track.estimate_writes(Some((8, 90000000)), stage);
        assert_eq!(track.display(1).percent, Some(99.99));
        track.estimate_writes(None, stage);
        assert_eq!(track.display(1).percent, Some(99.));
        track.update(1., Instant::now());
        assert_eq!(track.display(0).percent, Some(100.));
        assert!(!track.display(0).estimated);
    }

    #[test]
    fn journal_advances_while_acf_is_still_at_zero() {
        let root = std::env::temp_dir().join(format!("smooth-steam-test-{}-{}", std::process::id(), SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()));
        let library = root.join("steamapps");
        fs::create_dir_all(library.join("downloading")).unwrap();
        fs::create_dir(root.join("depotcache")).unwrap();
        fs::write(root.join("depotcache/13_42.manifest"), manifest()).unwrap();
        let acf = library.join("appmanifest_12.acf");
        let text = "\"appid\" \"12\"\n\"name\" \"Game\"\n\"StateFlags\" \"1026\"\n\"BytesToDownload\" \"100\"\n\"BytesDownloaded\" \"0\"";
        fs::write(&acf, text).unwrap();
        let mut monitor = Monitor::default();
        monitor.manifests.insert(acf, SystemTime::now());
        monitor.transfers.steam_line("[ts] AppID 12 update started : download 0/100, store 0/0");
        monitor.transfers.steam_manifest(text);
        let path = library.join("downloading/state_12_13.patch");
        let mut journal = vec![0; 24];
        journal[..4].copy_from_slice(b"MO42");
        journal[8..16].copy_from_slice(&42u64.to_le_bytes());
        journal.extend([7; 20]);
        fs::write(&path, &journal).unwrap();
        monitor.patches(&root, None);
        let percent = |m: &Monitor| m.transfers.active.values().next().unwrap().item.percent;
        assert_eq!(percent(&monitor), Some(0.));
        journal.extend([4, 1, 0, 0]);
        fs::write(path, journal).unwrap();
        monitor.patches(&root, None);
        monitor.transfers.steam_manifest(text);
        assert_eq!(percent(&monitor), Some(90.));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn journal_counts_unique_completed_chunks_and_rejects_bad_manifests() {
        let data = manifest();
        let mut d = Depot { chunks: sizes(&data).unwrap(), ..Default::default() };
        let mut row = vec![7; 20];
        row.extend([4, 1, 0, 0]);
        d.add(&row[..23]);
        assert_eq!(d.offset, 0);
        d.add(&row);
        d.add(&row);
        assert_eq!((d.bytes, d.offset), (90, 48));
        for n in 0..data.len() {
            assert!(sizes(&data[..n]).is_none());
        }
    }
}
