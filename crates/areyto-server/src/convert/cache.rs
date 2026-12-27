//! The segments made, kept in a folder of the node's and bounded in bytes: those unused longest go first.
//!
//! A segment is written beside its name and renamed when whole, so what is found is whole. Its name holds a digest of
//! the item, its file's stamp and the way: a file that changed finds nothing of what was made of it before.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The least the cache holds: less than this and a conversion's own segments go before they are read.
pub const LEAST: u64 = 64 * 1024 * 1024;

/// What a segment's name ends with, and one being written.
const WHOLE: &str = "ts";
const PART: &str = "part";

#[derive(Debug, Default)]
struct Index {
    /// Each file by its name: its size, and when it was last used, counted.
    files: HashMap<String, (u64, u64)>,
    bytes: u64,
    uses: u64,
}

impl Index {
    fn used(&mut self, name: &str) {
        self.uses += 1;
        let now = self.uses;
        if let Some((_, used)) = self.files.get_mut(name) {
            *used = now;
        }
    }

    fn add(&mut self, name: String, size: u64) {
        self.uses += 1;
        if let Some((had, _)) = self.files.insert(name, (size, self.uses)) {
            self.bytes -= had;
        }
        self.bytes += size;
    }

    fn forget(&mut self, name: &str) {
        if let Some((size, _)) = self.files.remove(name) {
            self.bytes -= size;
        }
    }

    /// The files to remove for the rest to be within `most`, the least lately used first.
    fn over(&mut self, most: u64) -> Vec<String> {
        if self.bytes <= most {
            return Vec::new();
        }
        let mut oldest: Vec<(u64, String)> = self
            .files
            .iter()
            .map(|(name, (_, used))| (*used, name.clone()))
            .collect();
        oldest.sort_unstable();
        let mut gone = Vec::new();
        for (_, name) in oldest {
            if self.bytes <= most {
                break;
            }
            self.forget(&name);
            gone.push(name);
        }
        gone
    }
}

/// The folder and what is in it.
#[derive(Debug)]
pub struct Cache {
    folder: PathBuf,
    most: u64,
    extension: &'static str,
    index: Mutex<Index>,
}

impl Cache {
    /// The cache in `folder`, made with the first segment kept, holding `most` bytes (at least [`LEAST`]). What an earlier
    /// process left whole is kept, its files used in the order they were written; what it left unfinished goes.
    ///
    /// # Errors
    ///
    /// When the folder is there and cannot be read.
    pub fn open(folder: &Path, most: u64) -> io::Result<Cache> {
        Self::with_extension(folder, most.max(LEAST), WHOLE)
    }

