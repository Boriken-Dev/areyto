//! Writes that land whole or not at all: bytes go to a hidden file beside the target, renamed
//! over it on `finish` and removed on `abort` or when dropped unfinished.

use core::sync::atomic::{AtomicU64, Ordering};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::source::Entry;
use areyto_api::{ByteSink, error};
use areyto_kit::from_io;

/// Distinguishes the hidden files of writes running at once in one process.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A write in progress.
#[derive(Debug)]
pub(crate) struct FileSink {
    key: String,
    target: PathBuf,
    part: PathBuf,
    file: Option<File>,
}

impl FileSink {
    /// Starts a write of `key` at `target`, making its folder when missing.
    pub(crate) fn start(target: PathBuf, key: String) -> Result<FileSink, ProviderError> {
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| error::bad_value("a write needs a file name"))?;
        let part = target.with_file_name(format!(
            ".{name}.{}-{}.part",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder).map_err(|e| from_io(&e))?;
        }
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(|e| from_io(&e))?;
        Ok(FileSink {
            key,
            target,
            part,
            file: Some(file),
        })
    }

    fn file(&mut self) -> Result<&mut File, ProviderError> {
        self.file
            .as_mut()
            .ok_or_else(|| error::gone("the write already ended"))
    }
}

impl ByteSink for FileSink {
    fn write(&mut self, src: &[u8]) -> Result<(), ProviderError> {
        self.file()?.write_all(src).map_err(|e| from_io(&e))
    }

    fn finish(&mut self) -> Result<Entry, ProviderError> {
        let file = self
            .file
            .take()
            .ok_or_else(|| error::gone("the write already ended"))?;
        let done = file.sync_all().and_then(|()| {
            drop(file);
            fs::rename(&self.part, &self.target)
        });
        if let Err(e) = done {
            let _ = fs::remove_file(&self.part);
            return Err(from_io(&e));
        }
        let meta = fs::metadata(&self.target).map_err(|e| from_io(&e))?;
        Ok(crate::entry(&self.key, &meta))
    }

    fn abort(&mut self) -> Result<(), ProviderError> {
        if self.file.take().is_some() {
            fs::remove_file(&self.part).map_err(|e| from_io(&e))?;
        }
        Ok(())
    }
}

impl Drop for FileSink {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = fs::remove_file(&self.part);
        }
    }
}
