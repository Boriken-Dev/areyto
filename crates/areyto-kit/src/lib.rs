//! What areyto's providers share.
//!
//! - [`Reader`]: a lent [`ByteStream`] as [`std::io::Read`] and [`std::io::Seek`], so a format crate
//!   that reads from a reader can read a source's bytes.
//! - [`KeyReader`]: a key of a lent [`SourceAccess`] as [`std::io::Read`] and [`std::io::Seek`],
//!   so a metadata provider can parse the file it is lent.
//! - [`Memory`]: bytes made in memory as a [`ByteStream`] that seeks, for a slot that answers a
//!   stream it built (a slice of a capture).
//! - [`from_io`]: an [`std::io::Error`] as a [`ProviderError`] of the matching meaning.
//! - [`hex()`]: bytes as lowercase hex, as a digest is written.
//! - [`chapters`]: a recording's chapters as table-of-contents entries, each timed to the next.
//! - [`cue`]: a cue sheet's tracks as parts of the audio file it describes, for a type reading
//!   an embedded sheet and a metadata provider reading one beside the file.
//! - [`dates`]: a calendar date written in metadata (`2010`, `2010-07`, `2010-07-16`,
//!   `2010:07:16 12:30:00`) as the span of time it names.
//! - [`feeding`]: a play target's session fed by a thread of its own: where it stands, its one `cancel`, and what its
//!   events are told.
//! - [`network`]: a port's service name, from the services file, and the vocabularies network names are terms of.
//! - [`score`]: how sure a search's hits are the item asked for, by title and year.
//! - `fetch` (feature `fetch`): a data file downloaded once from a pinned address, kept only
//!   when its SHA-256 and size are the pinned ones.
//! - `http` (feature `http`, which `fetch` and `web` turn on): the client requests are sent with: the system's
//!   trust and proxy.
//! - `thumbnail` (feature `thumbnail`): a picture fitted to an edge, for a type's thumbnails and the
//!   server's artwork.
//! - `picture` (feature `pictures`): a picture fitted to a size and written in a format the
//!   caller draws, for a content type's `unit`.
//! - `web` (feature `web`): HTTP to a service a provider reads from, its certificate checked by
//!   the system, a CA file or a pinned fingerprint, its key read from a file only its owner opens.
//!
//! A provider depends on this crate and on `areyto-api`, never on the core.

#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(feature = "capture")]
pub mod capture;
pub mod chapters;
pub mod cue;
pub mod dates;
pub mod feeding;
#[cfg(feature = "fetch")]
pub mod fetch;
#[cfg(feature = "http")]
pub mod http;
pub mod network;
#[cfg(feature = "pictures")]
pub mod picture;
#[cfg(feature = "receiver")]
pub mod receiver;
pub mod score;
#[cfg(feature = "thumbnail")]
pub mod thumbnail;
#[cfg(feature = "web")]
pub mod web;

use std::io::{self, Read, Seek, SeekFrom};

use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::{ByteStream, SourceAccess, error};

/// The last part of a key or a path written with either slash.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// What follows the last dot of `name`, in lowercase; empty when there is none.
pub fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

/// `bytes` in lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A lent [`ByteStream`] read through [`std::io`].
///
/// Seeking needs the stream's `seek` slot; seeking from the end also needs its size. Without
/// them, a seek is an [`io::ErrorKind::Unsupported`] error, and reading forward still works.
pub struct Reader<'a> {
    stream: &'a mut dyn ByteStream,
    at: u64,
}

impl core::fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Reader")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

