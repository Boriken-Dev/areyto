//! The areyto catalog core: items, and what is said about them, stored and queried without knowing any content type.
//!
//! Every fact about an item is a facet value written in a layer by its source (an enricher, a metadata provider, a
//! person), or an entity, relation, time or place in such a layer. The [`Store`] keeps the layers apart, so a rerun
//! replaces only its own and a person's rejection hides a value whoever wrote it, and answers one [`Query`](query::Query)
//! model for search, filters, smart collections, the map, the timeline and the graph.
//!
//! [`DbStore`] is the store, on the database a coqui-db location names, kept through coqui-db's records alone, with a
//! text index of text values' words and a bounds index of places.
//!
//! Items come from [`scan`](scan::scan): a library's sources listed and diffed, each entry recognised by the content
//! type surest of it, paired with metadata by the library's profile ([`pair`]), and given jobs that a
//! [`Scheduler`](jobs::Scheduler) runs on the devices a compute profile allows. The core takes every provider as its
//! kind's trait through [`Providers`](registry::Providers), and reads bytes only through a source.
#![forbid(unsafe_code)]

extern crate alloc;

pub mod access;
pub mod art;
pub mod collections;
pub mod entities;
pub mod facets;
pub mod forms;
pub mod geocode;
pub mod hash;
pub mod icon;
pub mod jobs;
pub mod library;
pub mod lookup;
pub mod merge;
pub mod model;
pub mod nodes;
pub mod pair;
pub mod parts;
pub mod places;
pub mod play;
pub mod playback;
pub mod playlists;
pub mod profile;
pub mod query;
pub mod records;
pub mod registry;
pub mod scan;
pub mod state;
pub mod store;
pub mod times;
pub mod views;
pub mod visibility;
pub mod wire;

use areyto_api::guatiao::{FromValue, Schema, ToValue};

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub use model::{Item, PartOf};
pub use store::db::{DbStore, People};
pub use store::{
    Declared, EntryRow, EventRow, FacetCount, LayerWrite, QueryResult, RecordTable, Store,
};

/// What went wrong in the store.
#[derive(Debug)]
pub enum Error {
    /// The database refused, could not be reached, or its schema does not fit this build.
    Database(coqui_db::Error),
    /// A value could not be written or read as a Guatiao value.
    Value(String),
    /// An argument the store does not accept: an unknown operator, a malformed range, a zoom past the setting, a
    /// catalog older than this build opens.
    Invalid(String),
    /// What was asked for does not exist.
    NotFound(String),
    /// A provider failed where the core cannot go on without it.
    Provider(String),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Database(e) => write!(f, "the database refused: {e}"),
            Error::Value(e) => write!(f, "a value could not be converted: {e}"),
            Error::Invalid(e) => write!(f, "not accepted: {e}"),
            Error::NotFound(e) => write!(f, "not found: {e}"),
            Error::Provider(e) => write!(f, "a provider failed: {e}"),
        }
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Error::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<coqui_db::Error> for Error {
    fn from(e: coqui_db::Error) -> Error {
        Error::Database(e)
    }
}

impl From<areyto_api::guatiao::ValueError> for Error {
    fn from(e: areyto_api::guatiao::ValueError) -> Error {
        Error::Value(e.to_string())
    }
}

impl From<areyto_api::guatiao::MapError> for Error {
    fn from(e: areyto_api::guatiao::MapError) -> Error {
        Error::Value(format!("{e:?}"))
    }
}

/// The store's result type.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// The store's limits.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Settings {
    /// The deepest zoom the map's clusters are computed for: the grid has `2^zoom` cells a side.
    /// [`Settings::DEEPEST`] at most, whatever is set.
    #[map(default = Settings::MAX_ZOOM)]
    pub max_zoom: u8,
    /// The most buckets one histogram answers; a finer unit over a longer span is refused.
    #[map(default = Settings::MAX_BUCKETS)]
    pub max_buckets: u32,
    /// How many days the log of plays ([`state::Play`]) is kept; 0 keeps none.
    #[map(default = Settings::PLAYS_DAYS)]
    pub keep_plays_days: u32,
}

impl Settings {
    /// The default [`max_zoom`](Settings::max_zoom): cells of about 40 m at the equator.
    pub const MAX_ZOOM: u8 = 20;
    /// The deepest zoom a grid is counted at: cells of about 4 cm.
    pub const DEEPEST: u8 = 30;
    /// The default [`max_buckets`](Settings::max_buckets): over 27 years of days.
    pub const MAX_BUCKETS: u32 = 10_000;
    /// The default [`keep_plays_days`](Settings::keep_plays_days): a year.
    pub const PLAYS_DAYS: u32 = 365;
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            max_zoom: Settings::MAX_ZOOM,
            max_buckets: Settings::MAX_BUCKETS,
            keep_plays_days: Settings::PLAYS_DAYS,
        }
    }
}
