//! The store every part of the core reads and writes through.

pub mod db;
mod joined;
mod layers;
mod own;
pub(crate) use own::facets_given;
mod queue;
mod tables;

/// The version of the catalog's records this build writes, which opening brings an older catalog up to.
pub const CATALOG_VERSION: i64 = tables::VERSION;
mod upgrade;
mod visible;

/// What [`db::DbStore::leases`] works with: coqui-db's leases, the lease each gives and a write of records.
pub use coqui_db::Lease;
/// Where a catalog is: coqui-db's location, made by `Location::file` or `Location::memory` or read from text.
pub use coqui_db::Location;
pub use coqui_db::records::{Leases, RecordTx};
/// What a listener hears ([`db::DbStore::listen`]): coqui-db's `Event`, `Listener` and `Notification`.
pub use coqui_db::{Event as Heard, Listener, Notification};

/// The channel [`db::DbStore::put_event`] announces each event's id on, where the database listens. A channel belongs to the
/// whole database, not to a schema.
pub const EVENTS_CHANNEL: &str = "areyto_events";

use alloc::collections::BTreeMap;
use core::time::Duration;

use areyto_api::facets::{FacetDef, FacetValue};
use areyto_api::guatiao::{FromValue, Schema, Timestamp, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record, RecordDecl};
use areyto_api::place::PlaceValue;

use crate::Result;
use crate::collections::Collection;
use crate::entities::Graph;
use crate::jobs::Job;
use crate::model::{Item, Visibility};
use crate::nodes::{Needs, Node};
use crate::pair::MetaLink;
use crate::places::{Cluster, Line};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::Query;
use crate::scan::Readers;
use crate::state::{Place, Play, UserState};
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
    /// When it was found gone, or read by no type any more though it has an item (Unix seconds).
    pub gone: Option<i64>,
}

/// What one layer states about an item, written whole, in one transaction, by [`Store::write_record`]: what it
/// wrote before goes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayerWrite {
    /// The layer's record, for a layer that has one (a content type's facts, a metadata provider's, a person's
    /// edits): its fields, ids, people, positions, artwork, children and own rows. Its times, places and parts are not
    /// read here: they are the [`layer`](LayerWrite::layer)'s and the [`parts`](LayerWrite::parts)'.
    pub record: Option<Record>,
    /// Its facet values, entities, relations, times, places and the rows of its own tables.
    pub layer: Enrichment,
    /// The parts it reports, each checked and made an item ([`crate::parts::prepare`]); `None` leaves its parts as
    /// they are.
    pub parts: Option<Vec<(Item, Enrichment)>>,
}

/// One of the providers' own tables the catalog keeps ([`Store::declare_records`]): what the provider declared, and
/// the table it is kept in.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct RecordTable {
    /// Its record schema's name: `areyto:<layer>/<record>`.
    pub name: String,
    /// The layer whose rows it keeps: `type:<id>`, `metadata:<id>`, `enricher:<id>`.
    pub layer: String,
    /// The record's name among the provider's.
    pub record: String,
    /// The table's name in the database.
    pub table: String,
    /// What to show.
    #[map(default)]
    pub title: String,
    /// The schema of a row, as declared.
    pub schema: Value,
    /// The fields that, with the item, key a row.
    #[map(default)]
    pub key: Vec<String>,
    /// The fields indexed together.
    #[map(default)]
    pub indexes: Vec<Vec<String>>,
    /// The provider's version of the declaration the table was made for.
    pub declared: i64,
    /// The record schema's version in the database: raised by each change to the table.
    pub version: i64,
    /// How many times the table was made again, its rows recomputed: 1 for the first.
    pub generation: i64,
    /// The columns the table has, as a digest: what a declaration is compared by.
    pub shape: String,
    /// Whether it was dropped: its rows are gone, and the table goes when the catalog is next opened.
    #[map(default)]
    pub dropped: bool,
}

/// What [`Store::declare_records`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declared {
    /// What a provider should hear: a table kept read-only, a field refused.
    pub notices: Vec<Notice>,
    /// The items whose say in the layer is to be recomputed: those whose rows a table made again dropped, those whose
    /// rows lack the columns just added, and, for a table the catalog did not have, those the layer holds a record of
    /// or finished a job for, and every item of a `type:` layer's content type or linked to a `metadata:` layer's
    /// provider.
    pub rebuilt: Vec<String>,
}

