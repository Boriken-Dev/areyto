//! `areyto_content_type`: what an item is.
//!
//! A content type names its item kinds and their default [`Shape`], recognises entries by name (and the first bytes
//! when its name hints match), gives an item's icon, and may read technical facts and a thumbnail through a stream
//! and lay out the details its page shows.

use guatiao::library::{Object, ProviderError};
use guatiao::{Bytes, FromValue, Map, Schema, ToValue};

use crate::facets::{FacetDef, FacetValue, Part, Selector};
use crate::kinds::source::ByteStream;
use crate::kinds::vocabulary::Term;
use crate::models::{GroupKey, IconRef, Image, ItemRecord, Notice, OwnRows, RecordDecl};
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

    /// The icon of an item of this type, from its record: its item kind's name, unless the type says otherwise.
    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        item.get("item_kind")
            .and_then(|kind| <&str>::try_from(kind).ok())
            .map(IconRef::symbol)
            .ok_or_else(|| crate::error::bad_value("an item record names its kind"))
    }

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

    /// One unit of an item of `item_kind`, or one member of a reflowable publication, as `ask` says: a page as a
    /// picture (its own bytes when it is in a format `ask.takes` names and no `edge` is asked, else fitted to `edge`
    /// in one of those formats), a section as its document. A type that cannot answer one says why with
    /// `unsupported`.
    fn unit(
        &self,
        item_kind: String,
        stream: &mut dyn ByteStream,
        ask: UnitAsk,
    ) -> Result<Unit, ProviderError> {
        let _ = (item_kind, stream, ask);
        Err(crate::error::unsupported(
            "this content type answers no units",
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

    /// The details of an item's page, as badges and sections of titled lines. Unsupported when the type lays out
    /// none: the node then shows the item kind's [`detail`](ItemKindInfo::detail) facets, with their units, as one
    /// section. What the node knows of the item's file (its library, name, size and times) it says itself.
    #[guatiao(since = 1)]
    fn page(&self, item: PageItem) -> Result<Page, ProviderError> {
        let _ = item;
        Err(crate::error::unsupported(
            "this content type lays out no page",
        ))
    }
}

/// An item, as [`ContentType::page`] is asked about it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PageItem {
    /// Its record.
    pub item: ItemRecord,
    /// The rows it has in the type's own tables.
    #[map(default)]
    pub own: Vec<OwnRows>,
    /// The names of the files that belong to it besides its own.
    #[map(default)]
    pub beside: Vec<String>,
    /// Its file's size in bytes, when it has one.
    pub size: Option<u64>,
}

/// The details of an item's page.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Page {
    /// A few words that say the most of it at a glance.
    #[map(default)]
    pub badges: Vec<String>,
    /// The sections, in order.
    #[map(default)]
    pub sections: Vec<PageSection>,
}

/// One section of a page.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PageSection {
    /// What it is of.
    pub title: String,
    /// Its lines, in order.
    pub lines: Vec<PageLine>,
}

/// One line of a section.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PageLine {
    /// What the line says of.
    pub label: String,
    /// What it says.
    pub text: String,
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
    /// What to show for the terms of its facets that are few and known: a value it does not list is shown as it is.
    #[map(default)]
    pub terms: Vec<FacetTerms>,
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
    /// The item formats whose units [`ContentType::unit`] answers, patterns allowed: a client is offered an item's
    /// units only when its format is one of these.
    #[map(default)]
    pub unit_formats: Vec<String>,
    /// The version of how it recognises and probes, `None` being 0. Raising it makes the next scan read again every
    /// entry it covers (its name hints match, or it made the item), those it failed on or declined included.
    pub reader_version: Option<u32>,
    /// Whether it makes thumbnails of its items ([`ContentType::thumbnail`]).
    #[map(default)]
    pub thumbnails: bool,
    /// The item formats it makes thumbnails of, patterns allowed; none: every format it has. An item of another
    /// format is offered no `thumb`, so a client never asks for a picture that cannot be made.
    #[map(default)]
    pub thumbnail_formats: Vec<String>,
}

/// The terms of a facet, with what to show for each.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct FacetTerms {
    /// The facet, one of [`ContentTypeInfo::facets`].
    pub facet: String,
    /// Its terms. A hierarchical facet's term has the whole value as its id (`net/web`), each level a term.
    pub terms: Vec<Term>,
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
    /// What the bytes would not give, in words, beside what was read: a file cut short, a part of it damaged. The
    /// node names the entry itself, whatever `subject` says.
    #[map(default)]
    pub notices: Vec<Notice>,
}

/// What [`ContentType::unit`] is asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct UnitAsk {
    /// The unit, from zero, in reading order; ignored when `path` is set.
    #[map(default)]
    pub index: u32,
    /// A member of a reflowable publication by its path in the publication (a section, a style, a font, a picture),
    /// answered only when the publication's own manifest lists it.
    pub path: Option<String>,
    /// The most pixels a picture may have on its longer side; `None` asks for it as it is.
    pub edge: Option<u32>,
    /// The picture formats the caller draws, best liked first: a page in one of them is answered as it is when no
    /// `edge` is asked; a fitted picture is written in the first of them the type can write. Empty takes any.
    #[map(default)]
    pub takes: Vec<String>,
}

/// One unit or member of an item, as [`ContentType::unit`] answers it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Unit {
    /// Its format, a MIME type: `image/jpeg`, `application/xhtml+xml`, `text/css`.
    pub format: String,
    /// Its bytes.
    pub bytes: Bytes,
    /// The member of the publication it is, for a unit that is a document whose relative links name other members.
    pub path: Option<String>,
    /// A picture's width in pixels, when known.
    pub width: Option<u32>,
    /// A picture's height in pixels, when known.
    pub height: Option<u32>,
}
