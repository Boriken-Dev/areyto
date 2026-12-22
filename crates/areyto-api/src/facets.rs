//! Facets: what can be said about an item, by whom, and where in it.
//!
//! A content type, a metadata provider or an enricher declares the facets it fills ([`FacetDef`]) and writes values
//! ([`FacetValue`]). The core stores them in layers by source: a rerun replaces only its own layer, and a person's
//! values are the top layer. Entities and relations make the graph; sensitivity drives access and redaction.

use guatiao::{FromValue, Map, Schema, Timestamp, ToValue, Value};

/// Facet ids shared by every content type. Two types declaring one of these mean the same thing by it.
pub mod id {
    /// The item's title.
    pub const TITLE: &str = "title";
    /// The year it was made or released.
    pub const YEAR: &str = "year";
    /// Its genre.
    pub const GENRE: &str = "genre";
    /// Its language, as a BCP 47 tag.
    pub const LANGUAGE: &str = "language";
    /// The people it names.
    pub const PEOPLE: &str = "people";
    /// A summary of it.
    pub const SUMMARY: &str = "summary";
    /// Labels an enricher or a person gave it.
    pub const LABELS: &str = "labels";
    /// Its series.
    pub const SERIES: &str = "series";
}

/// A facet a content type, metadata provider or enricher fills.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct FacetDef {
    /// Its id: one namespace per catalog. A second declaration with another `value` is filed as `<type>.<id>`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// What its values are: [`names::value`](crate::names::value).
    pub value: String,
    /// Whether an item may have several values.
    #[map(default)]
    pub multi: bool,
    /// The vocabulary its terms come from, for a `term` facet.
    pub vocabulary: Option<String>,
    /// Whether its terms form a hierarchy (`eth/ipv4/tcp/tls`), so `under` queries apply.
    #[map(default)]
    pub hierarchical: bool,
    /// The unit of a `number` facet: `ms`, `bytes`, `mm`.
    pub unit: Option<String>,
    /// The item kinds it applies to; empty for every kind.
    #[map(default)]
    pub applies_to: Vec<String>,
    /// What the views may use it for: [`names::use_for`](crate::names::use_for).
    #[map(default)]
    pub use_for: Vec<String>,
    /// Whether its values are sensitive: shown and shared only as access allows.
    #[map(default)]
    pub sensitive: bool,
}

/// One value of a facet on an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct FacetValue {
    /// The facet's id.
    pub facet: String,
    /// The value, of the kind the facet declares.
    pub value: Value,
    /// How sure the writer is, 0 to 100.
    pub confidence: Option<u8>,
    /// Who wrote it: [`names::source::of`](crate::names::source::of).
    pub source: String,
    /// The node that vouches for it. The core fills it in.
    pub node: Option<String>,
    /// Where in the item it is.
    pub anchor: Option<Anchor>,
    /// When it was written. The core fills it in.
    pub at: Option<Timestamp>,
    /// The model that produced it, `name@version`.
    pub model: Option<String>,
}

/// Where in an item a value is. Which fields are set follows [`kind`](Anchor::kind):
/// [`names::anchor`](crate::names::anchor).
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Anchor {
    /// [`names::anchor`](crate::names::anchor).
    pub kind: String,
    /// The unit of a sequence, from zero: for `box` and `text`.
    pub unit: Option<u32>,
    /// A box's left edge, 0 to 1 of the unit's width.
    pub x: Option<f64>,
    /// A box's top edge, 0 to 1 of the unit's height.
    pub y: Option<f64>,
    /// A box's width, 0 to 1.
    pub w: Option<f64>,
    /// A box's height, 0 to 1.
    pub h: Option<f64>,
    /// A time range's start, in milliseconds on the item's clock.
    pub start_ms: Option<u64>,
    /// A time range's end.
    pub end_ms: Option<u64>,
    /// The first packet of a range, from zero.
    pub first: Option<u64>,
    /// The last packet of a range.
    pub last: Option<u64>,
    /// A flow's key.
    pub key: Option<String>,
    /// A text range's first character on its unit.
    pub start: Option<u32>,
    /// A text range's end, exclusive.
    pub end: Option<u32>,
}

/// Something items share: a person, a host, an organisation. The same host in two captures is one entity.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Entity {
    /// Its id: the writer's key, stable across runs (a host's address, a face cluster's id).
    pub id: String,
    /// What it is: [`names::entity`](crate::names::entity).
    #[map(rename = "type")]
    pub kind: String,
    /// What to show.
    pub label: String,
    /// Anything else known about it: names, first and last seen.
    #[map(default)]
    pub properties: Map,
    /// Ids it was merged from.
    #[map(default)]
    pub merged_from: Vec<String>,
}

/// A relation between two entities, or an entity and an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Relation {
    /// An entity's or an item's id.
    pub from: String,
    /// An entity's or an item's id.
    pub to: String,
    /// What it says: [`names::relation`](crate::names::relation).
    pub kind: String,
    /// How strong it is: bytes exchanged, times seen together.
    pub weight: Option<f64>,
    /// Facts about it: bytes, packets, protocols.
    #[map(default)]
    pub facets: Map,
    /// Where in the item it was seen.
    pub anchor: Option<Anchor>,
}

/// How sensitive an item is, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Sensitivity {
    /// [`names::sensitivity`](crate::names::sensitivity).
    pub level: String,
    /// Why: `credentials`, `pii`, `location`, `faces`, `payment`, `health`.
    #[map(default)]
    pub reasons: Vec<String>,
    /// Who said so, as for a [`FacetValue`].
    pub source: String,
}

/// A part of an item: a CD's track, a capture's flow, a person's cut. It is an entry of the catalog, an item of its
/// own whose parent is the whole and whose bytes are the whole's, sliced by its selector. Report one only for separate
/// works identified inside a file; a chapter is navigation, a [`TocEntry`](crate::shape::TocEntry) of the shape.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Part {
    /// Its key, stable across runs of the provider that reports it.
    pub key: String,
    /// What to show.
    pub title: String,
    /// Its item kind.
    pub item_kind: String,
    /// The slice of the parent it is.
    pub selector: Selector,
    /// Where it sits in its parent's sets: `{axis: track, index: "3"}`.
    #[map(default)]
    pub positions: Vec<crate::shape::Position>,
    /// Its own facet values: a track's title and performer, a flow's protocols.
    #[map(default)]
    pub facets: Vec<FacetValue>,
    /// Its own times.
    #[map(default)]
    pub times: Vec<crate::time::TimeValue>,
}

/// A slice of an item: [`names::selector`](crate::names::selector).
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Selector {
    /// [`names::selector`](crate::names::selector).
    pub kind: String,
    /// The slice, in the kind's own terms.
    pub value: String,
}