/// An event kept for the processes sharing a catalog ([`db::DbStore::put_event`]).
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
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
///
/// What is gathered for people takes a [`Query`], which answers only what is in view unless it asks otherwise
/// ([`crate::query`]); a method that takes none sees every item, for the catalog's own work (scans, jobs, pairing,
/// pictures).
pub trait Store: Send {
    /// Adds or replaces an item. A new item takes the [`visibility`](Item::visibility) it is given; an item kept
    /// already keeps its own, whatever is given. What keeps it out of view is worked out here.
    fn put_item(&mut self, item: &Item) -> Result<()>;

    /// The items of `ids` the store has, in that order, in one read: a page's.
    fn items(&self, ids: &[String]) -> Result<Vec<Item>>;

    /// The standing facet values of each item of `ids`, by item, in one read; an item with none is not a key.
    fn values_of(&self, ids: &[String]) -> Result<BTreeMap<String, Vec<FacetValue>>>;

    /// `person`'s states of the items of `ids` they have one of, by item, in one read.
    fn user_states(&self, person: &str, ids: &[String]) -> Result<BTreeMap<String, UserState>>;

    /// What [`query`](Store::query) answers, its ids in the order `sort` names ([`crate::query::sort`]): by id, or
    /// what the query's person played latest first. An unknown order is [`Error::Invalid`](crate::Error::Invalid).
    /// Without `counts` the facet counts, the dearest part of a large result, are not worked out and come empty.
    fn query_sorted(&self, query: &Query, sort: &str, counts: bool) -> Result<QueryResult>;

    /// The item `id`, in view or not.
    fn item(&self, id: &str) -> Result<Option<Item>>;

    /// Sets the visibility of each of `items` in one write, all or none, and works out again what keeps each and
    /// everything under it out of view. [`Error::NotFound`](crate::Error::NotFound) names the first item the catalog
    /// has not got, nothing set.
    fn set_visibility(&mut self, items: &[String], visibility: &Visibility) -> Result<()>;

    /// The items whose visibility is `temporary` with an end at `now` or before, by id.
    fn temporary_ended(&self, now: Timestamp) -> Result<Vec<Item>>;

    /// Those of `ids` that `within` answers, in the order given: a query's narrowing of a list kept elsewhere (a
    /// manual collection's, a playlist's, a container's members).
    fn seen(&self, within: &Query, ids: &[String]) -> Result<Vec<String>>;

    /// Files the facets a type declares, answering a notice for each id it means differently from a type before it;
    /// that facet is filed as `<type>.<id>`.
    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>>;

    /// The facet filed as `id`.
    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>>;

    /// Replaces what `source` said about `item`: its facet values, relations, times, places and own rows. Entities are
    /// shared across items and replaced by id. Every value's source is `source`. It is
    /// [`write_record`](Store::write_record) with no record and no parts: the layer's record goes, its parts stay.
    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()>;

    /// Replaces everything `layer` says about `item` in one transaction: its record, its values, its own rows and,
    /// when given, its parts. A record's scalar fields are kept as facet values of the layer, in order, and every other
    /// field, id, person, position, artwork and child in a table of its own; a field of an own row marked as a facet's
    /// value is kept as that facet's value only. Rows of an own table the layer has not declared, or keeps read-only,
    /// are not written: each is a notice. Answers the ids of the parts new to the store or whose selector changed, and
    /// the notices.
    fn write_record(
        &mut self,
        item: &str,
        layer: &str,
        write: &LayerWrite,
    ) -> Result<(Vec<String>, Vec<Notice>)>;

    /// Declares `layer`'s own tables, as its provider's `describe` lists them, and brings each to its declaration:
    /// a new one made; the same columns kept; columns that may be empty and indexes added; any other change made again
    /// empty, when the provider's version is not below the one the table was made for. What a table new to the
    /// catalog, a column added or a table made again leaves without its rows or columns is to be recomputed
    /// ([`Declared::rebuilt`]); an index added recomputes nothing. A provider of a lower version writes into the
    /// table as it is, or reads it only, with a notice, when its rows no longer fit. Tables the call leaves out are
    /// kept.
    fn declare_records(&mut self, layer: &str, decls: &[RecordDecl]) -> Result<Declared>;

    /// The providers' own tables the catalog keeps, by name, dropped ones included.
    fn record_tables(&self) -> Result<Vec<RecordTable>>;

    /// Drops `layer`'s own table `record`: its rows and every facet value they hold, at once; the table itself goes when
    /// the catalog is next opened. Whether there was one.
    fn drop_records(&mut self, layer: &str, record: &str) -> Result<bool>;