impl<'a> Reader<'a> {
    /// A reader over `stream`, which is at offset 0.
    pub fn new(stream: &'a mut dyn ByteStream) -> Reader<'a> {
        Reader { stream, at: 0 }
    }

    /// A reader over `stream`, which is already at offset `at`.
    pub fn at(stream: &'a mut dyn ByteStream, at: u64) -> Reader<'a> {
        Reader { stream, at }
    }

    /// The offset the next read starts at.
    pub fn position(&self) -> u64 {
        self.at
    }

    /// The stream's size, when it knows it.
    pub fn size(&mut self) -> io::Result<Option<u64>> {
        let size = self.stream.size().map_err(to_io)?;
        Ok(u64::try_from(size).ok())
    }
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.stream.read(buf).map_err(to_io)?;
        let n = usize::try_from(n)
            .ok()
            .filter(|n| *n <= buf.len())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a stream answered a read length out of range",
                )
            })?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Reader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.at.checked_add_signed(delta),
            SeekFrom::End(delta) => {
                let size = self.size()?.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "the stream's size is unknown")
                })?;
                size.checked_add_signed(delta)
            }
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek before the start"))?;
        if target == self.at {
            return Ok(target);
        }
        self.at = self.stream.seek(target).map_err(to_io)?;
        Ok(self.at)
    }
}

/// Bytes in memory as a [`ByteStream`] that seeks.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    bytes: Vec<u8>,
    at: usize,
}

impl Memory {
    /// A stream over `bytes`, at its start.
    pub fn new(bytes: Vec<u8>) -> Memory {
        Memory { bytes, at: 0 }
    }
}

impl ByteStream for Memory {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(dst.len());
        dst[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        i64::try_from(self.bytes.len()).map_err(|_| error::internal("a size larger than i64"))
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.at = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.bytes.len());
        Ok(self.at as u64)
    }
}

/// A key of a lent [`SourceAccess`] read through [`std::io`]: how a metadata provider parses a file
/// the core lends it by key.
///
/// Each read asks the source for the bytes at the current offset; seeking from the end asks for
/// the key's size with `stat`.
pub struct KeyReader<'a> {
    access: &'a mut dyn SourceAccess,
    key: String,
    at: u64,
}

impl core::fmt::Debug for KeyReader<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KeyReader")
            .field("key", &self.key)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

impl<'a> KeyReader<'a> {
    /// A reader over `key`, from offset 0.
    pub fn new(access: &'a mut dyn SourceAccess, key: &str) -> KeyReader<'a> {
        KeyReader {
            access,
            key: key.to_string(),
            at: 0,
        }
    }

    /// The offset the next read starts at.
    pub fn position(&self) -> u64 {
        self.at
    }
}

impl Read for KeyReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.access.read(&self.key, self.at, buf).map_err(to_io)?;
        let n = usize::try_from(n)
            .ok()
            .filter(|n| *n <= buf.len())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a source answered a read length out of range",
                )
            })?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for KeyReader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.at.checked_add_signed(delta),
            SeekFrom::End(delta) => {
                let size = self
                    .access
                    .stat(&self.key)
                    .map_err(to_io)?
                    .size
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::Unsupported, "the key's size is unknown")
                    })?;
                size.checked_add_signed(delta)
            }
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek before the start"))?;
        self.at = target;
        Ok(target)
    }
}

/// An [`io::Error`] as a provider error of the same meaning.
///
/// The error's own text is kept: a provider writes messages that name what failed, never the
/// bytes read.
pub fn from_io(e: &io::Error) -> ProviderError {
    let text = e.to_string();
    match e.kind() {
        io::ErrorKind::NotFound => error::not_found(&text),
        io::ErrorKind::PermissionDenied => error::refused(&text),
        io::ErrorKind::Unsupported => error::unsupported(&text),
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::UnexpectedEof => {
            error::bad_value(&text)
        }
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::TimedOut => {
            error::busy(&text)
        }
        _ => error::internal(&text),
    }
}

/// A provider error as an [`io::Error`], for a reader handed to a format crate: of the kind
/// [`from_io`] turns back into the same meaning. Busy is `TimedOut`, never `Interrupted`, which
/// std's read loops retry without end.
fn to_io(e: ProviderError) -> io::Error {
    let kind = match e.status {
        Status::GUATIAO_ERR_NOT_FOUND => io::ErrorKind::NotFound,
        Status::GUATIAO_ERR_REFUSED => io::ErrorKind::PermissionDenied,
        Status::GUATIAO_ERR_UNSUPPORTED => io::ErrorKind::Unsupported,
        Status::GUATIAO_ERR_BAD_VALUE => io::ErrorKind::InvalidData,
        Status::GUATIAO_ERR_BUSY => io::ErrorKind::TimedOut,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, e.to_string())
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
