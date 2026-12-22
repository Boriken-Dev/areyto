//! areyto metadata kept in a file's extended attributes.
//!
//! [`Xattr`] is a metadata provider for any content type. It reads `user.areyto.<facet>` as the
//! facet's value, and the attributes desktops already write: `user.xdg.comment` as the summary,
//! `user.xdg.tags` as labels, and `user.dublincore.{title,description,creator,subject}`. It
//! writes a record's text, number and true-or-false fields back as `user.areyto.<facet>`. All of
//! it goes through the `SourceAccess` the core lends, so a source without attributes answers
//! `unsupported`.

#![forbid(unsafe_code)]

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Written};
use areyto_api::models::{ItemRef, Notice, Person, Record};
use areyto_api::{Metadata, SourceAccess, error, names};

/// This provider's id.
pub const ID: &str = "xattr";

/// The prefix of the attributes this provider writes: `user.areyto.<facet>`.
pub const PREFIX: &str = "user.areyto.";

/// The longest attribute value read, in bytes; a longer one is skipped.
pub const MAX_VALUE: usize = 64 * 1024;

/// Metadata in extended attributes.
#[derive(Debug, Clone, Default, Provider)]
#[provider(
    Metadata,
    crate = ::areyto_api::guatiao,
    id = "areyto_metadata_xattr",
    name = "Extended attributes"
)]
pub struct Xattr;

fn key_of(item: &ItemRef) -> Result<&str, ProviderError> {
    item.key
        .as_deref()
        .ok_or_else(|| error::bad_value("the item has no key in its source"))
}

/// An attribute's value as text, when it is UTF-8 and not too long.
fn text(value: &Value) -> Option<String> {
    let bytes = Bytes::from_value(value).ok()?;
    let bytes: &[u8] = bytes.as_ref();
    if bytes.len() > MAX_VALUE {
        return None;
    }
    let text = core::str::from_utf8(bytes).ok()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A list of words from `a, b; c` or one per line.
fn words(text: &str) -> List {
    let mut list = List::new();
    for word in text
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        list.push(word);
    }
    list
}

/// What the attributes say, as a record.
fn record_of(attributes: &Map) -> Record {
    let mut record = Record::default();
    let mut fields = Map::new();
    for entry in attributes.iter() {
        let name = entry.key();
        let Some(text) = text(entry.value()) else {
            continue;
        };
        if let Some(facet) = name.strip_prefix(PREFIX) {
            if !facet.is_empty() {
                fields.set(facet, text);
            }
            continue;
        }
        match name {
            "user.xdg.comment" | "user.dublincore.description" => {
                if !fields.contains_key(id::SUMMARY) {
                    fields.set(id::SUMMARY, text);
                }
            }
            "user.dublincore.title" => {
                if !fields.contains_key(id::TITLE) {
                    fields.set(id::TITLE, text);
                }
            }
            "user.xdg.tags" | "user.dublincore.subject" => {
                if !fields.contains_key(id::LABELS) {
                    fields.set(id::LABELS, words(&text));
                }
            }
            "user.dublincore.creator" => record.people.push(Person {
                name: text,
                role: "creator".to_string(),
                ..Person::default()
            }),
            _ => {}
        }
    }
    record.fields = fields;
    record
}

/// A field's value as attribute text, when it is one value with a text form.
fn attribute_text(value: &Value) -> Option<String> {
    if let Ok(text) = String::from_value(value) {
        return Some(text);
    }
    if let Ok(number) = i64::from_value(value) {
        return Some(number.to_string());
    }
    if let Ok(number) = f64::from_value(value) {
        return Some(number.to_string());
    }
    bool::from_value(value).ok().map(|b| b.to_string())
}

impl Metadata for Xattr {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            records: Vec::new(),
            reader_version: None,
            id: ID.to_string(),
            title: "Extended attributes".to_string(),
            content_types: vec!["*".to_string()],
            location: names::location::XATTR.to_string(),
            facets: vec![
                id::TITLE.to_string(),
                id::SUMMARY.to_string(),
                id::LABELS.to_string(),
            ],
            writes: true,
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
        let key = key_of(&item)?;
        let record = record_of(&at.xattr(key)?);
        if record.fields.is_empty() && record.people.is_empty() {
            return Ok(Vec::new());
        }
        let title = record
            .fields
            .get(id::TITLE)
            .and_then(|v| String::from_value(v).ok())
            .unwrap_or_default();
        Ok(vec![Candidate {
            key: key.to_string(),
            title,
            year: None,
            // The attributes are on the file itself: there is nothing to match.
            confidence: 100,
            detail: Map::new(),
            ..Candidate::default()
        }])
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        if item.key.as_deref().is_some_and(|own| own != key) {
            return Err(error::bad_value(
                "attributes are read from the item's own key",
            ));
        }
        Ok(record_of(&at.xattr(key)?))
    }

    fn write(
        &self,
        item: ItemRef,
        record: Record,
        at: &mut dyn SourceAccess,
    ) -> Result<Written, ProviderError> {
        let key = key_of(&item)?.to_string();
        let mut notices = Vec::new();
        for entry in record.fields.iter() {
            let facet = entry.key();
            let Some(text) = attribute_text(entry.value()) else {
                notices.push(Notice::warning(
                    facet,
                    "not written: only one text, number or true-or-false value is",
                ));
                continue;
            };
            at.set_xattr(&key, &format!("{PREFIX}{facet}"), text.as_bytes())?;
        }
        Ok(Written {
            keys: vec![key],
            notices,
        })
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
