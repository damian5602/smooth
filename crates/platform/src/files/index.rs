//! One background catalog for the local disks. Only the worker touches file names or scans directories.
mod cache;
use super::{words, Hit};
use crate::{util::thread, Post};
use smooth_core::file_index::Listing;
use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Progress {
    pub count: usize,
    pub scanning: bool,
    pub previous: usize,
    pub incomplete: bool,
    pub save_failed: bool,
}

impl Progress {
    /// The total is unknown until the walk ends. Never report completion while work remains.
    pub fn estimate(&self) -> Option<u8> {
        if !self.scanning || self.previous == 0 {
            return None;
        }
        Some((self.count.saturating_mul(100) / self.previous).min(99) as u8)
    }
}

enum Work {
    Query(String, usize, Box<dyn FnOnce(Vec<Hit>) + Send>),
    Memory(Post<serde_json::Value>),
    Changed(Vec<PathBuf>),
    Rescan(PathBuf),
    Unwatched,
    Forget,
    Stop,
}

pub type PickerSearch = Box<dyn Fn(String) -> Option<Vec<String>> + Send>;

pub struct Index {
    tx: Sender<Work>,
    stop: Option<Arc<OwnedHandle>>,
    progress: Arc<Mutex<Progress>>,
}

impl Index {
    pub fn start(changed: Post<()>, refresh: bool) -> Self {
        Self::new(changed, crate::util::data_dir().join("index-count.json"), refresh, || crate::stats::fixed().into_iter().map(|d| PathBuf::from(format!("{d}:\\"))).collect())
    }

    fn new(changed: Post<()>, history: PathBuf, refresh: bool, roots: impl FnOnce() -> Vec<PathBuf> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let stop = unsafe { CreateEventW(None, true, false, None) }.ok().map(|h| Arc::new(unsafe { OwnedHandle::from_raw_handle(h.0) }));
        let progress = Arc::new(Mutex::new(Progress { scanning: true, ..Default::default() }));
        let index = Self { tx: tx.clone(), stop: stop.clone(), progress: progress.clone() };
        thread("file-index", move || {
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let previous: usize = smooth_core::store::load(&history);
            if previous > 0 {
                progress.lock().unwrap().previous = previous;
                changed(());
            }
            let roots = roots();
            let mut incomplete = roots.is_empty();
            for root in &roots {
                let (ready, wait) = channel();
                let (root, send, event) = (root.clone(), tx.clone(), stop.clone());
                thread("file-watch", move || {
                    if let Some(event) = event {
                        if !watch(root, &event, &send, ready) {
                            let _ = send.send(Work::Unwatched);
                        }
                    }
                });
                // Arm before scanning so changes during the initial walk are not lost.
                incomplete |= wait.recv().is_err();
            }
            run(roots, rx, incomplete, &history, previous, refresh, |p| {
                *progress.lock().unwrap() = p;
                changed(());
            });
        });
        index
    }

    pub fn picker(&self) -> PickerSearch {
        let tx = self.tx.clone();
        Box::new(move |query| {
            let (send, receive) = channel();
            tx.send(Work::Query(
                query,
                1200,
                Box::new(move |hits| {
                    let _ = send.send(hits);
                }),
            ))
            .ok()?;
            let hits = receive.recv_timeout(Duration::from_secs(2)).ok()?;
            Some(hits.into_iter().map(|h| h.path).collect())
        })
    }

    pub fn forget(self) {
        let _ = self.tx.send(Work::Forget);
    }

    pub fn memory(&self, reply: Post<serde_json::Value>) {
        if self.tx.send(Work::Memory(reply.clone())).is_err() {
            reply(serde_json::Value::Null);
        }
    }

    pub fn progress(&self) -> Progress {
        *self.progress.lock().unwrap()
    }

    pub fn search(&self, query: String, max: usize, reply: impl FnOnce(Vec<Hit>) + Send + 'static) {
        let _ = self.tx.send(Work::Query(query, max, Box::new(reply)));
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = self.tx.send(Work::Stop);
        if let Some(event) = &self.stop {
            let _ = unsafe { SetEvent(HANDLE(event.as_raw_handle())) };
        }
    }
}

