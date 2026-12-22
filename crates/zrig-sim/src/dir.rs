//! A directory of files. Each has its own page cache, and names have theirs.
//!
//! Syncing a file does not make its name durable. After a power loss any
//! subset of the unsynced creations, renames and removals may have survived,
//! which is the least POSIX promises. A rename is still atomic.

use std::collections::BTreeMap;

use crate::disk::Disk;
use crate::rng::Rng;

/// Changes that take effect together: a name and the file it now means.
type Change = Vec<(String, Option<usize>)>;

#[derive(Debug, Default)]
pub struct Dir {
    files: Vec<Disk>,
    names: BTreeMap<String, usize>,
    durable: BTreeMap<String, usize>,
    unsynced: Vec<Change>,
}

fn apply(names: &mut BTreeMap<String, usize>, change: &Change) {
    for (name, file) in change {
        match file {
            Some(file) => names.insert(name.clone(), *file),
            None => names.remove(name),
        };
    }
}

impl Dir {
    pub fn list(&self) -> Vec<String> {
        self.names.keys().cloned().collect()
    }

    pub fn file(&self, name: &str) -> Option<&Disk> {
        self.names.get(name).map(|f| &self.files[*f])
    }

    pub fn file_mut(&mut self, name: &str) -> Option<&mut Disk> {
        self.names.get(name).map(|f| &mut self.files[*f])
    }

    /// Open `name`, creating it if it is missing.
    pub fn create(&mut self, name: &str) -> &mut Disk {
        let file = match self.names.get(name) {
            Some(file) => *file,
            None => {
                self.files.push(Disk::default());
                let file = self.files.len() - 1;
                self.change(vec![(name.to_owned(), Some(file))]);
                file
            }
        };
        &mut self.files[file]
    }

    /// Returns false if `from` does not exist.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let file = self.names.get(from).copied();
        if file.is_some() && from != to {
            self.change(vec![(from.to_owned(), None), (to.to_owned(), file)]);
        }
        file.is_some()
    }

    /// Returns false if `name` does not exist.
    pub fn remove(&mut self, name: &str) -> bool {
        let exists = self.names.contains_key(name);
        if exists {
            self.change(vec![(name.to_owned(), None)]);
        }
        exists
    }

    /// Another directory with the same files, all of it durable. What `cp` and a
    /// `sync` would make.
    pub fn copy(&self) -> Dir {
        let mut copy = Dir::default();
        for (name, file) in &self.names {
            let to = copy.create(name);
            to.write(0, self.files[*file].read());
            to.sync();
        }
        copy.sync_names();
        copy
    }

    pub fn sync_names(&mut self) {
        self.durable.clone_from(&self.names);
        self.unsynced.clear();
    }

    pub fn power_loss(&mut self, rng: &mut Rng) {
        for change in std::mem::take(&mut self.unsynced) {
            if rng.chance(50) {
                apply(&mut self.durable, &change);
            }
        }
        self.names.clone_from(&self.durable);
        for file in &mut self.files {
            file.power_loss(rng);
        }
    }

    fn change(&mut self, change: Change) {
        apply(&mut self.names, &change);
        self.unsynced.push(change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Write a file under a temporary name, then rename it over `log`.
    fn replace(dir: &mut Dir, sync_file: bool, sync_names: bool) {
        let file = dir.create("tmp");
        file.write(0, b"new");
        if sync_file {
            file.sync();
        }
        assert!(dir.rename("tmp", "log"));
        if sync_names {
            dir.sync_names();
        }
    }

    fn outcomes(sync_file: bool, sync_names: bool) -> Vec<Vec<u8>> {
        let mut seen: Vec<Vec<u8>> = (0..100)
            .map(|seed| {
                let mut dir = Dir::default();
                let file = dir.create("log");
                file.write(0, b"old");
                file.sync();
                dir.sync_names();
                replace(&mut dir, sync_file, sync_names);
                dir.power_loss(&mut Rng::new(seed));
                dir.file("log")
                    .map(|f| f.read().to_vec())
                    .unwrap_or_default()
            })
            .collect();
        seen.sort();
        seen.dedup();
        seen
    }

    #[test]
    fn a_replaced_file_is_old_or_new_and_new_once_the_names_are_synced() {
        assert_eq!(outcomes(true, false), [b"new", b"old"]);
        assert_eq!(outcomes(true, true), [b"new"]);
    }

    #[test]
    fn a_copy_is_durable_and_does_not_change_with_the_original() {
        let mut dir = Dir::default();
        dir.create("log").write(0, b"old");
        let mut copy = dir.copy();
        dir.create("log").write(0, b"new");
        copy.power_loss(&mut Rng::new(1));
        assert_eq!(copy.file("log").map(Disk::read), Some(&b"old"[..]));
    }

    #[test]
    fn renaming_an_unsynced_file_can_lose_both_versions() {
        assert!(
            outcomes(false, true)
                .iter()
                .any(|c| c != b"new" && c != b"old")
        );
    }
}
