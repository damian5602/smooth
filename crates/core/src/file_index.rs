//! File-name index. Only roots store full paths. Children point into their parent’s name buffer.
use crate::search::fold;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

#[derive(Default)]
pub struct Listing {
    names: String,
    folders: Vec<usize>,
    count: usize,
}

impl Listing {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn add(&mut self, name: String, folder: bool) {
        if folder {
            self.folders.push(self.names.len());
        }
        self.names.push_str(&name);
        self.names.push('\0');
        self.count += 1;
    }

    fn pack(mut self) -> Directory {
        self.folders.sort_unstable_by_key(|&offset| folder_at(&self.names, offset));
        let text = self.names;
        let keys = if text.is_ascii() {
            if text.bytes().any(|b| b.is_ascii_uppercase()) {
                Keys::Ascii
            } else {
                Keys::Shared
            }
        } else if text.chars().any(|c| fold(c) != c) {
            Keys::Unicode
        } else {
            Keys::Shared
        };
        Directory { text: text.into_boxed_str(), keys, folders: self.folders.into_iter().map(|offset| Folder { offset, child: NONE }).collect(), parent: NONE, offset: 0 }
    }
}

#[derive(Default)]
enum Keys {
    #[default]
    Shared,
    Ascii,
    Unicode,
}

fn folder_at(names: &str, offset: usize) -> &str {
    names[offset..].split_once('\0').unwrap().0
}

// IDs refer to slots, so moving the vector or refreshing a sibling never invalidates a link.
const NONE: usize = usize::MAX;

#[derive(Default)]
struct Directory {
    text: Box<str>,
    keys: Keys,
    folders: Box<[Folder]>,
    parent: usize,
    offset: usize,
}

struct Folder {
    offset: usize,
    child: usize,
}

impl Directory {
    fn names(&self) -> &str {
        &self.text
    }

    fn count(&self) -> usize {
        self.names().bytes().filter(|&b| b == 0).count()
    }

    // A query needs only one scratch buffer, even for millions of names.
    fn keys<'a>(&'a self, scratch: &'a mut String) -> &'a str {
        match self.keys {
            Keys::Shared => &self.text,
            Keys::Ascii => {
                scratch.clear();
                scratch.push_str(&self.text);
                scratch.make_ascii_lowercase();
                scratch
            }
            Keys::Unicode => {
                scratch.clear();
                scratch.extend(self.text.chars().map(fold));
                scratch
            }
        }
    }

    fn folders(&self) -> impl Iterator<Item = &str> {
        self.folders.iter().map(|f| folder_at(self.names(), f.offset))
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.folders.binary_search_by(|f| folder_at(self.names(), f.offset).cmp(name)).ok()
    }

    fn has_folder(&self, name: &str) -> bool {
        self.find(name).is_some()
    }
}

#[derive(Default)]
pub struct Catalog {
    roots: HashMap<PathBuf, usize>,
    pending: HashMap<PathBuf, usize>,
    dirs: Vec<Directory>,
    free: Vec<usize>,
    count: usize,
}

impl Catalog {
    pub fn count(&self) -> usize {
        self.count
    }

    /// Owned buffers only. Allocator overhead and temporary query data are excluded.
    pub fn memory(&self) -> serde_json::Value {
        let names: usize = self.dirs.iter().map(|d| d.text.len()).sum();
        let links: usize = self.dirs.iter().map(|d| size_of_val(&*d.folders)).sum();
        let slots = self.dirs.capacity() * size_of::<Directory>() + self.free.capacity() * size_of::<usize>();
        serde_json::json!({
            "directories": self.dirs.len()-self.free.len(), "entries": self.count,
            "directory_table_bytes": slots, "names_bytes": names, "folder_links_bytes": links,
            "total_bytes": slots + names + links
        })
    }

    fn id(&self, dir: &Path) -> Option<usize> {
        let (mut id, rest) = self.roots.iter().find_map(|(root, &id)| dir.strip_prefix(root).ok().map(|rest| (id, rest)))?;
        for part in rest {
            let d = &self.dirs[id];
            id = d.folders[d.find(part.to_str()?)?].child;
            if id == NONE {
                return None;
            }
        }
        Some(id)
    }

    fn parent_entry(&self, dir: &Path) -> Option<(usize, usize)> {
        let parent = self.id(dir.parent()?)?;
        Some((parent, self.dirs[parent].find(dir.file_name()?.to_str()?)?))
    }

