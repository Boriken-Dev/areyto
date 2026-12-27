//! Bounded disk storage for pieces and provider data, with the oldest unused entries removed first.
//!
//! A segment is written beside its name and renamed when whole, so what is found is whole. Its name holds a digest of
//! the item, its file's stamp and the way: a file that changed finds nothing of what was made of it before.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What an unfinished cache write ends with.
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
    /// Orders publication and removal of cache files. The index can still be read while the disk is busy.
    publishing: Mutex<()>,
}

impl Cache {
    pub(crate) fn open(folder: &Path, most: u64, extension: &'static str) -> io::Result<Self> {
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
                let size = meta.len().max(4096);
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
            publishing: Mutex::new(()),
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
        let used = {
            let mut index = self.index();
            if !index.files.contains_key(&name) {
                return None;
            }
            index.used(&name);
            index.uses
        };
        let path = self.folder.join(&name);
        match std::fs::read(&path) {
            Ok(bytes) => {
                // What a later process finds, it takes the longest unused of by this.
                if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
                Some(bytes)
            }
            Err(_) => {
                let mut index = self.index();
                if index
                    .files
                    .get(&name)
                    .is_some_and(|&(_, touched)| touched == used)
                {
                    index.forget(&name);
                }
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
        let written =
            std::fs::create_dir_all(&self.folder).and_then(|()| std::fs::write(&part, bytes));
        let _publishing = self
            .publishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let written = written.and_then(|()| std::fs::rename(&part, self.folder.join(&name)));
        if let Err(why) = written {
            let _ = std::fs::remove_file(&part);
            return Err(why);
        }
        // A small entry still takes a block of the disk.
        let size = (bytes.len() as u64).max(4096);
        self.index().add(name, size);
        self.trim();
        Ok(())
    }
}

/// Removes only files named by the old segment cache. Returns the entries left for the operator.
///
/// # Errors
///
/// When the old folder cannot be inspected or an empty folder cannot be removed.
pub fn retire_segments(state: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let folder = state.join("segments");
    let meta = match std::fs::symlink_metadata(&folder) {
        Ok(meta) => meta,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(why),
    };
    if !meta.is_dir() {
        return Ok(vec![folder.into_os_string()]);
    }

    let mut left = Vec::new();
    for entry in std::fs::read_dir(&folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_file() && name.to_str().is_some_and(old_segment_name) {
            match std::fs::remove_file(entry.path()) {
                Ok(()) => continue,
                Err(why) if why.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {}
            }
        }
        left.push(name);
    }
    if left.is_empty() {
        std::fs::remove_dir(folder)?;
    }
    left.sort_unstable();
    Ok(left)
}

fn old_segment_name(name: &str) -> bool {
    let decimal = |text: &str| {
        text.parse::<u64>()
            .is_ok_and(|number| number.to_string() == text)
    };
    let Some((key, rest)) = name.split_once('-') else {
        return false;
    };
    if key.len() != 32
        || !key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    let Some((number, suffix)) = rest.split_once('.') else {
        return false;
    };
    decimal(number)
        && (suffix == "ts"
            || suffix
                .strip_prefix("ts.")
                .and_then(|part| part.strip_suffix(".part"))
                .is_some_and(decimal))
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
    fn retiring_segments_removes_whole_and_partial_files_with_the_old_names() {
        let folder = Folder::new("obsolete");
        let segments = folder.0.join("segments");
        std::fs::create_dir_all(&segments).expect("a folder");
        let key = "0123456789abcdef0123456789abcdef";
        let kept = ["notes.txt", "other.ts", "other.part"];
        for file in kept
            .into_iter()
            .map(str::to_string)
            .chain([format!("{key}-0.ts"), format!("{key}-1.ts.8.part")])
        {
            std::fs::write(segments.join(file), b"bytes").expect("written");
        }
        let directory = segments.join(format!("{key}-2.ts"));
        std::fs::create_dir(&directory).expect("a directory whose name looks like a segment");
        let left = retire_segments(&folder.0).expect("retired");
        assert_eq!(left.len(), 4, "{left:?}");
        assert!(directory.is_dir());
        assert!(!segments.join(format!("{key}-0.ts")).exists());
        assert!(!segments.join(format!("{key}-1.ts.8.part")).exists());
        for file in kept {
            std::fs::remove_file(segments.join(file)).expect("remove kept file");
        }
        std::fs::remove_dir(directory).expect("remove kept directory");
        assert!(retire_segments(&folder.0).expect("retired").is_empty());
        assert!(!segments.exists());
    }

    #[test]
    fn what_was_used_longest_ago_goes_first() {
        let folder = Folder::new("oldest");
        let cache = Cache::open(&folder.0, 8192, "piece").expect("a cache");
        assert!(
            !folder.0.exists(),
            "nothing is written before there is a segment"
        );
        for n in 0..2 {
            cache.put("a", n, &[n as u8; 10]).expect("kept");
        }
        assert_eq!(cache.get("a", 0), Some(vec![0; 10]));
        cache.put("a", 2, &[2; 10]).expect("kept");
        assert_eq!(folder.names(), ["a-0.piece", "a-2.piece"]);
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
        std::fs::write(folder.0.join("a-0.piece"), b"whole").expect("written");
        std::fs::write(folder.0.join("a-1.piece.7.part"), b"hal").expect("written");
        let cache = Cache::open(&folder.0, 4096, "piece").expect("a cache");
        assert_eq!(cache.get("a", 0).as_deref(), Some(b"whole".as_slice()));
        assert_eq!(folder.names(), ["a-0.piece"]);
        // A file somebody removed is not there, and is not counted.
        std::fs::remove_file(folder.0.join("a-0.piece")).expect("removed");
        assert_eq!(cache.get("a", 0), None);
        assert_eq!(cache.index().bytes, 0);
    }
}
