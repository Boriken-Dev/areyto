//! `areyto_source`: where bytes live.
//!
//! The core never reads a path: the local file system is one source among others. A source lists its entries as a
//! paged walk and opens them as streams; everything else is offered only when its capability is listed in
//! [`SourceInfo::capabilities`].
//!
//! The object kinds here are how bytes cross: [`ByteStream`] (read), [`ByteSink`] (a large object written), and
//! [`SourceAccess`], which the core lends a metadata provider for the call so it reads and writes beside an item
//! without opening a path.

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, Map, Schema, Timestamp, ToValue};

use crate::models::Record;

/// Where bytes live.
#[guatiao::kind(name = "areyto_source")]
pub trait Source: Send + Sync {
    /// Its scheme and what it can do.
    fn describe(&self) -> Result<SourceInfo, ProviderError>;

    /// A page of the whole walk: `""` starts it, and each page's `next` continues it until it is absent.
    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError>;

    /// The entry `key` as bytes from `offset`.
    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// The entry `key`. Without this slot the core finds it in a listing.
    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        let _ = key;
        Err(crate::error::unsupported("stat"))
    }

    /// What changed since the cursor a previous page gave (`""`: from now). Without it the core rescans.
    fn changes(&self, since: &str) -> Result<ChangePage, ProviderError> {
        let _ = since;
        Err(crate::error::unsupported("changes"))
    }

    /// The entry's extended attributes, values as bytes.
    fn xattr(&self, key: &str) -> Result<Map, ProviderError> {
        let _ = key;
        Err(crate::error::unsupported("xattr"))
    }

    /// Sets one extended attribute.
    fn set_xattr(&self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        let _ = (key, name, value);
        Err(crate::error::unsupported("set_xattr"))
    }

    /// Writes a small file whole: a sidecar.
    fn write(&self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        let _ = (key, bytes);
        Err(crate::error::unsupported("write"))
    }

    /// Where `client` could fetch the bytes itself: a pre-signed URL, a path beside the disk. `""`: through the
    /// server.
    fn locate(&self, key: &str, client: ClientInfo) -> Result<String, ProviderError> {
        let _ = (key, client);
        Ok(String::new())
    }

    /// The record a remote catalog already paired with the entry.
    fn metadata(&self, key: &str) -> Result<Record, ProviderError> {
        let _ = key;
        Err(crate::error::unsupported("metadata"))
    }

    /// Starts writing a large object; `size_hint` is -1 when unknown.
    fn create(&self, key: &str, size_hint: i64) -> Result<Object<dyn ByteSink>, ProviderError> {
        let _ = (key, size_hint);
        Err(crate::error::unsupported("create"))
    }

    /// Removes the entry.
    fn remove(&self, key: &str) -> Result<(), ProviderError> {
        let _ = key;
        Err(crate::error::unsupported("remove"))
    }
}

/// Bytes, read in order.
#[guatiao::kind(object, name = "areyto_byte_stream")]
pub trait ByteStream: Send {
    /// Reads into `dst`, answering how many bytes; 0 is the end. It blocks until there are bytes: never "not now".
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError>;

    /// The size in bytes; -1 when unknown (a live item, a conversion).
    fn size(&mut self) -> Result<i64, ProviderError>;

    /// Moves to `offset`, answering where it is now.
    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        let _ = offset;
        Err(crate::error::unsupported("this stream cannot seek"))
    }
}

/// A large object, written in order.
#[guatiao::kind(object, name = "areyto_byte_sink")]
pub trait ByteSink: Send {
    /// Appends `src`.
    fn write(&mut self, src: &[u8]) -> Result<(), ProviderError>;

    /// Stores what was written, answering the stored entry with its stamp.
    fn finish(&mut self) -> Result<Entry, ProviderError>;

    /// Drops what was written: nothing is left behind.
    fn abort(&mut self) -> Result<(), ProviderError>;
}

/// The source an item is in, lent by the core for one call. Each slot answers `unsupported` or `refused` as the
/// source and the library's settings decide; a key is the source's, never a path.
#[guatiao::kind(object, name = "areyto_source_access")]
pub trait SourceAccess: Send {
    /// The entries directly under `key` (`""`: the root).
    fn list_dir(&mut self, key: &str) -> Result<Vec<Entry>, ProviderError>;

    /// The entry `key`.
    fn stat(&mut self, key: &str) -> Result<Entry, ProviderError>;

    /// Reads from `offset` into `dst`, answering how many bytes; 0 is the end.
    fn read(&mut self, key: &str, offset: u64, dst: &mut [u8]) -> Result<i64, ProviderError>;

    /// Writes a small file whole.
    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), ProviderError>;

    /// The entry's extended attributes.
    fn xattr(&mut self, key: &str) -> Result<Map, ProviderError>;

    /// Sets one extended attribute.
    fn set_xattr(&mut self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError>;
}

/// A source, described.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct SourceInfo {
    /// Its scheme: `fs`, `s3`, `smb`.
    pub scheme: String,
    /// The slots it offers beyond listing and opening: [`names::capability`](crate::names::capability).
    #[map(default)]
    pub capabilities: Vec<String>,
}

/// One entry of a source.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Entry {
    /// Its key: the source's own, opaque to the core.
    pub key: String,
    /// The key of the directory it is in.
    pub parent: Option<String>,
    /// Its name.
    pub name: String,
    /// Whether it is a directory.
    #[map(default)]
    pub dir: bool,
    /// Its size in bytes.
    pub size: Option<u64>,
    /// When it was last changed.
    pub modified: Option<Timestamp>,
    /// What changes whenever its bytes do: an mtime and size, an ETag. The core diffs by `(source, key, stamp)`.
    pub stamp: String,
    /// Its format, when the source knows it.
    pub mime: Option<String>,
    /// Whether it is live: an interface, a stream.
    #[map(default)]
    pub live: bool,
    /// A checksum the source already has.
    pub hash: Option<String>,
}

/// A page of a listing.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct EntryPage {
    /// Its entries.
    pub entries: Vec<Entry>,
    /// The cursor of the next page; absent on the last.
    pub next: Option<String>,
    /// What it holds and cannot give as an entry, each as near as text says its name: a file whose name is no UTF-8. One
    /// said on two pages counts once.
    #[map(default)]
    pub skipped: Vec<String>,
}

/// A page of changes.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ChangePage {
    /// What changed.
    pub changes: Vec<Change>,
    /// The cursor to ask from next time.
    pub next: String,
    /// Whether more changes are waiting now.
    #[map(default)]
    pub more: bool,
}

/// One change.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Change {
    /// [`names::change`](crate::names::change).
    pub kind: String,
    /// The entry's key.
    pub key: String,
    /// The entry as it is now; absent for a removal.
    pub entry: Option<Entry>,
}

/// The client asking where it could fetch bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct ClientInfo {
    /// Its address as the server sees it.
    pub address: Option<String>,
    /// Whether it runs on the server's own host.
    #[map(default)]
    pub same_host: bool,
    /// The schemes it can fetch: `https`, `file`, `smb`.
    #[map(default)]
    pub schemes: Vec<String>,
}