    fn path(&self, mut id: usize) -> PathBuf {
        let mut parts = Vec::new();
        while self.dirs[id].parent != NONE {
            let d = &self.dirs[id];
            id = d.parent;
            parts.push(folder_at(self.dirs[id].names(), d.offset));
        }
        let mut path = self.roots.iter().find(|(_, root)| **root == id).unwrap().0.clone();
        path.extend(parts.into_iter().rev());
        path
    }

    fn allocate(&mut self, listing: Directory) -> usize {
        self.count += listing.count();
        if let Some(id) = self.free.pop() {
            self.dirs[id] = listing;
            return id;
        }
        if self.dirs.len() == self.dirs.capacity() {
            self.dirs.reserve_exact((self.dirs.len() / 8).max(64));
        }
        self.dirs.push(listing);
        self.dirs.len() - 1
    }

    fn link(&mut self, parent: usize, slot: usize, id: usize) {
        let f = &mut self.dirs[parent].folders[slot];
        f.child = id;
        let offset = f.offset;
        self.dirs[id].parent = parent;
        self.dirs[id].offset = offset;
    }

    /// Keep the snapshot format independent of the in-memory layout. Parents precede children.
    pub fn write_snapshot(&self, mut write: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let mut batch = Vec::new();
        let mut stack: Vec<_> = self.roots.iter().map(|(root, &id)| (root.clone(), id)).collect();
        while let Some((dir, id)) = stack.pop() {
            let list = &self.dirs[id];
            serde_json::to_writer(&mut batch, &(&dir, list.names(), list.folders().collect::<Vec<_>>()))?;
            batch.push(b'\n');
            if batch.len() >= 2 << 20 {
                write(&batch)?;
                batch.clear();
            }
            stack.extend(list.folders.iter().filter(|f| f.child != NONE).map(|f| (dir.join(folder_at(list.names(), f.offset)), f.child)));
        }
        if !batch.is_empty() {
            write(&batch)?;
        }
        Ok(())
    }

    pub fn restore_batch(&mut self, bytes: &[u8], roots: &[PathBuf]) -> Option<()> {
        for record in serde_json::Deserializer::from_slice(bytes).into_iter::<(PathBuf, String, HashSet<String>)>() {
            let (dir, names, folders) = record.ok()?;
            if !roots.iter().any(|root| dir.starts_with(root)) || dir.components().any(|c| c == std::path::Component::ParentDir) || self.contains(&dir) {
                return None;
            }
            let valid = |name: &str| !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0']);
            if !folders.iter().all(|s| valid(s)) || !names.split_terminator('\0').all(valid) {
                return None;
            }
            if !names.is_empty() && !names.ends_with('\0') {
                return None;
            }
            let mut list = Listing::default();
            let mut offset = 0;
            for name in names.split_terminator('\0') {
                if folders.contains(name) {
                    list.folders.push(offset);
                }
                offset += name.len() + 1;
            }
            if list.folders.len() != folders.len() {
                return None;
            }
            list.names = names;
            let id = self.allocate(list.pack());
            if roots.contains(&dir) {
                self.roots.insert(dir.clone(), id);
            } else if let Some((parent, slot)) = self.parent_entry(&dir) {
                self.link(parent, slot, id);
            } else {
                if self.pending.insert(dir, id).is_some() {
                    return None;
                }
                continue;
            }
            // Older snapshots stored directories in arbitrary order.
            if !self.pending.is_empty() {
                let mut stack = vec![(dir, id)];
                while let Some((path, parent)) = stack.pop() {
                    for i in 0..self.dirs[parent].folders.len() {
                        let d = &self.dirs[parent];
                        let child = path.join(folder_at(d.names(), d.folders[i].offset));
                        if let Some(id) = self.pending.remove(&child) {
                            self.link(parent, i, id);
                            stack.push((child, id));
                        }
                    }
                }
            }
        }
        Some(())
    }

    pub fn finish_restore(mut self, roots: &[PathBuf]) -> Option<Self> {
        if !self.pending.is_empty() || !roots.iter().all(|r| self.contains(r)) {
            return None;
        }
        self.pending.shrink_to_fit();
        Some(self)
    }

    pub fn contains(&self, dir: &Path) -> bool {
        self.id(dir).is_some()
    }

