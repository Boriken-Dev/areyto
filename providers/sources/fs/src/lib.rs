//! areyto's local file system as a source.
//!
//! [`Fs`] serves the files under one root folder, keyed by their path below it with `/`
//! between components. It lists them in pages, in a fixed order, so a walk resumes from its
//! cursor; it reads at any offset, reads and sets extended attributes on Unix, and writes so a
//! file lands whole or not at all: bytes go to a hidden file beside the target, which is renamed
//! over it only when complete.
//!
//! Symbolic links are not followed or listed, so a walk cannot leave the root or loop. A key with
//! an empty, `.` or `..` component, a backslash, or a leading `/` is refused.

#![forbid(unsafe_code)]

mod keys;
mod sink;

use std::fs::{self, File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, Timestamp, ToValue};
use areyto_api::kinds::source::{Entry, EntryPage, SourceInfo};
use areyto_api::{ByteSink, ByteStream, Source, error, names};
use areyto_kit::from_io;

pub use keys::{check, path_of};

/// The scheme this source answers to.
pub const SCHEME: &str = "file";

/// Entries in one page of a listing, unless the configuration says otherwise.
pub const PAGE: u32 = 500;

/// How a file-system source is set up.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct FsConfig {
    /// The folder whose contents the source serves.
    #[schema(
        title = "Folder",
        description = "As the server sees it, such as /media/films."
    )]
    pub root: PathBuf,
    /// Entries in one page of a listing.
    #[map(default = PAGE)]
    #[schema(title = "Files read at a time")]
    pub page: u32,
}

/// The files under one folder, as a source.
#[derive(Debug, Clone, Provider)]
#[provider(
    Source,
    crate = ::areyto_api::guatiao,
    id = "areyto_source_fs",
    name = "Local files",
    config = FsConfig
)]
pub struct Fs {
    root: PathBuf,
    page: usize,
}

impl TryFrom<FsConfig> for Fs {
    type Error = ProviderError;

    fn try_from(config: FsConfig) -> Result<Fs, ProviderError> {
        // Named, so that a form says it at the field.
        let mut fs = Fs::new(&config.root).map_err(|e| {
            let why = if error::is_not_found(&e) {
                "the server finds no such folder"
            } else {
                e.message()
            };
            error::bad_value(&format!("`root`: {why}"))
        })?;
        fs.page = usize::try_from(config.page.max(1)).unwrap_or(usize::MAX);
        Ok(fs)
    }
}

impl Fs {
    /// A source over the folder `root`, which must exist.
    pub fn new(root: impl AsRef<Path>) -> Result<Fs, ProviderError> {
        let root = root.as_ref();
        let meta = fs::metadata(root).map_err(|e| from_io(&e))?;
        if !meta.is_dir() {
            return Err(error::bad_value("the source's root is not a folder"));
        }
        Ok(Fs {
            root: root.to_path_buf(),
            page: PAGE as usize,
        })
    }

    /// The folder it serves.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, key: &str) -> Result<PathBuf, ProviderError> {
        path_of(&self.root, key)
    }
}

/// A timestamp from a file's modification time, when the platform has one.
fn modified(meta: &Metadata) -> Option<Timestamp> {
    let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Timestamp::from_unix(i64::try_from(since.as_secs()).ok()?, since.subsec_nanos()).ok()
}

/// The entry of `key`, from its metadata.
fn entry(key: &str, meta: &Metadata) -> Entry {
    let (parent, name) = match key.rsplit_once('/') {
        Some((parent, name)) => (Some(parent.to_string()), name.to_string()),
        None => (None, key.to_string()),
    };
    let nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let dir = meta.is_dir();
    Entry {
        key: key.to_string(),
        parent,
        name,
        dir,
        size: (!dir).then_some(meta.len()),
        modified: modified(meta),
        // Size and modification time: what changes when the bytes do, short of hashing them.
        stamp: if dir {
            format!("d-{nanos}")
        } else {
            format!("{}-{nanos}", meta.len())
        },
        ..Entry::default()
    }
}

