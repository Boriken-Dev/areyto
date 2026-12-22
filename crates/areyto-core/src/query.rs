//! One query model for search, filters, smart collections, the map, the timeline and the graph.
//!
//! A [`Query`] narrows the catalog with `all` (every term holds), `any` (at least one does, when there are any) and
//! `not` (none does). A [`Term`] is `{facet, op, value}`. Besides the facets types declare, a term may name:
//!
//! | facet | means |
//! | --- | --- |
//! | [`field::TYPE`], [`field::KIND`] | the item's content type, item kind |
//! | [`field::TEMPORALITY`], [`field::STRUCTURE`] | its shape's words |
//! | [`field::PARENT`], [`field::PART`] | the item it is in, the layer that cut it from a whole |
//! | [`field::ANY_TEXT`] (`*`) | any text value, with [`op::TEXT`] |
//! | a time's reason (`captured`, `taken`), or [`field::ANY_TIME`] | its times, with [`op::DURING`] or [`op::EXISTS`] |
//! | a place's reason (`taken_at`), or [`field::ANY_PLACE`] | its places, with [`op::WITHIN`] or [`op::EXISTS`] |

pub mod text;

use areyto_api::guatiao::{FromValue, Schema, ToValue};

/// The operators.
pub mod op {
    /// Equal, as text.
    pub const EQ: &str = "=";
    /// Has no value equal to it.
    pub const NE: &str = "!=";
    /// Less than, as a number.
    pub const LT: &str = "<";
    /// At most, as a number.
    pub const LE: &str = "<=";
    /// More than, as a number.
    pub const GT: &str = ">";
    /// At least, as a number.
    pub const GE: &str = ">=";
    /// One of a comma-separated list.
    pub const IN: &str = "in";
    /// The value or anything below it in a `/` hierarchy.
    pub const UNDER: &str = "under";
    /// Inside a box, `west,south,east,north` in degrees.
    pub const WITHIN: &str = "within";
    /// Overlapping a span: `2026`, `2026-12`, `2026-12-05`, or `FROM..TO` of those.
    pub const DURING: &str = "during";
    /// Words in a text value.
    pub const TEXT: &str = "text";
    /// Has any value.
    pub const EXISTS: &str = "exists";
    /// Every operator, in the order the text form tries the comparisons.
    pub const ALL: [&str; 12] = [
        GE, LE, NE, GT, LT, EQ, IN, UNDER, WITHIN, DURING, TEXT, EXISTS,
    ];
    /// The operators the text form writes as words, `facet:op:value`.
    pub const WORDS: [&str; 6] = [IN, UNDER, WITHIN, DURING, TEXT, EXISTS];
}

/// Facets every item has.
pub mod field {
    /// The content type's id.
    pub const TYPE: &str = "type";
    /// The item kind's id.
    pub const KIND: &str = "kind";
    /// The shape's temporality.
    pub const TEMPORALITY: &str = "temporality";
    /// The shape's structure.
    pub const STRUCTURE: &str = "structure";
    /// The layer that made a part (`enricher:pcap-dissect`, `person:<id>`): `part exists` matches parts, a `not` of it
    /// the wholes.
    pub const PART: &str = "part";
    /// The id of the item it is in, a container or a whole: `parent exists` matches members and parts, a `not` of it
    /// the top of the catalog.
    pub const PARENT: &str = "parent";
    /// The id of the library it belongs to: `library:<id>` holds one library's items.
    pub const LIBRARY: &str = "library";
    /// Any text value.
    pub const ANY_TEXT: &str = "*";
    /// A time of any reason.
    pub const ANY_TIME: &str = "time";
    /// A place of any reason.
    pub const ANY_PLACE: &str = "place";
    /// What starts a provider column's term, `@<table>.<column>`: `<table>` is the table's name in the database
    /// ([`RecordTable::table`](crate::store::RecordTable::table)), `<column>` one of its columns of text, a number
    /// or a bool. A column kept as a facet's value is queried as that facet.
    pub const RECORD: &str = "@";
}

/// A query.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Query {
    /// Every one holds.
    #[map(default)]
    pub all: Vec<Term>,
    /// At least one holds, when there are any.
    #[map(default)]
    pub any: Vec<Term>,
    /// None holds.
    #[map(default)]
    pub not: Vec<Term>,
}

/// One condition on one facet.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Term {
    /// A facet id, or one of [`field`].
    pub facet: String,
    /// One of [`op`].
    pub op: String,
    /// What it is compared with, as text; empty for [`op::EXISTS`].
    #[map(default)]
    pub value: String,
}

impl Term {
    /// `facet op value`.
    pub fn new(facet: &str, op: &str, value: &str) -> Term {
        Term {
            facet: facet.to_string(),
            op: op.to_string(),
            value: value.to_string(),
        }
    }
}