    pub fn has_parent_entry(&self, dir: &Path) -> bool {
        self.parent_entry(dir).is_some()
    }

    fn remove_children(&mut self, old: Directory) {
        self.count -= old.count();
        let mut pending = Vec::new();
        let children = |d: Directory| d.folders.into_vec().into_iter().map(|f| f.child).filter(|&id| id != NONE);
        pending.extend(children(old));
        while let Some(id) = pending.pop() {
            let removed = std::mem::take(&mut self.dirs[id]);
            self.count -= removed.count();
            self.free.push(id);
            pending.extend(children(removed));
        }
    }

    pub fn replace(&mut self, dir: PathBuf, listing: Listing, full: bool) -> Vec<PathBuf> {
        let Some(id) = self.id(&dir) else {
            let listing = listing.pack();
            let scan = listing.folders().map(|name| dir.join(name)).collect();
            let id = self.allocate(listing);
            if let Some((parent, slot)) = self.parent_entry(&dir) {
                self.link(parent, slot, id);
            } else {
                self.roots.insert(dir, id);
            }
            return scan;
        };
        let old = &self.dirs[id];
        if listing.names == old.names() && listing.folders.len() == old.folders.len() && listing.folders.iter().all(|&offset| old.has_folder(folder_at(&listing.names, offset))) {
            return if full { old.folders().map(|name| dir.join(name)).collect() } else { Vec::new() };
        }
        let mut next = listing.pack();
        (next.parent, next.offset) = (old.parent, old.offset);
        let mut old = std::mem::replace(&mut self.dirs[id], next);
        self.count += self.dirs[id].count();
        let mut scan = Vec::new();
        for i in 0..self.dirs[id].folders.len() {
            let d = &self.dirs[id];
            let name = folder_at(d.names(), d.folders[i].offset);
            let child = old.find(name).map_or(NONE, |j| std::mem::replace(&mut old.folders[j].child, NONE));
            if full || child == NONE {
                scan.push(dir.join(name));
            }
            if child != NONE {
                self.link(id, i, child);
            }
        }
        self.remove_children(old);
        scan
    }