    /// Replaces the parts `layer` reported of `parent` with `parts`: each is stored as an item with its own values
    /// written as `layer`'s; a part `layer` no longer reports is removed with all that was said about it. Answers the
    /// ids of the parts new to the store or whose selector changed.
    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>>;

    /// The parts of `item`, in view or not, in order: by their first position, then where their selector starts,
    /// then by key.
    fn parts(&self, item: &str) -> Result<Vec<Item>>;

    /// Every item whose parent is `item`, in view or not: a container's members and a whole's parts, ordered as
    /// [`Store::parts`] is. What a person is shown of them is [`crate::query::members`].
    fn members(&self, item: &str) -> Result<Vec<Item>>;

    /// Removes an item, all that was said about it, its jobs and its parts.
    fn remove_item(&mut self, id: &str) -> Result<()>;

    /// Removes each of `ids` as [`Store::remove_item`] does, in one transaction: an id not there is passed over.
    /// Keep a call to a few hundred: a whole library is removed batch by batch.
    fn remove_items(&mut self, ids: &[String]) -> Result<()>;

    /// The containers a scan of `library` made that hold no item, by id: not a file's, nor a part.
    fn empty_groups(&self, library: &str) -> Result<Vec<String>>;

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

    /// A collection's items that `within` answers too: of a smart one, what its query and `within` answer together
    /// ([`Query::and`]); of a manual one, its members (in their order when ordered).
    fn collection_items(&self, id: &str, within: &Query) -> Result<Vec<String>>;

    /// The entries of `source` the last scan saw, gone ones included.
    fn entries(&self, source: &str) -> Result<Vec<EntryRow>>;

    /// The entry `key` of `source` as the last scan saw it, gone or not.
    fn entry(&self, source: &str, key: &str) -> Result<Option<EntryRow>>;

    /// The entries of `source` directly in `folder` (`""`: at its top) that are not gone, by key, in one read: the
    /// names beside an entry, as the last scan saw them.
    fn entries_in(&self, source: &str, folder: &str) -> Result<Vec<EntryRow>>;

    /// Adds or replaces an entry.
    fn put_entry(&mut self, entry: &EntryRow) -> Result<()>;

    /// Removes `source`'s entries, and what a scan read them with; how many entries.
    fn remove_entries(&mut self, source: &str) -> Result<usize>;

    /// The reader versions `source`'s entries were last read with.
    fn readers(&self, source: &str) -> Result<Readers>;

    /// Records `source`'s entries read with `readers`: each version raised, never lowered.
    fn raise_readers(&mut self, source: &str, readers: &Readers) -> Result<()>;

    /// The record `layer` holds for `item`, as its tables keep it: fields (scalars from the layer's facet values),
    /// ids, people, positions, artwork, children and own rows; its times and places as the layer's, and its parts as
    /// the part items the layer made. `None` when the layer holds no record.
    fn record(&self, item: &str, layer: &str) -> Result<Option<Record>>;

    /// Every layer's record for `item`, as [`record`](Store::record) reads each, by layer.
    fn records(&self, item: &str) -> Result<Vec<(String, Record)>>;

    /// Every field of every layer's record for `item`: layer, field and value, by layer, then in the record's order.
    fn layer_fields(&self, item: &str) -> Result<Vec<(String, String, Value)>>;

    /// Adds or replaces the link of an item to a provider's candidate; an item keeps one link per provider.
    fn put_link(&mut self, link: &MetaLink) -> Result<()>;

    /// The item's links, by provider.
    fn links(&self, item: &str) -> Result<Vec<MetaLink>>;

    /// Marks, or clears, `item`'s layer `source` as stale: written by a model since replaced. Writing the layer
    /// clears it.
    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()>;

    /// The item's stale layers.
    fn stale(&self, item: &str) -> Result<Vec<String>>;

    /// Stores a job: a new one when its id is 0. Answers its id. A job queued or waiting is stored `waiting` while a
    /// task it `requires` has a job of its item queued, running or waiting, else `queued`; the item's jobs that require
    /// its task wait while it is one of those, and are queued again once none is, in the same write.
    fn put_job(&mut self, job: &Job) -> Result<i64>;

    /// Stores each of `jobs` as [`put_job`](Self::put_job) does, in one write.
    fn put_jobs(&mut self, jobs: &[Job]) -> Result<()>;

    /// The jobs in `state`, or all, highest priority first, then oldest.
    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>>;

