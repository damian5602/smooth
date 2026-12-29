//! Match Windows Downloads partials to Chromium's shared_proto_db write log, without opening History.
use super::local::{local, Entry};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::UI::Shell::FOLDERID_Downloads;

const BROWSERS: [(&str, &str); 3] = [("Chrome", r"Google\Chrome"), ("Edge", r"Microsoft\Edge"), ("Brave", r"BraveSoftware\Brave-Browser")];

#[derive(Default)]
pub(super) struct Index {
    pub files: Vec<Entry>,
    modified: Option<SystemTime>,
    retry: Option<Instant>,
}

impl Index {
    pub fn refresh(&mut self, now: Instant) {
        let (Some(root), Some(dir)) = (std::env::var_os("LOCALAPPDATA"), crate::apps::known_dir(&FOLDERID_Downloads)) else { return };
        if local(&dir) {
            self.scan(Path::new(&root), &dir, now);
        }
    }

    pub(super) fn scan(&mut self, root: &Path, dir: &Path, now: Instant) {
        let modified = fs::metadata(dir).and_then(|m| m.modified()).ok();
        if modified.is_some() && self.modified == modified && self.retry.is_none_or(|at| now < at) {
            return;
        }
        self.modified = modified;
        let partials: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("crdownload")) && f.file_type().is_ok_and(|t| t.is_file()))
            .map(|f| f.path())
            .collect();
        self.files.retain(|file| partials.contains(&file.current));
        if partials.len() == self.files.len() && self.files.iter().all(|f| f.total > 0) {
            self.retry = None;
            return;
        }
        // Chromium can write the entry or the total after creating the partial.
        self.retry = Some(now + Duration::from_secs(2));
        for (source, folder) in BROWSERS {
            let profiles = root.join(folder).join("User Data");
            for profile in fs::read_dir(profiles).into_iter().flatten().flatten() {
                let name = profile.file_name();
                let Some(name) = name.to_str() else { continue };
                if name != "Default" && !name.strip_prefix("Profile ").is_some_and(|n| n.parse::<u32>().is_ok()) {
                    continue;
                }
                let db = profile.path().join("shared_proto_db");
                let mut logs: Vec<_> = fs::read_dir(db)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|f| f.path())
                    .filter(|p| p.extension().is_some_and(|ext| ext == "log") && p.file_stem().and_then(|s| s.to_str()?.parse::<u64>().ok()).is_some())
                    .collect();
                logs.sort();
                let mut entries = HashMap::new();
                for log in logs {
                    if let Ok(file) = File::open(log) {
                        batches(file, |data| {
                            batch(data, source, &partials, &mut entries);
                        });
                    }
                }
                for entry in entries.into_values() {
                    self.files.retain(|f| f.current != entry.current);
                    self.files.push(entry);
                }
            }
        }
    }
}

fn batches(mut reader: impl Read, mut visit: impl FnMut(&[u8])) {
    let mut block = Vec::with_capacity(32768);
    let mut fragments = None;
    loop {
        block.clear();
        if reader.by_ref().take(32768).read_to_end(&mut block).is_err() || block.is_empty() {
            return;
        }
        let mut bytes = &block[..];
        while let Some(header) = take(&mut bytes, 7) {
            let size = u16::from_le_bytes([header[4], header[5]]);
            let Some(data) = take(&mut bytes, size.into()) else { return };
            match header[6] {
                1 => {
                    fragments = None;
                    visit(data);
                }
                2 => fragments = Some(data.to_vec()),
                kind @ (3 | 4) => {
                    let Some(mut buf) = fragments.take() else { continue };
                    if buf.len() + data.len() > 1024 * 1024 {
                        continue;
                    }
                    buf.extend_from_slice(data);
                    if kind == 4 {
                        visit(&buf);
                    } else {
                        fragments = Some(buf);
                    }
                }
                _ => break,
            }
        }
    }
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (value, rest) = bytes.split_at_checked(n)?;
    *bytes = rest;
    Some(value)
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let b = take(bytes, 1)?[0];
        if shift == 63 && b > 1 {
            return None;
        }
        value |= u64::from(b & 127) << shift;
        if b < 128 {
            return Some(value);
        }
    }
    None
}

fn blob<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = usize::try_from(varint(bytes)?).ok()?;
    take(bytes, n)
}

fn batch(mut bytes: &[u8], source: &'static str, partials: &[PathBuf], entries: &mut HashMap<Vec<u8>, Entry>) -> Option<()> {
    let header = take(&mut bytes, 12)?;
    let count = u32::from_le_bytes(header[8..].try_into().ok()?);
    for _ in 0..count {
        let kind = take(&mut bytes, 1)?[0];
        let key = blob(&mut bytes)?;
        let value = match kind {
            0 => None,
            1 => Some(blob(&mut bytes)?),
            _ => return None,
        };
        if !key.windows(10).any(|s| s == b"_download,") {
            continue;
        }
        entries.remove(key);
        if let Some(entry) = value.and_then(|data| download(data, source, partials)) {
            entries.insert(key.to_vec(), entry);
        }
    }
    Some(())
}