    pub fn search(&self, words: impl Iterator<Item = String>, max: usize) -> Vec<Hit> {
        let terms: Vec<String> = words.map(|w| w.chars().map(fold).collect()).filter(|s: &String| !s.is_empty()).collect();
        let Some(longest) = terms.iter().max_by_key(|s| s.len()) else { return vec![] };
        if max == 0 {
            return vec![];
        }
        let exact = terms.join(" ");
        let mut best = BinaryHeap::new();
        let mut scratch = String::new();
        for (id, list) in self.dirs.iter().enumerate() {
            let keys = list.keys(&mut scratch);
            if !keys.contains(longest) {
                continue;
            }
            for (key, name) in keys.split_terminator('\0').zip(list.names().split_terminator('\0')) {
                if !terms.iter().all(|word| key.contains(word)) {
                    continue;
                }
                let rank = if key == exact {
                    0
                } else if key.starts_with(&terms[0]) {
                    1
                } else {
                    2
                };
                let score = (rank, key.len(), name);
                // Only reconstruct paths for contenders, including ties on duplicate names.
                if best.len() == max && best.peek().is_some_and(|(worst, _, _)| score > *worst) {
                    continue;
                }
                let item = (score, self.path(id), list.has_folder(name));
                if best.len() < max {
                    best.push(item);
                } else if let Some(mut worst) = best.peek_mut() {
                    if item < *worst {
                        *worst = item;
                    }
                }
            }
        }
        best.into_sorted_vec().into_iter().map(|((_, _, name), dir, folder)| Hit { name: name.into(), path: dir.join(name).to_string_lossy().into_owned(), folder }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_round_trips_across_blocks_and_reconciles_renamed_folders() {
        let root = PathBuf::from("root");
        let mut catalog = Catalog::default();
        let mut top = Listing::default();
        for n in 0..32 {
            top.add(format!("dir-{n}"), true);
        }
        catalog.replace(root.clone(), top, true);
        for n in 0..32 {
            let folder = format!("dir-{n}");
            let mut list = Listing::default();
            for i in 0..2000 {
                list.add(format!("Zażółć.{i}.some_long_file_name_for_testing"), false);
            }
            catalog.replace(root.join(folder), list, true);
        }
        let mut restored = Catalog::default();
        let mut blocks = 0;
        catalog
            .write_snapshot(|b| {
                blocks += 1;
                restored.restore_batch(b, std::slice::from_ref(&root)).unwrap();
                Ok(())
            })
            .unwrap();
        let mut restored = restored.finish_restore(std::slice::from_ref(&root)).unwrap();
        assert!(blocks > 1);
        assert_eq!(restored.count(), catalog.count());
        assert!(restored.search(["dir-3".into()].into_iter(), 1)[0].folder);
        assert_eq!(restored.search(["zazolc".into()].into_iter(), 2).len(), 2);
        restored.replace(root, Listing::default(), true);
        assert_eq!(restored.count(), 0);
    }

    #[test]
    fn shares_normalized_names_and_tracks_folder_offsets_in_any_order() {
        let mut list = Listing::default();
        list.add("z".into(), true);
        list.add("文.txt".into(), false);
        list.add("a".into(), true);
        let packed = list.pack();
        assert_eq!(packed.keys(&mut String::new()).as_ptr(), packed.names().as_ptr());
        assert_eq!(packed.folders().collect::<Vec<_>>(), ["a", "z"]);
        assert!(packed.has_folder("z"));
        assert!(!packed.has_folder("文.txt"));
    }

    #[test]
    fn reuses_unchanged_directories_but_detects_a_folder_replaced_by_a_file() {
        let root = Path::new("root");
        let listing = |folder| {
            let mut list = Listing::default();
            list.add("Folder".into(), folder);
            list
        };
        let mut catalog = Catalog::default();
        catalog.replace(root.into(), listing(true), true);
        let text = catalog.dirs[catalog.roots[root]].text.as_ptr();
        assert_eq!(catalog.replace(root.into(), listing(true), true), [root.join("Folder")]);
        assert_eq!(catalog.dirs[catalog.roots[root]].text.as_ptr(), text);
        assert!(catalog.replace(root.into(), listing(true), false).is_empty());
        catalog.replace(root.join("Folder"), listing(false), true);
        catalog.replace(root.into(), listing(false), false);
        assert_eq!(catalog.count(), 1);
        assert!(!catalog.search(["folder".into()].into_iter(), 1)[0].folder);
    }

    #[test]
    fn unordered_snapshot_moves_children_and_reuses_slots() {
        let root = PathBuf::from("root");
        let sub = root.join("zażółć");
        let mut c = Catalog::default();
        for row in [serde_json::json!([sub, "First.PDF\0", []]), serde_json::json!([root, "zażółć\0", ["zażółć"]])] {
            c.restore_batch(&serde_json::to_vec(&row).unwrap(), std::slice::from_ref(&root)).unwrap();
        }
        let mut c = c.finish_restore(std::slice::from_ref(&root)).unwrap();
        let mut list = Listing::default();
        list.add("another".into(), false);
        list.add("zażółć".into(), true);
        assert!(c.replace(root.clone(), list, false).is_empty());
        assert_eq!(c.search(["pdf".into()].into_iter(), 8)[0].path, sub.join("First.PDF").to_string_lossy());
        let mut list = Listing::default();
        list.add("new".into(), true);
        c.replace(root.clone(), list, false);
        let mut child = Listing::default();
        child.add("last.pdf".into(), false);
        c.replace(root.join("new"), child, false);
        assert_eq!(c.dirs.len(), 2);
        assert_eq!(c.count(), 2);
        assert_eq!(c.search(["pdf".into()].into_iter(), 8)[0].path, root.join("new").join("last.pdf").to_string_lossy());
        assert_eq!(c.memory()["entries"], 2);
    }

    #[test]
    fn matches_all_words_in_names_only_and_prefers_exact_hits() {
        let mut catalog = Catalog::default();
        let mut listing = Listing::default();
        listing.add("Zażółć raport.PDF".into(), false);
        listing.add("raport".into(), true);
        listing.add("raport.txt".into(), false);
        catalog.replace("parent".into(), listing, true);
        let find = |q: &str, max| catalog.search(q.split_whitespace().map(str::to_string), max);
        assert!(find("parent", 8).is_empty());
        assert!(find("raport", 0).is_empty());
        assert!(find("", 8).is_empty());
        assert!(find("RAPORT", 1)[0].folder);
        assert_eq!(find("pdf ZAZOLC", 8)[0].name, "Zażółć raport.PDF");
        assert_eq!(find("raport", 2)[1].name, "raport.txt");
    }
}
