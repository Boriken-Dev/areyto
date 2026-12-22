//! `areyto_metadata`: reading and writing what is said about an item, at one location.
//!
//! A metadata provider never opens a path: it reads and writes beside the item through the [`SourceAccess`] the core
//! lends for the call, so a sidecar or an attribute works the same on a disk, a bucket or a share, and the core
//! decides whether a write is allowed.

use guatiao::library::ProviderError;
use guatiao::{FromValue, Map, Schema, ToValue};

use crate::kinds::source::SourceAccess;
use crate::models::{ArtRef, IconRef, Image, ItemRef, Notice, Record, RecordDecl};

/// Metadata at one location.
#[guatiao::kind(name = "areyto_metadata")]
pub trait Metadata: Send + Sync {
    /// What it covers and where it reads.
    fn describe(&self) -> Result<MetadataInfo, ProviderError>;

    /// What metadata exists for the item: the paired sidecars, the attributes present, the item itself, search
    /// hits.
    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError>;

    /// The record a candidate holds.
    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError>;

    /// Writes the record where this provider reads it.
    fn write(
        &self,
        item: ItemRef,
        record: Record,
        at: &mut dyn SourceAccess,
    ) -> Result<Written, ProviderError> {
        let _ = (item, record, at);
        Err(crate::error::unsupported(
            "this metadata provider does not write",
        ))
    }

    /// The picture an [`ArtRef`] it named points at.
    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = (item, art, at);
        Err(crate::error::unsupported(
            "this metadata provider has no artwork",
        ))
    }

    /// An icon from the record: a studio's logo, a cover. None set: the content type's icon stands.
    fn icon(&self, item: ItemRef, record: &Map) -> Result<IconRef, ProviderError> {
        let _ = (item, record);
        Ok(IconRef::default())
    }
}

/// A metadata provider, described.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct MetadataInfo {
    /// Its id: `nfo`, `comicinfo`, `exif`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The content types it covers; `*` for any.
    #[map(default)]
    pub content_types: Vec<String>,
    /// Where it reads: [`names::location`](crate::names::location).
    pub location: String,
    /// The facets it fills.
    #[map(default)]
    pub facets: Vec<String>,
    /// Whether it writes.
    #[map(default)]
    pub writes: bool,
    /// Whether it has artwork.
    #[map(default)]
    pub artwork: bool,
    /// Whether it sends names, hashes or bytes off this node: an online lookup.
    #[map(default)]
    pub sends_content: bool,
    /// Its own tables, which `Record::own` fills.
    #[map(default)]
    pub records: Vec<RecordDecl>,
    /// The version of how it finds and reads, `None` being 0. Raising it makes the next scan read again the entries of
    /// every item of a type it covers, those it found nothing for included.
    pub reader_version: Option<u32>,
    /// How fast it may be asked, for a provider the core asks by jobs (location `online` or `remote`): `None` is
    /// [`Pace::default`].
    pub pace: Option<Pace>,
    /// What its service's terms ask to be shown wherever what it says is shown: an attribution.
    #[map(default)]
    pub notices: Vec<Notice>,
}

/// How fast a provider that reaches a service may be asked: each `find` and each `read` is one call. A provider whose
/// call makes several requests of its service states the pace of its calls.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Pace {
    /// Calls a second, at most; at least 1.
    #[map(default = 4)]
    pub per_second: u32,
    /// Calls at once, at most; at least 1.
    #[map(default = 2)]
    pub at_once: u32,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            per_second: 4,
            at_once: 2,
        }
    }
}

/// Metadata that exists for an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Candidate {
    /// The provider's own key for it: a sidecar's key, an online id.
    pub key: String,
    /// What to show.
    pub title: String,
    /// The year it names, to tell hits apart.
    pub year: Option<i32>,
    /// How sure it matches the item, 0 to 100.
    pub confidence: u8,
    /// Anything else worth showing when a person chooses.
    #[map(default)]
    pub detail: Map,
    /// Its pictures, to show a person who chooses: fetched through the provider's `artwork`.
    #[map(default)]
    pub artwork: Vec<ArtRef>,
}

/// What a write did.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Written {
    /// The keys written: sidecars, attributes.
    #[map(default)]
    pub keys: Vec<String>,
    /// Fields it could not write here.
    #[map(default)]
    pub notices: Vec<Notice>,
}
