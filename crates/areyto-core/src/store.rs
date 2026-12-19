//! The store every part of the core reads and writes through.

mod postgres;
pub mod sql;
pub mod sqlite;
mod tables;

pub use coqui_db::Dialect;
/// A location with its password hidden, for logs and messages.
pub use coqui_db::location::redact;
/// What a listener hears ([`sql::SqlStore::listen`]): coqui-db's `Event`, `Listener` and `Notification`.
pub use coqui_db::{Event as Heard, Listener, Notification};

/// The channel [`sql::SqlStore::put_event`] announces each event's id on, on PostgreSQL. A channel belongs to the
/// whole database, not to a schema.
pub const EVENTS_CHANNEL: &str = "areyto_events";

use core::time::Duration;

use areyto_api::facets::{FacetDef, FacetValue};
use areyto_api::guatiao::{FromValue, Schema, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record};
use areyto_api::place::PlaceValue;

use crate::Result;
use crate::collections::Collection;
use crate::entities::Graph;
use crate::jobs::Job;
use crate::model::Item;
use crate::nodes::Node;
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
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct FacetCount {
    /// The facet.
    pub facet: String,
    /// The value, as text.
    pub value: String,
    /// How many items.
    pub count: u64,
}

/// A source's entry as the last scan saw it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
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

/// One of the records a server keeps of its people (keys, accounts, grants): a Guatiao value under a key, among the
/// records of its kind ([`sql::SqlStore::access_records`]). The core never reads the value.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessRecord {
    /// What identifies it among its kind's records.
    pub key: String,
    /// The record.
    pub record: Value,
}

/// Every record of one kind, at the revision they are at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccessRecords {
    /// The kind.
    pub kind: String,
    /// How many changes the kind has seen: 0 for one never written; it grows with every change and never goes back.
    pub revision: u64,
    /// The records, by key.
    pub records: Vec<AccessRecord>,
}

/// A change [`sql::SqlStore::update_access`] makes to a kind it read.
#[derive(Debug, Clone, PartialEq)]
pub enum AccessChange {
    /// Keeps `record` under `key`, replacing the one there.
    Put {
        /// The kind.
        kind: String,
        /// The key.
        key: String,
        /// The record.
        record: Value,
    },
    /// Forgets the record under `key`, if there is one.
    Remove {
        /// The kind.
        kind: String,
        /// The key.
        key: String,
    },
}

/// An event kept for the processes sharing a catalog ([`sql::SqlStore::put_event`]).
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    /// Its id, from the database: later events have larger ids, though one may commit before a smaller one.
    pub id: i64,
    /// Who hears it, as the writer encoded it.
    pub audience: String,
    /// The event, as the value it was written as.
    pub event: Value,
    /// When it was kept, the database's clock in ms since the Unix epoch.
    pub at: i64,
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

    /// The job `id`, when there is one.
    fn job(&self, id: i64) -> Result<Option<Job>>;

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

    /// Keeps a setting only when none is kept under `family` and `id`; whether this one was. Of several connections
    /// adding one at once, exactly one wins.
    fn add_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<bool>;

    /// Removes a setting; whether there was one.
    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool>;

    /// Records `node`, with `seen` set to now; the last record of an id wins.
    fn put_node(&mut self, node: &Node) -> Result<()>;

    /// Every node recorded, by id.
    fn nodes(&self) -> Result<Vec<Node>>;

    /// Claims up to `limit` queued jobs for `node`, highest priority first, then oldest: each one
    /// whose needs `node` meets and none of whose `requires` is queued or running for its item;
    /// idle-priority jobs only when `idle`. A claimed job is `running`, held by `node` until now
    /// plus `lease`, its `attempts` counted. First, every claim that lapsed returns its job to the
    /// queue. Times are the database's clock. No two claims, on any connections to the catalog, take one job.
    fn claim(&mut self, node: &Node, lease: Duration, limit: usize, idle: bool)
    -> Result<Vec<Job>>;

    /// Extends `node`'s claim on job `id` to now plus `lease`; `false` when it no longer holds it.
    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool>;

    /// Stores the outcome of job `job.id` when `node` still holds it, its claim ended; `false`, and
    /// nothing written, when another node claimed it since.
    fn finish(&mut self, job: &Job, node: &str) -> Result<bool>;

    /// Holds lease `name` for `holder` until now plus `ttl`: renewed when `holder` holds it, taken
    /// when it is free or lapsed and `take`. Whether `holder` holds it now.
    fn hold_lease(&mut self, name: &str, holder: &str, ttl: Duration, take: bool) -> Result<bool>;

    /// Lets lease `name` go when `holder` holds it.
    fn release_lease(&mut self, name: &str, holder: &str) -> Result<()>;

    /// Who holds lease `name`, until it lapses.
    fn lease_holder(&self, name: &str) -> Result<Option<String>>;
}
