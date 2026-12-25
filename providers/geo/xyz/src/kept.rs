//! Tiles kept on disk: one file a tile, `<folder>/<z>/<x>/<y>.tile`, holding the tile and what the service said of it,
//! in Guatiao's wire encoding. The folder stays under its limit, the tile unused longest going first; when a tile was
//! last used is its file's modification time, so the order outlives a restart.

use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicBool, Ordering};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{Bytes, FromValue, ToValue};

/// A tile's place in the pyramid: zoom, column, row.
pub(crate) type Key = (u8, u32, u32);

/// A tile as kept, with what the service said of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct KeptTile {
    /// Its format, from its bytes.
    pub mime: String,
    /// The service's `ETag`; empty when it gave none.
    #[map(default)]
    pub etag: String,
    /// The service's `Last-Modified`; empty when it gave none.
    #[map(default)]
    pub last_modified: String,
    /// Until when, in seconds since 1970, it is used without asking again.
    pub fresh_until: u64,
    /// The tile.
    pub bytes: Bytes,
}

/// What is kept, by size and last use; read from the folder at its first use.
#[derive(Debug, Default)]
struct Index {
    tiles: BTreeMap<Key, (u64, SystemTime)>,
    total: u64,
}

/// A folder of kept tiles and the most it may hold.
#[derive(Debug)]
pub(crate) struct Kept {
    folder: PathBuf,
    limit: u64,
    index: Mutex<Option<Index>>,
    /// Whether the log was told that tiles cannot be written.
    told: AtomicBool,
}

impl Kept {
    /// Tiles kept in `folder`, at most `limit` bytes of them. Nothing is read or made until a tile is.
    pub(crate) fn new(folder: PathBuf, limit: u64) -> Kept {
        Kept {
            folder,
            limit,
            index: Mutex::new(None),
            told: AtomicBool::new(false),
        }
    }

    fn path(&self, (z, x, y): Key) -> PathBuf {
        self.folder
            .join(z.to_string())
            .join(x.to_string())
            .join(format!("{y}.tile"))
    }

    /// The index, read from the folder the first time.
    fn index(&self) -> MutexGuard<'_, Option<Index>> {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        if index.is_none() {
            *index = Some(scan(&self.folder));
        }
        index
    }

    /// The tile kept at `key`, marked as used now; a file that does not decode is removed.
    pub(crate) fn read(&self, key: Key) -> Option<KeptTile> {
        let path = self.path(key);
        let bytes = fs::read(&path).ok()?;
        match wire::decode_as::<KeptTile>(&bytes) {
            Ok(tile) => {
                self.used(key, &path);
                Some(tile)
            }
            Err(_) => {
                self.forget(key);
                None
            }
        }
    }

    fn used(&self, key: Key, path: &Path) {
        let now = SystemTime::now();
        // Best effort: a file that cannot be touched is only ordered as when it was written.
        let _ = fs::File::options()
            .write(true)
            .open(path)
            .and_then(|f| f.set_modified(now));
        if let Some(index) = self.index().as_mut()
            && let Some(entry) = index.tiles.get_mut(&key)
        {
            entry.1 = now;
        }
    }

    fn forget(&self, key: Key) {
        let _ = fs::remove_file(self.path(key));
        if let Some(index) = self.index().as_mut()
            && let Some((size, _)) = index.tiles.remove(&key)
        {
            index.total -= size;
        }
    }

    /// Keeps `tile` at `key`, then removes the tiles unused longest until the folder is under its limit. A tile that
    /// cannot be written is not kept, though it was answered all the same; the log says so once.
    pub(crate) fn write(&self, key: Key, tile: &KeptTile) {
        let Ok(bytes) = wire::to_bytes_of(tile) else {
            return;
        };
        let size = bytes.len() as u64;
        if size > self.limit {
            return;
        }
        let path = self.path(key);
        let part = path.with_extension("part");
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&part, &bytes))
            .and_then(|()| fs::rename(&part, &path));
        if let Err(why) = written {
            let _ = fs::remove_file(&part);
            if !self.told.swap(true, Ordering::Relaxed) {
                eprintln!(
                    "areyto_tiles_xyz: no tile can be kept in {} ({why}); set `kept_in` to a folder this process writes",
                    self.folder.display()
                );
            }
            return;
        }
        let mut guard = self.index();
        let Some(index) = guard.as_mut() else {
            return;
        };
        if let Some((old, _)) = index.tiles.insert(key, (size, SystemTime::now())) {
            index.total -= old;
        }
        index.total += size;
        while index.total > self.limit {
            let Some((&oldest, _)) = index
                .tiles
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, (_, used))| *used)
            else {
                break;
            };
            if let Some((size, _)) = index.tiles.remove(&oldest) {
                index.total -= size;
            }
            let _ = fs::remove_file(self.path(oldest));
        }
    }
}

/// The tiles under `folder`, by their files' sizes and modification times.
fn scan(folder: &Path) -> Index {
    let mut index = Index::default();
    let numbered = |dir: &Path| -> Vec<(u32, PathBuf)> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.parse().ok()?;
                Some((n, e.path()))
            })
            .collect()
    };
    for (z, zoom) in numbered(folder) {
        let Ok(z) = u8::try_from(z) else { continue };
        for (x, column) in numbered(&zoom) {
            for entry in fs::read_dir(&column).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Some(y) = name
                    .to_str()
                    .and_then(|n| n.strip_suffix(".tile"))
                    .and_then(|n| n.parse().ok())
                else {
                    continue;
                };
                let Ok(meta) = entry.metadata() else { continue };
                let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                index.tiles.insert((z, x, y), (meta.len(), used));
                index.total += meta.len();
            }
        }
    }
    index
}