    pub(crate) fn with_extension(
        folder: &Path,
        most: u64,
        extension: &'static str,
    ) -> io::Result<Self> {
        let mut found = Vec::new();
        let there = match std::fs::read_dir(folder) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => None,
            read => Some(read?),
        };
        for entry in there.into_iter().flatten().flatten() {
            let path = entry.path();
            let ends = |with: &str| path.extension().is_some_and(|e| e == with);
            if ends(PART) {
                let _ = std::fs::remove_file(&path);
            } else if ends(extension)
                && entry.file_type().is_ok_and(|ty| ty.is_file())
                && let Ok(meta) = entry.metadata()
                && let Ok(name) = entry.file_name().into_string()
            {
                let size = if extension == WHOLE {
                    meta.len()
                } else {
                    meta.len().max(4096)
                };
                found.push((meta.modified().ok(), name, size));
            }
        }
        found.sort();
        let mut index = Index::default();
        for (_, name, size) in found {
            index.add(name, size);
        }
        let cache = Cache {
            folder: folder.to_path_buf(),
            most,
            extension,
            index: Mutex::new(index),
        };
        cache.trim();
        Ok(cache)
    }

    fn index(&self) -> MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn name(&self, key: &str, number: usize) -> String {
        format!("{key}-{number}.{}", self.extension)
    }

    fn trim(&self) {
        let gone = self.index().over(self.most);
        for name in gone {
            let _ = std::fs::remove_file(self.folder.join(name));
        }
    }

    /// Segment `number` of `key`, when it is kept.
    pub fn get(&self, key: &str, number: usize) -> Option<Vec<u8>> {
        let name = self.name(key, number);
        {
            let mut index = self.index();
            if !index.files.contains_key(&name) {
                return None;
            }
            index.used(&name);
        }
        let path = self.folder.join(&name);
        match std::fs::read(&path) {
            Ok(bytes) => {
                // What a later process finds, it takes the longest unused of by this.
                if self.extension != WHOLE
                    && let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path)
                {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
                Some(bytes)
            }
            Err(_) => {
                self.index().forget(&name);
                None
            }
        }
    }

    /// Whether segment `number` of `key` is kept.
    pub fn has(&self, key: &str, number: usize) -> bool {
        self.index().files.contains_key(&self.name(key, number))
    }

    /// Keeps segment `number` of `key`, whole or not at all, and removes what is over the bound.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn put(&self, key: &str, number: usize, bytes: &[u8]) -> io::Result<()> {
        let name = self.name(key, number);
        // Two conversions may make the same segment at a time: each writes its own.
        let part = {
            let mut index = self.index();
            index.uses += 1;
            self.folder.join(format!("{name}.{}.{PART}", index.uses))
        };
        let written = std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::fs::write(&part, bytes))
            .and_then(|()| std::fs::rename(&part, self.folder.join(&name)));
        if let Err(why) = written {
            let _ = std::fs::remove_file(&part);
            return Err(why);
        }
        let size = bytes.len() as u64;
        // A small entry of the others still takes a block of the disk.
        let size = if self.extension == WHOLE {
            size
        } else {
            size.max(4096)
        };
        self.index().add(name, size);
        self.trim();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir()
                .join(format!("areyto-server-{}-cache-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Folder(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .expect("the folder")
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_used_longest_ago_goes_first() {
        let folder = Folder::new("oldest");
        let mut cache = Cache::open(&folder.0, 0).expect("a cache");
        assert!(
            !folder.0.exists(),
            "nothing is written before there is a segment"
        );
        cache.most = 25;
        for n in 0..2 {
            cache.put("a", n, &[n as u8; 10]).expect("kept");
        }
        assert_eq!(cache.get("a", 0), Some(vec![0; 10]));
        cache.put("a", 2, &[2; 10]).expect("kept");
        assert_eq!(folder.names(), ["a-0.ts", "a-2.ts"]);
        assert_eq!(cache.get("a", 1), None);
        assert_eq!(cache.get("b", 0), None, "another way's");
        // Kept again, it counts once.
        cache.put("a", 2, &[3; 10]).expect("kept");
        assert_eq!(cache.get("a", 0), Some(vec![0; 10]));
        assert_eq!(cache.get("a", 2), Some(vec![3; 10]));
    }

    #[test]
    fn what_a_process_left_is_kept_when_whole_and_goes_when_not() {
        let folder = Folder::new("left");
        std::fs::create_dir_all(&folder.0).expect("a folder");
        std::fs::write(folder.0.join("a-0.ts"), b"whole").expect("written");
        std::fs::write(folder.0.join("a-1.ts.7.part"), b"hal").expect("written");
        let cache = Cache::open(&folder.0, 0).expect("a cache");
        assert_eq!(cache.get("a", 0).as_deref(), Some(b"whole".as_slice()));
        assert_eq!(folder.names(), ["a-0.ts"]);
        // A file somebody removed is not there, and is not counted.
        std::fs::remove_file(folder.0.join("a-0.ts")).expect("removed");
        assert_eq!(cache.get("a", 0), None);
        assert_eq!(cache.index().bytes, 0);
    }
}