impl Source for Fs {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        let mut capabilities = vec![
            names::capability::SEEK,
            names::capability::WRITE,
            names::capability::CREATE,
            names::capability::REMOVE,
        ];
        if cfg!(unix) {
            capabilities.push(names::capability::XATTR);
        }
        Ok(SourceInfo {
            scheme: SCHEME.to_string(),
            capabilities: capabilities.into_iter().map(String::from).collect(),
        })
    }

    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        if !cursor.is_empty() {
            check(cursor)?;
        }
        let (mut entries, mut skipped) = (Vec::new(), Vec::new());
        keys::walk_after(
            &self.root,
            cursor,
            self.page + 1,
            &mut |key, meta| entries.push(entry(key, meta)),
            &mut |name| skipped.push(name),
        )
        .map_err(|e| from_io(&e))?;
        let next = if entries.len() > self.page {
            entries.truncate(self.page);
            entries.last().map(|e| e.key.clone())
        } else {
            None
        };
        Ok(EntryPage {
            entries,
            next,
            skipped,
        })
    }

    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let path = self.path(key)?;
        let mut file = File::open(&path).map_err(|e| from_io(&e))?;
        if file.metadata().map_err(|e| from_io(&e))?.is_dir() {
            return Err(error::bad_value("a folder has no bytes to open"));
        }
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| from_io(&e))?;
        Ok(FileStream { file }.into_object())
    }

    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        let meta = fs::symlink_metadata(self.path(key)?).map_err(|e| from_io(&e))?;
        if meta.file_type().is_symlink() {
            return Err(error::not_found("a symbolic link is not served"));
        }
        Ok(entry(key, &meta))
    }

    fn xattr(&self, key: &str) -> Result<Map, ProviderError> {
        attributes::read(&self.path(key)?)
    }

    fn set_xattr(&self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        attributes::set(&self.path(key)?, name, value)
    }

    fn write(&self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        let mut sink = sink::FileSink::start(self.path(key)?, key.to_string())?;
        sink.write(bytes)?;
        sink.finish().map(|_| ())
    }

    fn create(&self, key: &str, _size_hint: i64) -> Result<Object<dyn ByteSink>, ProviderError> {
        Ok(sink::FileSink::start(self.path(key)?, key.to_string())?.into_object())
    }

    fn remove(&self, key: &str) -> Result<(), ProviderError> {
        let path = self.path(key)?;
        let meta = fs::symlink_metadata(&path).map_err(|e| from_io(&e))?;
        let removed = if meta.is_dir() {
            fs::remove_dir(&path)
        } else {
            fs::remove_file(&path)
        };
        removed.map_err(|e| from_io(&e))
    }
}

/// An open file, as a stream.
#[derive(Debug)]
struct FileStream {
    file: File,
}

impl ByteStream for FileStream {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let n = self.file.read(dst).map_err(|e| from_io(&e))?;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        let len = self.file.metadata().map_err(|e| from_io(&e))?.len();
        i64::try_from(len).map_err(|_| error::internal("a file larger than i64"))
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|e| from_io(&e))
    }
}

/// Extended attributes: the platform's on Unix, none elsewhere.
mod attributes {
    use std::path::Path;

    use areyto_api::guatiao::Map;
    use areyto_api::guatiao::library::ProviderError;

    #[cfg(unix)]
    pub(crate) fn read(path: &Path) -> Result<Map, ProviderError> {
        use areyto_kit::from_io;
        let mut map = Map::new();
        for name in xattr::list(path).map_err(|e| from_io(&e))? {
            let Some(text) = name.to_str() else { continue };
            if let Some(value) = xattr::get(path, &name).map_err(|e| from_io(&e))? {
                map.set(text, value);
            }
        }
        Ok(map)
    }

    #[cfg(unix)]
    pub(crate) fn set(path: &Path, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        xattr::set(path, name, value).map_err(|e| areyto_kit::from_io(&e))
    }

    #[cfg(not(unix))]
    pub(crate) fn read(_: &Path) -> Result<Map, ProviderError> {
        Err(areyto_api::error::unsupported(
            "extended attributes on this platform",
        ))
    }

    #[cfg(not(unix))]
    pub(crate) fn set(_: &Path, _: &str, _: &[u8]) -> Result<(), ProviderError> {
        Err(areyto_api::error::unsupported(
            "extended attributes on this platform",
        ))
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
