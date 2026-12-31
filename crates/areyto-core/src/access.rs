//! What the core lends a provider for one call: a source's entries ([`Access`]) or one item's bytes ([`Input`]).
//! Neither opens a path; both go through the source, and only through the capabilities it lists.

use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::{Mutex, PoisonError};

use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::source::{Entry, SourceInfo};
use areyto_api::{ByteStream, EnrichInput, Source, SourceAccess, error, names};

use crate::forms::{Forms, Subject};

/// The most bytes of an entry read for its type to recognise it.
pub const HEAD: usize = 64 * 1024;

/// Every entry of a source, walking its pages.
///
/// # Errors
///
/// What the source answers.
pub fn walk(source: &dyn Source) -> Result<Vec<Entry>, ProviderError> {
    walk_telling(source, &mut BTreeSet::new())
}

/// [`walk`], adding to `skipped` what the source holds and cannot give as an entry.
pub(crate) fn walk_telling(
    source: &dyn Source,
    skipped: &mut BTreeSet<String>,
) -> Result<Vec<Entry>, ProviderError> {
    let mut entries = Vec::new();
    let mut cursor = String::new();
    loop {
        let page = source.list(&cursor)?;
        entries.extend(page.entries);
        skipped.extend(page.skipped);
        match page.next {
            Some(next) if !next.is_empty() => cursor = next,
            _ => return Ok(entries),
        }
    }
}

/// Reads `stream` to its end or to `limit` bytes.
///
/// # Errors
///
/// What the stream answers.
pub fn read_up_to(stream: &mut dyn ByteStream, limit: usize) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    while out.len() < limit {
        let want = buf.len().min(limit - out.len());
        let n = usize::try_from(stream.read(&mut buf[..want])?)
            .map_err(|_| error::internal("a negative read"))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn offers(info: &SourceInfo, capability: &str) -> bool {
    info.capabilities.iter().any(|c| c == capability)
}

/// A source's entries, lent to a metadata provider. Writing is refused unless the library allows it and the source
/// offers it.
pub struct Access {
    source: Arc<dyn Source>,
    info: SourceInfo,
    writable: bool,
}

impl core::fmt::Debug for Access {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Access")
            .field("scheme", &self.info.scheme)
            .field("writable", &self.writable)
            .finish_non_exhaustive()
    }
}

impl Access {
    /// Access to `source`, writable when `writable` and the source offers writing.
    pub fn new(source: Arc<dyn Source>, info: SourceInfo, writable: bool) -> Access {
        Access {
            source,
            info,
            writable,
        }
    }
}

impl SourceAccess for Access {
    fn list_dir(&mut self, key: &str) -> Result<Vec<Entry>, ProviderError> {
        Ok(walk(&*self.source)?
            .into_iter()
            .filter(|e| e.parent.as_deref().unwrap_or_default() == key)
            .collect())
    }

    fn stat(&mut self, key: &str) -> Result<Entry, ProviderError> {
        match self.source.stat(key) {
            Err(e) if error::is_unsupported(&e) => walk(&*self.source)?
                .into_iter()
                .find(|entry| entry.key == key)
                .ok_or_else(|| error::not_found(key)),
            answer => answer,
        }
    }

    fn read(&mut self, key: &str, offset: u64, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let mut stream = self.source.open(key, offset)?;
        stream.read(dst)
    }

    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        if !self.writable {
            return Err(error::refused("this library does not write metadata"));
        }
        if !offers(&self.info, names::capability::WRITE) {
            return Err(error::refused("this source does not offer writing"));
        }
        self.source.write(key, bytes)
    }

    fn xattr(&mut self, key: &str) -> Result<Map, ProviderError> {
        if !offers(&self.info, names::capability::XATTR) {
            return Err(error::unsupported("this source has no attributes"));
        }
        self.source.xattr(key)
    }

    fn set_xattr(&mut self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        if !self.writable {
            return Err(error::refused("this library does not write metadata"));
        }
        if !offers(&self.info, names::capability::XATTR) {
            return Err(error::unsupported("this source has no attributes"));
        }
        self.source.set_xattr(key, name, value)
    }
}

/// Why a form asked of an [`Input`] was not had, when it is no failure of the job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unmet {
    /// Nothing gives that form of the item.
    Nothing(String),
    /// It cannot be made now: why, and how long to wait when said.
    Later(String, Option<Duration>),
}

/// What the last form asked was not had for, shared with the stream it is read from.
#[derive(Debug, Clone, Default)]
struct Missed(Arc<Mutex<Option<Unmet>>>);

impl Missed {
    fn note<T>(&self, answer: Result<T, ProviderError>) -> Result<T, ProviderError> {
        if let Err(why) = &answer {
            let unmet = if error::is_not_found(why) {
                Some(Unmet::Nothing(why.message().to_string()))
            } else if error::is_busy(why) {
                let wait = error::retry_after(why).map(Duration::from_secs);
                Some(Unmet::Later(why.message().to_string(), wait))
            } else {
                None
            };
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = unmet;
        }
        answer
    }

    fn clear(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn get(&self) -> Option<Unmet> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A form's stream, noting why it stopped.
struct Watched {
    stream: Object<dyn ByteStream>,
    missed: Missed,
}

impl ByteStream for Watched {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let answer = self.stream.read(dst);
        self.missed.note(answer)
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        ByteStream::size(&mut *self.stream)
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.stream.seek(offset)
    }
}

/// One item's bytes and record, lent to an enricher, and its other forms when it was given who makes them.
pub struct Input {
    source: Arc<dyn Source>,
    key: String,
    record: Map,
    forms: Option<(Arc<dyn Forms>, Subject)>,
    missed: Missed,
}

impl core::fmt::Debug for Input {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Input")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl Input {
    /// The entry `key` of `source`, described by `record` (an `ItemRecord` map).
    pub fn new(source: Arc<dyn Source>, key: &str, record: Map) -> Input {
        Input {
            source,
            key: key.to_string(),
            record,
            forms: None,
            missed: Missed::default(),
        }
    }

    /// The same, with `forms` making `subject` in the formats asked.
    #[must_use]
    pub fn with_forms(mut self, forms: Arc<dyn Forms>, subject: Subject) -> Input {
        self.forms = Some((forms, subject));
        self
    }

    pub(crate) fn unmet(&self) -> Option<Unmet> {
        self.missed.get()
    }
}

impl EnrichInput for Input {
    fn record(&mut self) -> Result<Map, ProviderError> {
        Ok(self.record.clone())
    }

    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.source.open(&self.key, offset)
    }

    fn convert(
        &mut self,
        format: &str,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let Some((forms, subject)) = &self.forms else {
            return Err(error::unsupported(
                "an enricher that reads a form says which in its input",
            ));
        };
        let stream = self.missed.note(forms.form(subject, format, &options))?;
        self.missed.clear();
        Ok(Watched {
            stream,
            missed: self.missed.clone(),
        }
        .into_object())
    }

    fn progress(&mut self, done: f64) -> Result<bool, ProviderError> {
        let _ = done;
        Ok(true)
    }
}