fn read(dir: &Path) -> Option<Listing> {
    // A queued directory may have been replaced by a junction since its parent was read.
    if fs::symlink_metadata(dir).ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return None;
    }
    let mut listing = Listing::default();
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            continue;
        }
        let folder = meta.is_dir();
        if folder && ["AppData", "Start Menu", "$Recycle.Bin", "System Volume Information"].iter().any(|skip| name.eq_ignore_ascii_case(skip)) {
            continue;
        }
        listing.add(name, folder);
    }
    Some(listing)
}

fn run(roots: Vec<PathBuf>, rx: Receiver<Work>, mut incomplete: bool, history: &Path, previous: usize, refresh: bool, post: impl Fn(Progress)) {
    let snapshot = history.with_file_name("file-index.bin");
    let restored = if refresh { None } else { cache::load(&snapshot, &roots) };
    let warm = restored.is_some();
    let mut catalog = restored.unwrap_or_default();
    let mut scanned = 0usize;
    let mut pending = VecDeque::new();
    let mut save_failed = false;
    // Make personal files searchable before large system directories.
    let home = super::home().map(PathBuf::from);
    let priority = |dir: PathBuf| (!home.as_ref().is_some_and(|p| p.starts_with(&dir) || dir.starts_with(p)), dir);
    let mut full: BTreeSet<_> = roots.iter().cloned().map(priority).collect();
    let mut changed = BTreeSet::new();
    let mut last = Instant::now();
    let mut dirty = true;
    let mut building = true;
    loop {
        let idle = full.is_empty() && changed.is_empty();
        if (dirty || building && idle) && (idle || last.elapsed() >= Duration::from_secs(1)) {
            let count = if building && !idle { scanned } else { catalog.count() };
            if building && idle {
                building = false;
                if !incomplete {
                    if count != previous {
                        let _ = smooth_core::store::save(history, &count);
                    }
                    // Keep answering searches between blocks, even on a large disk.
                    save_failed = cache::save(&snapshot, &catalog, || {
                        for work in rx.try_iter().take(512) {
                            match work {
                                Work::Query(query, max, reply) => reply(catalog.search(words(&query), max)),
                                Work::Stop | Work::Forget => {
                                    pending.push_back(work);
                                    return false;
                                }
                                _ => pending.push_back(work),
                            }
                        }
                        true
                    })
                    .is_err();
                }
                // Release temporary directory paths and compression buffers after the initial walk.
                crate::util::give_back();
            }
            post(Progress { count, scanning: building, previous, incomplete, save_failed });
            last = Instant::now();
            dirty = false;
        }
        let first = pending.pop_front().or_else(|| if idle { rx.recv().ok() } else { rx.try_recv().ok() });
        if idle && first.is_none() {
            return;
        }
        // A bulk copy can generate many notifications for the same parent.
        for work in first.into_iter().chain(pending.drain(..)).chain(rx.try_iter().take(512)) {
            match work {
                Work::Stop => return,
                Work::Forget => {
                    cache::clear(&snapshot);
                    let _ = fs::remove_file(history);
                    return;
                }
                Work::Query(query, max, reply) => {
                    let mut hits = catalog.search(words(&query), max);
                    if warm && building {
                        hits.retain(|h| fs::symlink_metadata(&h.path).is_ok_and(|m| m.is_dir() == h.folder && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0));
                    }
                    reply(hits);
                }
                Work::Memory(reply) => reply(catalog.memory()),
                Work::Changed(paths) => changed.extend(paths.into_iter().filter(|dir| catalog.contains(dir))),
                Work::Rescan(root) => {
                    full.insert(priority(root));
                }
                Work::Unwatched => {
                    incomplete = true;
                    dirty = true;
                }
            }
        }
        let recursive = changed.is_empty();
        let Some(dir) = changed.pop_first().or_else(|| full.pop_first().map(|(_, dir)| dir)) else { continue };
        if !roots.contains(&dir) && !catalog.has_parent_entry(&dir) {
            continue;
        }
        let listing = read(&dir);
        incomplete |= listing.is_none() && roots.contains(&dir);
        let listing = listing.unwrap_or_default();
        if building && recursive {
            scanned += listing.count();
        }
        full.extend(catalog.replace(dir, listing, recursive).into_iter().map(priority));
        dirty = true;
    }
}

