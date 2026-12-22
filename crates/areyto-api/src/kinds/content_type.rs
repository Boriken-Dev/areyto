//! `areyto_content_type`: what an item is.
//!
//! A content type names its item kinds and their default [`Shape`], recognises entries by name (and the first bytes
//! when its name hints match), gives an item's icon, and may read technical facts and a thumbnail through a stream.

use guatiao::library::{Object, ProviderError};
use guatiao::{Bytes, FromValue, Map, Schema, ToValue};

use crate::facets::{FacetDef, FacetValue, Part, Selector};
use crate::kinds::source::ByteStream;
use crate::models::{GroupKey, IconRef, Image, OwnRows, RecordDecl};
use crate::shape::{Position, Shape};
use crate::time::TimeValue;

/// What an item is.
#[guatiao::kind(name = "areyto_content_type")]
pub trait ContentType: Send + Sync {
    /// Its id, its item kinds with their shapes, its facets and the formats it recognises.
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError>;

    /// Whether an entry is of this type, from what the probe carries. Pure and cheap: no I/O. A confidence of 0 says
    /// "not mine".
    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError>;

    /// The icon of an item of this type, from its record.
    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError>;

    /// Technical facts read through the item's bytes: duration, streams, page count, link type.
    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let _ = stream;
        Err(crate::error::unsupported(
            "this content type reads no technical facts",
        ))
    }

    /// A thumbnail no larger than `edge` pixels on its longer side.
    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
        let _ = (stream, edge);
        Err(crate::error::unsupported(
            "this content type makes no thumbnails",
        ))
    }

    /// `selector`, checked as a slice of an item of `item_kind` and answered in its plain form, before a part is made
    /// with it. A type checks every kind its item kind declares; the core's kinds through
    /// [`crate::selector::normalise`].
    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        let _ = (item_kind, selector);
        Err(crate::error::unsupported(
            "this content type makes no parts",
        ))
    }

    /// The bytes of the slice `selector` makes of an item of `item_kind`, in the item's format (the part's format is the
    /// whole's), for a type that can
    /// cut its own format (a capture's frames that match a filter).
    fn select(
        &self,
        item_kind: String,
        input: Object<dyn ByteStream>,
        selector: Selector,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = (item_kind, input, selector);
        Err(crate::error::unsupported(
            "this content type cuts no slices",
        ))
    }
}

/// A content type, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ContentTypeInfo {
    /// Its id: `pcap`, `comic`, `film`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// Its icon.
    pub icon: Option<IconRef>,
    /// Its item kinds, containers included.
    pub item_kinds: Vec<ItemKindInfo>,
    /// The facets it fills beyond the core's.
    #[map(default)]
    pub facets: Vec<FacetDef>,
    /// The vocabularies its facets take terms from.
    #[map(default)]
    pub vocabularies: Vec<String>,
    /// The formats it recognises.
    #[map(default)]
    pub formats: Vec<String>,
    /// File name patterns that make an entry worth a probe with its first bytes: `*.pcap`, `*.cb?`.
    #[map(default)]
    pub name_hints: Vec<String>,
    /// Its own tables, which `Probed::own` fills.
    #[map(default)]
    pub records: Vec<RecordDecl>,
    /// The version of how it recognises and probes, `None` being 0. Raising it makes the next scan read again every
    /// entry it covers (its name hints match, or it made the item), those it failed on or declined included.
    pub reader_version: Option<u32>,
    /// Whether it makes thumbnails of its items ([`ContentType::thumbnail`]).
    #[map(default)]
    pub thumbnails: bool,
}

/// One kind of item of a content type.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ItemKindInfo {
    /// Its id: `capture`, `comic_issue`, `season`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// Its icon.
    pub icon: Option<IconRef>,
    /// How its card is drawn: [`names::card`](crate::names::card).
    pub card: Option<String>,
    /// The item kind its items sit in: a season's series.
    pub parent: Option<String>,
    /// The shape its items have unless recognising or probing says otherwise. A container's structure is
    /// `container`.
    pub shape: Shape,
    /// Facet ids shown as list columns, in order.
    #[map(default)]
    pub list_columns: Vec<String>,
    /// Facet ids shown on its detail page, in order.
    #[map(default)]
    pub detail: Vec<String>,
    /// The slices its type can make of it, for parts a person makes.
    #[map(default)]
    pub selectors: Vec<SelectorDef>,
}

/// A kind of slice a content type can make of an item kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct SelectorDef {
    /// [`names::selector`](crate::names::selector).
    pub kind: String,
    /// What to show.
    pub title: String,
    /// How a value is written, for a person: `START_MS-END_MS`, a capture filter.
    #[map(default)]
    pub syntax: String,
    /// Values it accepts, as a person would write them; the content type suite checks each.
    #[map(default)]
    pub examples: Vec<String>,
}

/// An entry, as a content type is asked about it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Probe {
    /// Its file name.
    pub name: String,
    /// Its key in its source.
    pub key: String,
    /// Its size in bytes, when known.
    pub size: Option<u64>,
    /// Its format, when the source says.
    pub mime: Option<String>,
    /// Its first bytes, at most 64 KiB, only when the type's name hints matched.
    pub head: Option<Bytes>,
    /// The names beside it, for pairing parts: subtitles, cue sheets, sidecars.
    #[map(default)]
    pub siblings: Vec<String>,
}

/// What a content type says about an entry.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Recognition {
    /// Its item kind, one of those described.
    pub item_kind: String,
    /// How sure, 0 to 100; 0 is "not mine".
    pub confidence: u8,
    /// The group it belongs to before the catalog has the container.
    pub group: Option<GroupKey>,
    /// Where it sits in its sets.
    #[map(default)]
    pub positions: Vec<Position>,
    /// Siblings that belong to it.
    #[map(default)]
    pub parts: Vec<String>,
    /// Its shape, when not its item kind's default.
    pub shape: Option<Shape>,
    /// Its format, as the bytes say; the source's word for it is used when `None`.
    pub format: Option<String>,
    /// Facet values parsed from its name, keyed by facet id: kept as the type's own values. A `title` here names the
    /// item before one the probe reads in the bytes; for any other facet the probe's value stands.
    #[map(default)]
    pub hints: Map,
}

impl Recognition {
    /// "Not mine".
    pub fn not_mine() -> Recognition {
        Recognition::default()
    }
}

/// Technical facts a content type read through an item's bytes.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Probed {
    /// Facts keyed by facet id: duration, page count, packet count.
    #[map(default)]
    pub facts: Map,
    /// Its shape, when the bytes say more than the name did.
    pub shape: Option<Shape>,
    /// Its times.
    #[map(default)]
    pub times: Vec<TimeValue>,
    /// Facet values with an anchor or a confidence.
    #[map(default)]
    pub facets: Vec<FacetValue>,
    /// Parts the bytes hold, each an entry of the catalog: report one only where separate works are identified
    /// inside the file (a cue sheet's tracks, a capture's flows). Chapters are not parts: they go in the shape's
    /// table of contents ([`Shape::toc`](crate::shape::Shape::toc)).
    #[map(default)]
    pub parts: Vec<Part>,
    /// Rows of its own tables, each declared in `ContentTypeInfo::records`.
    #[map(default)]
    pub own: Vec<OwnRows>,
}