// Return a protobuf field by its encoded tag (field number and wire type).
fn field(mut bytes: &[u8], wanted: u64) -> Option<&[u8]> {
    while !bytes.is_empty() {
        let tag = varint(&mut bytes)?;
        let value = match tag & 7 {
            0 => {
                let start = bytes;
                varint(&mut bytes)?;
                &start[..start.len() - bytes.len()]
            }
            1 => take(&mut bytes, 8)?,
            2 => blob(&mut bytes)?,
            5 => take(&mut bytes, 4)?,
            _ => return None,
        };
        if tag == wanted {
            return Some(value);
        }
    }
    None
}

fn file_path(bytes: &[u8]) -> Option<PathBuf> {
    let payload = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let len = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if payload != bytes.len() - 4 || len == 0 || len > (bytes.len() - 8) / 2 {
        return None;
    }
    let words: Vec<_> = bytes[8..8 + len * 2].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let path = String::from_utf16(&words).ok()?;
    (!path.contains('\0')).then(|| PathBuf::from(path))
}

fn download(data: &[u8], source: &'static str, partials: &[PathBuf]) -> Option<Entry> {
    // DownloadDBEntry.download_info (1) -> in_progress_info (4).
    let info = field(field(data, 10)?, 34)?;
    if field(info, 168).is_some_and(|mut state| varint(&mut state) != Some(0)) {
        return None;
    }
    let current = file_path(field(info, 106)?)?;
    let current = partials.iter().find(|p| p.as_os_str().eq_ignore_ascii_case(current.as_os_str()))?;
    let target = file_path(field(info, 114)?)?;
    if !target.parent()?.as_os_str().eq_ignore_ascii_case(current.parent()?.as_os_str()) || target.file_name()?.to_str()?.contains(':') {
        return None;
    }
    let total = field(info, 80).and_then(|mut b| varint(&mut b)).filter(|n| *n <= i64::MAX as u64).unwrap_or(0);
    Some(Entry { source, current: current.clone(), target, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(mut n: u64) -> Vec<u8> {
        let mut bytes = vec![];
        while n >= 128 {
            bytes.push(n as u8 | 128);
            n >>= 7;
        }
        bytes.push(n as u8);
        bytes
    }

    fn tagged(tag: u8, data: &[u8]) -> Vec<u8> {
        [vec![tag], number(data.len() as u64), data.to_vec()].concat()
    }

    fn path(tag: u8, p: &Path) -> Vec<u8> {
        let bytes: Vec<_> = p.to_str().unwrap().encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut pickle = ((bytes.len() / 2) as u32).to_le_bytes().to_vec();
        pickle.extend(bytes);
        pickle.resize(pickle.len().next_multiple_of(4), 0);
        let mut data = (pickle.len() as u32).to_le_bytes().to_vec();
        data.extend(pickle);
        tagged(tag, &data)
    }

    fn record(kind: u8, data: &[u8]) -> Vec<u8> {
        let mut log = vec![0; 4];
        log.extend((data.len() as u16).to_le_bytes());
        log.push(kind);
        log.extend(data);
        log
    }

    #[test]
    fn reads_chromium_profiles_and_ignores_unmatched_partials() {
        let root = std::env::temp_dir().join(format!("smooth-chromium-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let unknown = root.join("unknown.crdownload");
        fs::write(&unknown, []).unwrap();
        let mut index = Index::default();
        for (source, folder) in BROWSERS {
            let profile = if source == "Chrome" { "Default" } else { "Profile 12" };
            let db = root.join(folder).join("User Data").join(profile).join("shared_proto_db");
            fs::create_dir_all(&db).unwrap();
            let part = root.join(format!("{source}.crdownload"));
            let target = root.join("Próbka 🦀.zip");
            fs::write(&part, [1]).unwrap();
            let total = 5_000_000_000;
            let info = [vec![80], number(total), path(106, &part), path(114, &target)].concat();
            let mut op = vec![0; 8];
            op.extend(1u32.to_le_bytes());
            op.extend(tagged(1, b"prefix_download,123"));
            let value = tagged(10, &tagged(34, &info));
            op.extend(number(value.len() as u64));
            op.extend(value);
            let log = db.join("000003.log");
            fs::write(&log, record(1, &op)).unwrap();
            index.scan(&root, &root, Instant::now() + Duration::from_secs(3));
            assert_eq!(index.files.len(), 1);
            let file = &index.files[0];
            assert_eq!((file.source, &file.target, file.total), (source, &target, total));
            fs::remove_file(part).unwrap();
            fs::remove_file(log).unwrap();
            for dir in db.ancestors().take_while(|d| *d != root) {
                fs::remove_dir(dir).unwrap();
            }
        }
        fs::remove_file(unknown).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn joins_fragments_and_skips_unfinished_records() {
        let data = vec![42; 32768 - 7];
        let log = [record(2, &data), record(4, &[12, 34]), record(1, &[1, 2, 3])].concat();
        let mut lengths = vec![];
        batches(&log[..log.len() - 1], |b| lengths.push(b.len()));
        assert_eq!(lengths, [data.len() + 2]);
        assert!(varint(&mut &[255; 10][..]).is_none());
        assert!(file_path(&[0; 7]).is_none());
    }
}
