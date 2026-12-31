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
//! | [`field::VISIBILITY`] | whether it is in view, by a word of [`visibility`], with [`op::EQ`], [`op::NE`] or [`op::IN`] |
//! | [`field::STATE`] | what the query's person did with it, by a word of [`state`], with [`op::EQ`], [`op::NE`] or [`op::IN`] |
//! | [`field::PLAYED_WITHIN`] | whether the query's person played it in the last `<N>d` days, by their log, with [`op::EQ`] or [`op::NE`] |
//!
//! A query answers only what is in view of the one asking: an item whose visibility, or that of anything it is in
//! or a part of, is not `shown` ([`Item::out_of_view`](crate::Item::out_of_view)), and one the [`Query::person`]
//! hid, or that is under one they hid, are left out of every answer: the items, their counts, the views, the map,
//! the timeline, the graph, a collection's items, a whole's parts and the duplicates. A query with a term on
//! [`field::VISIBILITY`] decides that itself. Being out of view is tidiness, not access: the store's methods that take
//! no query ([`Store::item`], [`Store::members`], [`Store::parts`]) see every item, for the catalog's own work.

pub mod text;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::names;

use crate::model::Item;
use crate::store::Store;
use crate::{Error, Result};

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
    /// Whether it is in view ([`visibility`](super::visibility)): naming it in any term lifts the rule that a query
    /// answers only what is in view.
    pub const VISIBILITY: &str = "visibility";
    /// What the query's person has done with it ([`state`](super::state)): `state:going` is what they have begun and
    /// not finished. A query with no person answers none.
    pub const STATE: &str = "state";
    /// Whether the query's person played it in the last `<N>d` days, by their log of plays: `played-within:30d`. A
    /// query with no person answers none.
    pub const PLAYED_WITHIN: &str = "played-within";
    /// What starts a provider column's term, `@<table>.<column>`: `<table>` is the table's name in the database
    /// ([`RecordTable::table`](crate::store::RecordTable::table)), `<column>` one of its columns of text, a number
    /// or a bool. A column kept as a facet's value is queried as that facet.
    pub const RECORD: &str = "@";
}

/// What a term on [`field::VISIBILITY`] compares with: a word of
/// [`names::visibility`], or one of these.
///
/// - `shown`: what is in view of the one asking, as a query without such a term answers;
/// - another word (`hidden`, `temporary`, or one a later build knows): what that word keeps out of view for everyone,
///   on the item itself or on something it is in;
/// - [`ANY`](visibility::ANY): every item;
/// - [`MINE`](visibility::MINE): what the [`Query::person`] hid, and what is under it.
pub mod visibility {
    /// Every item, in view or not.
    pub const ANY: &str = "any";
    /// What the person asking hid.
    pub const MINE: &str = "mine";
}

/// The words a term on [`field::STATE`] compares with, each about the [`Query::person`]'s own
/// [`UserState`](crate::state::UserState) of an item.
pub mod state {
    /// Begun and not finished: a place kept, a time past the start or a unit past the first. Reaching the end clears
    /// the place, so a finished item is not going on.
    pub const GOING: &str = "going";
    /// Finished at least once.
    pub const PLAYED: &str = "played";
    /// A favourite.
    pub const FAVOURITE: &str = "favourite";
    /// Rated.
    pub const RATED: &str = "rated";
    /// Every word.
    pub const ALL: [&str; 4] = [GOING, PLAYED, FAVOURITE, RATED];
}

/// How a query's items are ordered ([`Store::query_sorted`]).
pub mod sort {
    /// By id: what [`Store::query`](crate::Store::query) answers.
    pub const ID: &str = "id";
    /// What the query's person played latest first, then the rest by id.
    pub const PLAYED: &str = "played";
    /// Every order.
    pub const ALL: [&str; 2] = [ID, PLAYED];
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
    /// Whose own hiding ([`UserState::hidden`](crate::state::UserState::hidden)) keeps items out of the answer:
    /// `person:<id>`, set by whoever asks on that person's behalf; none for no one's. The text form never sets it.
    pub person: Option<String>,
}

impl Query {
    /// What is in view of `person` (`person:<id>`), or of everyone: the query to narrow what is gathered for them.
    pub fn seen_by(person: Option<&str>) -> Query {
        Query {
            person: person.map(str::to_string),
            ..Query::default()
        }
    }

    /// Every item, in view or not.
    pub fn everything() -> Query {
        Query {
            all: vec![Term::new(field::VISIBILITY, op::EQ, visibility::ANY)],
            ..Query::default()
        }
    }

    /// Whether a term names [`field::VISIBILITY`]: the query then decides itself what it answers of what is out of
    /// view.
    pub fn names_visibility(&self) -> bool {
        self.all
            .iter()
            .chain(&self.any)
            .chain(&self.not)
            .any(|t| t.facet == field::VISIBILITY)
    }

    /// The items both `self` and `other` answer, as one query: their terms together, with `other`'s person when it
    /// names one.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when both have `any` terms, which one query cannot hold apart.
    pub fn and(&self, other: &Query) -> Result<Query> {
        let any = match (self.any.is_empty(), other.any.is_empty()) {
            (_, true) => self.any.clone(),
            (true, false) => other.any.clone(),
            (false, false) => {
                return Err(Error::Invalid(
                    "two queries that both have `any` terms are not joined into one".to_string(),
                ));
            }
        };
        Ok(Query {
            all: [self.all.as_slice(), other.all.as_slice()].concat(),
            any,
            not: [self.not.as_slice(), other.not.as_slice()].concat(),
            person: other.person.clone().or_else(|| self.person.clone()),
        })
    }
}

/// Whether an item whose own visibility is `word` is in view: only [`names::visibility::SHOWN`] is.
pub fn in_view(word: &str) -> bool {
    word == names::visibility::SHOWN
}

/// The members of `item` (a container's or a whole's parts) that `within` answers, in the store's order: what a
/// person is shown of what is in it.
///
/// # Errors
///
/// When the store fails, or `within` is not a query it answers.
pub fn members(store: &dyn Store, item: &str, within: &Query) -> Result<Vec<Item>> {
    let members = store.members(item)?;
    let ids: Vec<String> = members.iter().map(|m| m.id.clone()).collect();
    let seen: alloc::collections::BTreeSet<String> =
        store.seen(within, &ids)?.into_iter().collect();
    Ok(members
        .into_iter()
        .filter(|m| seen.contains(&m.id))
        .collect())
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
