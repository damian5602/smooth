//! File-name index. Store the parent path once per directory and fold names once per scan.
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
    // Parallel NUL-separated strings avoid allocating two strings per file.
    names: String,
    keys: String,
    folders: HashSet<String>,
    count: usize,
}

impl Listing {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn add(&mut self, name: String, folder: bool) {
        self.names.push_str(&name);
        self.names.push('\0');
        self.keys.extend(name.chars().map(fold));
        self.keys.push('\0');
        self.count += 1;
        if folder {
            self.folders.insert(name);
        }
    }
}

#[derive(Default)]
pub struct Catalog {
    dirs: HashMap<PathBuf, Listing>,
    count: usize,
}

impl Catalog {
    pub fn count(&self) -> usize {
        self.count
    }

    /// Store the original names once. Folded search keys are rebuilt on load.
    pub fn write_snapshot(&self, mut write: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let mut batch = Vec::new();
        for (dir, list) in &self.dirs {
            serde_json::to_writer(&mut batch, &(dir, &list.names, &list.folders))?;
            batch.push(b'\n');
            if batch.len() >= 2 << 20 {
                write(&batch)?;
                batch.clear();
            }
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
            let count = names.bytes().filter(|&b| b == 0).count();
            let keys = names.chars().map(fold).collect();
            self.dirs.insert(dir, Listing { names, keys, folders, count });
            self.count += count;
        }
        Some(())
    }

    pub fn contains(&self, dir: &Path) -> bool {
        self.dirs.contains_key(dir)
    }

    pub fn has_parent_entry(&self, dir: &Path) -> bool {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else { return false };
        dir.parent().and_then(|p| self.dirs.get(p)).is_some_and(|p| p.folders.contains(name))
    }

    fn remove(&mut self, dir: PathBuf) {
        let mut pending = vec![dir];
        while let Some(dir) = pending.pop() {
            if let Some(old) = self.dirs.remove(&dir) {
                self.count -= old.count;
                pending.extend(old.folders.iter().map(|name| dir.join(name)));
            }
        }
    }

    /// Reconcile one directory. A rename is a removal and a new subtree, even across parents.
    pub fn replace(&mut self, dir: PathBuf, listing: Listing, full: bool) -> Vec<PathBuf> {
        let old = self.dirs.remove(&dir).unwrap_or_default();
        self.count -= old.count;
        for gone in old.folders.difference(&listing.folders) {
            self.remove(dir.join(gone));
        }
        let scan = listing.folders.iter().filter(|name| full || !old.folders.contains(*name)).map(|name| dir.join(name)).collect();
        self.count += listing.count;
        self.dirs.insert(dir, listing);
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
        for (dir, list) in &self.dirs {
            if !list.keys.contains(longest) {
                continue;
            }
            for (key, name) in list.keys.split_terminator('\0').zip(list.names.split_terminator('\0')) {
                if terms.iter().all(|word| key.contains(word)) {
                    // Exact names, then prefixes, then other occurrences. Stable ties across scans.
                    let rank = if key == exact {
                        0
                    } else if key.starts_with(&terms[0]) {
                        1
                    } else {
                        2
                    };
                    let item = (rank, key.len(), name, dir);
                    if best.len() < max {
                        best.push(item);
                    } else if let Some(mut worst) = best.peek_mut() {
                        if item < *worst {
                            *worst = item;
                        }
                    }
                }
            }
        }
        best.into_sorted_vec()
            .into_iter()
            .map(|(_, _, name, dir)| Hit { name: name.into(), path: dir.join(name).to_string_lossy().into_owned(), folder: self.dirs[dir].folders.contains(name) })
            .collect()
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
            let folder = format!("dir-{n}");
            top.add(folder.clone(), true);
            let mut list = Listing::default();
            for i in 0..2000 {
                list.add(format!("Zażółć.{i}.some_long_file_name_for_testing"), false);
            }
            catalog.replace(root.join(folder), list, true);
        }
        catalog.replace(root.clone(), top, true);
        let mut restored = Catalog::default();
        let mut blocks = 0;
        catalog
            .write_snapshot(|b| {
                blocks += 1;
                restored.restore_batch(b, std::slice::from_ref(&root)).unwrap();
                Ok(())
            })
            .unwrap();
        assert!(blocks > 1);
        assert_eq!(restored.count(), catalog.count());
        assert!(restored.search(["dir-3".into()].into_iter(), 1)[0].folder);
        assert_eq!(restored.search(["zazolc".into()].into_iter(), 2).len(), 2);
        restored.replace(root, Listing::default(), true);
        assert_eq!(restored.count(), 0);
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
