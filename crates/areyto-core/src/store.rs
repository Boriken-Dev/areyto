//! The store every part of the core reads and writes through.

pub mod sqlite;

use areyto_api::facets::{FacetDef, FacetValue};
use areyto_api::guatiao::Value;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record};
use areyto_api::place::PlaceValue;

use crate::Result;
use crate::collections::Collection;
use crate::entities::Graph;
use crate::jobs::Job;
use crate::model::Item;
use crate::pair::MetaLink;
use crate::places::{Cluster, Line};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::Query;
use crate::state::UserState;
use crate::times::Bucket;

/// What a query answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryResult {
    /// The items, by id, in id order.
    pub ids: Vec<String>,
    /// How many of them have each facet value, for the filters.
    pub counts: Vec<FacetCount>,
    /// The views the items can fill ([`crate::views`]).
    pub views: Vec<String>,
}

/// How many items of a result have one facet value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetCount {
    /// The facet.
    pub facet: String,
    /// The value, as text.
    pub value: String,
    /// How many items.
    pub count: u64,
}

/// A source's entry as the last scan saw it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryRow {
    /// The source's id.
    pub source: String,
    /// The entry's key.
    pub key: String,
    /// Its stamp when it was scanned.
    pub stamp: String,
    /// Its item; absent when no type recognised it.
    pub item: Option<String>,
    /// When it was found gone (Unix seconds).
    pub gone: Option<i64>,
}

/// Items, their facet values in layers, entities, relations, times, places and collections.
///
/// A layer is everything one source said about one item: writing it again replaces it, and leaves every other
/// source's alone. A person's rejection of a value hides it whoever wrote it, and survives their reruns.
pub trait Store: Send {
    /// Adds or replaces an item.
    fn put_item(&mut self, item: &Item) -> Result<()>;

    /// The item `id`.
    fn item(&self, id: &str) -> Result<Option<Item>>;

    /// Files the facets a type declares, answering a notice for each id it means differently from a type before it;
    /// that facet is filed as `<type>.<id>`.
    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>>;

    /// The facet filed as `id`.
    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>>;

    /// Replaces what `source` said about `item`: its facet values, relations, times and places. Entities are shared
    /// across items and replaced by id. Every value's source is `source`.
    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()>;

    /// Replaces the parts `layer` reported of `parent` with `parts`: each is stored as an item with its own values
    /// written as `layer`'s; a part `layer` no longer reports is removed with all that was said about it. Answers the
    /// ids of the parts new to the store or whose selector changed.
    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>>;

    /// The parts of `item`, in order: by their first position, then where their selector starts, then by key.
    fn parts(&self, item: &str) -> Result<Vec<Item>>;

    /// Removes an item, all that was said about it, its jobs and its parts.
    fn remove_item(&mut self, id: &str) -> Result<()>;

    /// A person (`source`, `person:<id>`) says `item`'s `facet` is not `value`.
    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()>;

    /// The item's facet values that stand: every layer's, less those a person rejected.
    fn values(&self, item: &str) -> Result<Vec<FacetValue>>;

    /// The items a query matches, with their facet counts and the views they fill.
    fn query(&self, query: &Query) -> Result<QueryResult>;

    /// The places of a query's items, counted per cell of the grid at `zoom`.
    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>>;

    /// The lines between hosts the query's items placed, weighted by the bytes their `talked_to` relations carry
    /// ([`crate::places::lines`]).
    fn lines(&self, query: &Query) -> Result<Vec<Line>>;

    /// An item's places, every layer's, in the order written.
    fn places(&self, item: &str) -> Result<Vec<PlaceValue>>;

    /// The query's items counted per `unit` of time ([`crate::times::unit`]), for times of `reason` or of any.
    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>>;

    /// The entities and relations of a query's items.
    fn graph(&self, query: &Query) -> Result<Graph>;

    /// Adds or replaces a collection.
    fn put_collection(&mut self, collection: &Collection) -> Result<()>;

    /// The collection `id`.
    fn collection(&self, id: &str) -> Result<Option<Collection>>;

    /// Sets a manual collection's members, in order.
    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()>;

    /// A collection's items: a smart one's query answers, a manual one's members (in their order when ordered).
    fn collection_items(&self, id: &str) -> Result<Vec<String>>;

    /// The entries of `source` the last scan saw, gone ones included.
    fn entries(&self, source: &str) -> Result<Vec<EntryRow>>;

    /// Adds or replaces an entry.
    fn put_entry(&mut self, entry: &EntryRow) -> Result<()>;

    /// Keeps the record a layer (`metadata:<id>`, `person:<id>`) holds for `item`, replacing it.
    fn put_record(&mut self, item: &str, layer: &str, record: &Record) -> Result<()>;

    /// Every layer's record for `item`, by layer.
    fn records(&self, item: &str) -> Result<Vec<(String, Record)>>;

    /// Adds or replaces the link of an item to a provider's candidate; an item keeps one link per provider.
    fn put_link(&mut self, link: &MetaLink) -> Result<()>;

    /// The item's links, by provider.
    fn links(&self, item: &str) -> Result<Vec<MetaLink>>;

    /// Marks, or clears, `item`'s layer `source` as stale: written by a model since replaced. Writing the layer
    /// clears it.
    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()>;

    /// The item's stale layers.
    fn stale(&self, item: &str) -> Result<Vec<String>>;

    /// Stores a job: a new one when its id is 0. Answers its id.
    fn put_job(&mut self, job: &Job) -> Result<i64>;

    /// The jobs in `state`, or all, highest priority first, then oldest.
    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>>;

    /// Items with the same content hash, each group's ids in order, groups in order.
    fn duplicates(&self) -> Result<Vec<Vec<String>>>;

    /// Adds or replaces a playlist.
    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()>;

    /// The playlist `id`.
    fn playlist(&self, id: &str) -> Result<Option<Playlist>>;

    /// Adds or replaces a person's state of an item.
    fn put_user_state(&mut self, state: &UserState) -> Result<()>;

    /// `person`'s state of `item`.
    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>>;

    /// Appends a line to the audit of what left through a play target. Lines outlive their item.
    fn put_audit(&mut self, line: &AuditLine) -> Result<()>;

    /// The audit, oldest first: every line, or those about `item`.
    fn audit(&self, item: Option<&str>) -> Result<Vec<AuditLine>>;

    /// Keeps a setting: a library, a source's settings, a profile; one `value` per `family` and `id`,
    /// replacing the one before.
    fn put_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<()>;

    /// One setting, if kept.
    fn setting(&self, family: &str, id: &str) -> Result<Option<Value>>;

    /// Every setting of `family`, by id.
    fn settings(&self, family: &str) -> Result<Vec<(String, Value)>>;

    /// Removes a setting; whether there was one.
    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool>;
}
