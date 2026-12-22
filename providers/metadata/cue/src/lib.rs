//! Cue sheets beside audio files as areyto metadata.
//!
//! [`Cue`] finds the sheet beside an audio file (`<stem>.cue` or `<name>.cue`), and reads the
//! album's title and performer and, for each of the file's tracks, a part: kind `track`, its time
//! from its `INDEX 01` to the next track's, its title and performer. A sheet naming several files
//! gives each file only its own tracks. It never writes. Everything goes through the
//! `SourceAccess` the core lends.

#![forbid(unsafe_code)]

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Provider, Status, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo};
use areyto_api::models::{ItemRef, Record};
use areyto_api::{Metadata, SourceAccess, error, names};
use areyto_kit::cue::{self, Sheet};

/// The provider's id.
pub const ID: &str = "cue";

/// The content type whose items it describes.
pub const CONTENT_TYPE: &str = "audio";

/// The item kind of the parts it reports.
pub const TRACK: &str = "track";

/// Metadata from cue sheets.
#[derive(Debug, Clone, Default, Provider)]
#[provider(
    Metadata,
    crate = ::areyto_api::guatiao,
    id = "areyto_metadata_cue",
    name = "Cue sheets"
)]
pub struct Cue;

fn source() -> String {
    names::source::of(names::source::METADATA, ID)
}

fn own_key(item: &ItemRef) -> Result<&str, ProviderError> {
    item.key
        .as_deref()
        .ok_or_else(|| error::bad_value("the item has no key in its source"))
}

/// The sheet keys that may describe the file `key`, most likely first.
pub fn places(key: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let (folder, name) = key.rsplit_once('/').map_or(("", key), |(f, n)| (f, n));
    let beside = |file: String| {
        if folder.is_empty() {
            file
        } else {
            format!("{folder}/{file}")
        }
    };
    if let Some((stem, _)) = name.rsplit_once('.') {
        keys.push(beside(format!("{stem}.cue")));
    }
    keys.push(beside(format!("{name}.cue")));
    keys
}

/// The sheet at `key`.
fn load(key: &str, at: &mut dyn SourceAccess) -> Result<Sheet, ProviderError> {
    if !key.to_ascii_lowercase().ends_with(".cue") {
        return Err(error::bad_value("a cue sheet's key ends in .cue"));
    }
    let mut bytes = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let offset = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if offset > cue::MAX_SIZE {
            return Err(error::refused("a cue sheet larger than 1 MiB"));
        }
        let n = usize::try_from(at.read(key, offset, &mut buffer)?).unwrap_or(0);
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..n.min(buffer.len())]);
    }
    // Sheets written by CD rippers are often Latin-1: each byte is its own character then.
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| e.into_bytes().iter().map(|b| char::from(*b)).collect());
    cue::parse(&text)
}

fn name_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

impl Metadata for Cue {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            records: Vec::new(),
            reader_version: None,
            id: ID.to_string(),
            title: "Cue sheets".to_string(),
            content_types: vec![CONTENT_TYPE.to_string()],
            location: names::location::SIDECAR.to_string(),
            facets: vec![id::TITLE.to_string(), id::PEOPLE.to_string()],
            writes: false,
            artwork: false,
            sends_content: false,
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let key = own_key(&item)?;
        let mut found = Vec::new();
        for place in places(key) {
            match at.stat(&place) {
                Ok(_) => {}
                Err(e) if e.status == Status::GUATIAO_ERR_NOT_FOUND => continue,
                Err(e) => return Err(e),
            }
            let (title, confidence) = match load(&place, at) {
                Ok(sheet) if !cue::tracks_of(&sheet, name_of(key)).is_empty() => {
                    (sheet.title.unwrap_or_default(), 95)
                }
                // A sheet for other files, or one that does not read: named so the core can say why.
                Ok(_) => continue,
                Err(_) => (String::new(), 10),
            };
            found.push(Candidate {
                key: place,
                title,
                year: None,
                confidence,
                detail: Map::new(),
                ..Candidate::default()
            });
        }
        Ok(found)
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let sheet = load(key, at)?;
        let tracks = cue::tracks_of(&sheet, name_of(own_key(&item)?));
        let mut record = Record::default();
        if let Some(title) = &sheet.title {
            record.fields.set(id::TITLE, Value::from(title.as_str()));
        }
        if let Some(performer) = &sheet.performer {
            record
                .fields
                .set(id::PEOPLE, Value::from(performer.as_str()));
        }
        record.parts = cue::parts(tracks, TRACK, &source());
        Ok(record)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