    /// The first `most` jobs in `state`, in the order of [`jobs`](Self::jobs).
    fn first_jobs(&self, state: &str, most: usize) -> Result<Vec<Job>>;

    /// The job `id`, when there is one.
    fn job(&self, id: i64) -> Result<Option<Job>>;

    /// How many jobs are in `state`, none of them read.
    fn job_count(&self, state: &str) -> Result<u64>;

    /// What the jobs in `state` need, each once, in no promised order; idle-priority jobs only when `idle`. Read by the
    /// queue's index, one step per distinct need, not per job.
    fn job_needs(&self, state: &str, idle: bool) -> Result<Vec<Needs>>;

    /// The jobs in `state` that need exactly what `needs` asks (its devices as a set), highest priority first, then
    /// oldest; idle-priority jobs only when `idle`.
    fn jobs_needing(&self, state: &str, needs: &Needs, idle: bool) -> Result<Vec<Job>>;

    /// Items `within` answers with the same content hash, each group's ids in order, groups in order.
    fn duplicates(&self, within: &Query) -> Result<Vec<Vec<String>>>;

    /// Adds or replaces a playlist.
    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()>;

    /// The playlist `id`.
    fn playlist(&self, id: &str) -> Result<Option<Playlist>>;

    /// Adds or replaces a person's state of an item: hiding it, or showing it again, works out what is out of their
    /// view under it.
    fn put_user_state(&mut self, state: &UserState) -> Result<()>;

    /// Sets whether `person` hid `item`, in one write that changes nothing else of their state (an empty one when
    /// they had none), and works out what is out of their view under it; answers the state as kept.
    fn set_hidden(&mut self, person: &str, item: &str, hidden: bool) -> Result<UserState>;

    /// Keeps where `person` is in `item`, heard of `at`, played on `target` (a play target's id; none for the
    /// person's own player), in one write that changes nothing else of their state (an empty one when they had none):
    /// a write of another connection is never undone by it. The same write keeps their log: their sitting with the
    /// item goes on when it was heard of no more than [`SITTING`](crate::state::SITTING) before and on the same
    /// target, else another begins; none is kept when [`Settings::keep_plays_days`](crate::Settings) is 0. Answers
    /// the state as kept.
    fn set_place(
        &mut self,
        person: &str,
        item: &str,
        place: Place,
        at: Timestamp,
        target: Option<&str>,
    ) -> Result<UserState>;

    /// How many sittings `person`'s log holds, and up to `limit` of them from the `offset`th, the latest heard of
    /// first.
    fn plays(&self, person: &str, offset: usize, limit: usize) -> Result<(usize, Vec<Play>)>;

    /// Removes sitting `id` of `person`'s log; `false` when their log has none of that number.
    fn remove_play(&mut self, person: &str, id: i64) -> Result<bool>;

    /// Removes `person`'s whole log.
    fn remove_plays(&mut self, person: &str) -> Result<()>;

    /// Removes the sittings last heard of more than [`Settings::keep_plays_days`](crate::Settings) days before `now`,
    /// all of them when it is 0; how many.
    fn prune_plays(&mut self, now: Timestamp) -> Result<u64>;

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

    /// Claims up to `limit` jobs for `node`, highest priority first, then oldest: queued ones, and running ones whose
    /// claim lapsed or that have none, whose needs `node` meets and whose `not_before` has passed; idle-priority jobs
    /// only when `idle`. A waiting job is never claimed (none of a queued job's `requires` is queued, running or
    /// waiting for its item). A claimed job is `running`, held by `node` until now plus `lease`, its `attempts`
    /// counted (a lapsed run counts too). A job whose claim lapsed stays `running` until a node that may take it
    /// claims it. Times are the database's clock. No two claims, on any connections to the catalog, take one job.
    fn claim(&mut self, node: &Node, lease: Duration, limit: usize, idle: bool)
    -> Result<Vec<Job>>;

    /// Extends `node`'s claim on job `id` to now plus `lease`, a claim that lapsed and that nobody took included;
    /// `false` when another node holds it, or it is no longer running.
    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool>;

    /// Stores the outcome of job `job.id` when `node` still holds it running (a claim that lapsed and that nobody took
    /// included), its claim ended: an ended job keeps `node`, one queued again is let go. The jobs of its item that
    /// waited for it and wait for nothing more are queued in the same write. `false`, and nothing written, when another
    /// node claimed it since or it is no longer running.
    fn finish(&mut self, job: &Job, node: &str) -> Result<bool>;
}