/// A notification describes a relative name. Refresh its parent for both halves of a rename.
fn parents(root: &Path, mut bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let mut dirs = BTreeSet::new();
    loop {
        let offset = u32::from_le_bytes(*bytes.first_chunk()?) as usize;
        let size = u32::from_le_bytes(*bytes.get(8..)?.first_chunk()?) as usize;
        let (pairs, rest) = bytes.get(12..)?.get(..size)?.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let name = String::from_utf16(&pairs.iter().map(|p| u16::from_le_bytes(*p)).collect::<Vec<_>>()).ok()?;
        let path = Path::new(&name);
        if path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            dirs.insert(root.join(path.parent()?));
        }
        if offset == 0 {
            return Some(dirs.into_iter().collect());
        }
        if offset < 12 + size {
            return None;
        }
        bytes = bytes.get(offset..)?;
    }
}

fn watch(root: PathBuf, stop: &OwnedHandle, tx: &Sender<Work>, ready: Sender<()>) -> bool {
    let Ok(file) = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY.0).custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED).0).open(&root) else {
        return false;
    };
    let dir = HANDLE(file.as_raw_handle());
    let handles = [HANDLE(stop.as_raw_handle()), dir];
    let mut buffer = vec![0u32; 16384];
    let mut ready = Some(ready);
    loop {
        let mut io = OVERLAPPED::default();
        let mut n = 0;
        // Only one operation is outstanding on this directory handle. Finish it before dropping the buffer.
        unsafe {
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
            if ReadDirectoryChangesW(dir, buffer.as_mut_ptr().cast(), (buffer.len() * 4) as u32, true, filter, None, Some(&mut io), None).is_err() {
                return false;
            }
            if let Some(first) = ready.take() {
                let _ = first.send(());
            }
            let wait = WaitForMultipleObjects(&handles, false, INFINITE);
            if wait.0 != WAIT_OBJECT_0.0 + 1 {
                let _ = CancelIoEx(dir, Some(&io));
                let _ = GetOverlappedResult(dir, &io, &mut n, true);
                return wait == WAIT_OBJECT_0;
            }
            if GetOverlappedResult(dir, &io, &mut n, true).is_err() {
                return false;
            }
        }
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer.len() * 4) };
        // A zero length means Windows ran out of notification space.
        let work = parents(&root, &bytes[..n as usize]).map_or_else(|| Work::Rescan(root.clone()), Work::Changed);
        if tx.send(work).is_err() {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_needs_a_baseline_and_stays_below_completion() {
        let mut p = Progress { scanning: true, count: 37, ..Default::default() };
        assert_eq!(p.estimate(), None);
        p.previous = 100;
        assert_eq!(p.estimate(), Some(37));
        p.count = 110;
        assert_eq!(p.estimate(), Some(99));
        p.scanning = false;
        assert_eq!(p.estimate(), None);
    }

    #[test]
    fn warm_start_serves_cached_files_before_walk_and_filters_deleted_paths() {
        let root = std::env::temp_dir().join(format!("smooth-warm-index-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let history = root.join("index-count.json");
        let path = root.join("file-index.bin");
        let mut catalog = smooth_core::file_index::Catalog::default();
        let mut listing = Listing::default();
        let name = "Łódź cached.pdf";
        listing.add(name.into(), false);
        listing.add("deleted cached.pdf".into(), false);
        catalog.replace(root.clone(), listing, true);
        fs::write(root.join(name), []).unwrap();
        cache::save(&path, &catalog, || true).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"cached"));
        assert!(cache::save(&path, &catalog, || false).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(cache::load(&path, &[root.join("other")]).is_none());
        for refresh in [false, true] {
            let (tx, rx) = channel();
            let (reply, hits) = channel();
            tx.send(Work::Query("cached".into(), 8, Box::new(move |v| reply.send(v).unwrap()))).unwrap();
            tx.send(Work::Stop).unwrap();
            run(vec![root.clone()], rx, false, &history, 2, refresh, |_| {});
            let found = hits.recv().unwrap();
            assert_eq!(found.len(), usize::from(!refresh));
            if !refresh {
                assert_eq!(found[0].name, name);
            }
        }
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(cache::load(&path, std::slice::from_ref(&root)).is_none());
        fs::write(&path, u32::MAX.to_le_bytes()).unwrap();
        assert!(cache::load(&path, std::slice::from_ref(&root)).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn watches_create_rename_move_delete_and_stop() {
        let root = std::env::temp_dir().join(format!("smooth-index-test-{}-{}", std::process::id(), crate::util::now()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("AppData")).unwrap();
        fs::write(root.join("AppData/hidden.txt"), []).unwrap();
        fs::write(root.join("first.txt"), []).unwrap();
        let (tx, rx) = channel();
        let dir = root.clone();
        let index = Index::new(
            Arc::new(move |_| {
                let _ = tx.send(());
            }),
            root.join("AppData/index-count.json"),
            false,
            move || vec![dir],
        );
        let until = |count, query: &str, expected: &[&str]| {
            let start = Instant::now();
            loop {
                let (tx, hits) = channel();
                index.search(query.into(), 8, move |v| {
                    let _ = tx.send(v);
                });
                let hits = hits.recv_timeout(Duration::from_secs(3)).unwrap();
                let p = index.progress();
                assert!(!p.incomplete, "{p:?}");
                if !p.scanning && p.count == count && hits.iter().map(|h| h.name.as_str()).eq(expected.iter().copied()) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(8) && rx.recv_timeout(Duration::from_secs(3)).is_ok(), "{query}: {p:?}, {hits:?}");
            }
        };
        until(1, "txt", &["first.txt"]);
        fs::create_dir(root.join("docs")).unwrap();
        fs::write(root.join("docs/Łódź 2026.pdf"), []).unwrap();
        until(3, "2026 lodz", &["Łódź 2026.pdf"]);
        fs::rename(root.join("docs"), root.join("inbox")).unwrap();
        until(3, "inbox", &["inbox"]);
        fs::rename(root.join("inbox/Łódź 2026.pdf"), root.join("final.pdf")).unwrap();
        until(3, "pdf", &["final.pdf"]);
        fs::rename(root.join("final.pdf"), root.join("inbox/done.pdf")).unwrap();
        until(3, "pdf", &["done.pdf"]);
        fs::remove_dir_all(root.join("inbox")).unwrap();
        until(1, "pdf", &[]);
        fs::create_dir(root.join("batch")).unwrap();
        for n in 0..256 {
            fs::write(root.join(format!("batch/report-{n}.txt")), []).unwrap();
        }
        until(258, "report-255", &["report-255.txt"]);
        drop(index);
        while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        let history = root.join("AppData/index-count.json");
        assert_eq!(fs::read_to_string(&history).unwrap(), "1");
        let dir = root.clone();
        let (tx, rx) = channel();
        let again = Index::new(
            Arc::new(move |_| {
                let _ = tx.send(());
            }),
            history,
            false,
            move || vec![dir],
        );
        while again.progress().scanning {
            rx.recv_timeout(Duration::from_secs(3)).unwrap();
        }
        assert_eq!(again.progress().previous, 1);
        assert_eq!(again.progress().count, 258);
        assert!(!again.progress().save_failed);
        let path = root.join("AppData/file-index.bin");
        let restored = cache::load(&path, std::slice::from_ref(&root)).unwrap();
        assert_eq!(restored.count(), 258);
        assert_eq!(restored.search(words("report-255"), 8)[0].name, "report-255.txt");
        again.forget();
        while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
        assert!(!path.exists() && !root.join("AppData/index-count.json").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
