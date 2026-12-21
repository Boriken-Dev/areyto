//! The catalog's models kept as typed columns through coqui-db's records: each table's columns are its model's
//! fields, read from the model's Guatiao schema, a nested field one column in the wire encoding. A catalog that kept
//! these models whole, as wire blobs, has each such table copied into its columns once, when it is opened; a row
//! that does not decode refuses the upgrade, naming the table and the field, and leaves the catalog as it was.
//!
//! The query and the SQL left beside it read some of these tables by name: [`column`] names each column read whose
//! name records make, and a test checks every name against the tables' descriptions.

use areyto_api::facets::{Entity, FacetDef, FacetValue, Relation};
use areyto_api::guatiao::{
    Bytes, FromValue, FromWalk, Map, MapError, Schema, ToValue, TryAsRef, Value,
};
use areyto_api::models::{ArtRef, Person};
use areyto_api::place::PlaceValue;
use areyto_api::shape::Position;
use areyto_api::time::TimeValue;
use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

use coqui_db::records::{
    Bounds, ColumnKind, Filter, Query, RecordSchema, Step, Table, TextSearch, Words,
};

use crate::collections::Collection;
use crate::jobs::Job;
use crate::model::Item;
use crate::nodes::Node;
use crate::pair::MetaLink;
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::state::UserState;
use crate::store::{EntryRow, RecordTable};
use crate::{Result, wire};

/// The name the record tables' version is kept under, beside the SQL schema's `catalog_version`.
const NAME: &str = "areyto-catalog";

/// The record tables' version: 1 is the first layout in columns; 2 adds items, entities, relations, places, links,
/// people's state, stale marks, collections' members, leases, facet values, times and jobs, and keeps the audit's
/// time as whole Unix seconds and the nanoseconds after them where version 1 kept Unix seconds in a double; 3 keeps
/// providers' records in columns (record layers, their fields, external ids, people, positions, artwork, children and
/// the registry of providers' own tables), and gives a facet value its place in a record; 4 keeps a text value's
/// words in a text index, and the values by text and the places by their box in indexes the tables declare.
const VERSION: i64 = 4;

/// The names the query's SQL reads that records make of a nested field: `<field>_<field of it>`.
pub(crate) mod column {
    /// An item's temporality, of its shape.
    pub(crate) const TEMPORALITY: &str = "shape_temporality";
    /// An item's structure, of its shape.
    pub(crate) const STRUCTURE: &str = "shape_structure";
    /// The layer that cut a part out of its parent; empty for an item that is no part.
    pub(crate) const PART_LAYER: &str = "part_of_layer";
    /// Why a place is said of an item.
    pub(crate) const PLACE_REASON: &str = "place_reason";
    /// What a relation is.
    pub(crate) const RELATION_KIND: &str = "relation_kind";
    /// A facet value's facet.
    pub(crate) const FACET: &str = "value_facet";
    /// The layer that wrote a facet value, or the person who rejected it.
    pub(crate) const VALUE_SOURCE: &str = "value_source";
    /// When a time starts, or the instant: whole Unix seconds, floored.
    pub(crate) const TIME_START: &str = "time_start";
    /// When a span ends, as [`TIME_START`]; empty for an instant.
    pub(crate) const TIME_END: &str = "time_end";
    /// Why a time is said of an item.
    pub(crate) const TIME_REASON: &str = "time_reason";
    /// The layer that wrote a time.
    pub(crate) const TIME_SOURCE: &str = "time_source";
    /// A text value's words, which the text index keeps.
    pub(crate) const WORDS: &str = "words";
}

/// `text` as both sides of a text search compare it: canonically decomposed, its non-spacing marks dropped, then
/// lower-cased, so neither an accent (composed or not) nor case tells two words apart (`İstanbul` is `istanbul`).
pub(crate) fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| c.general_category() != GeneralCategory::NonspacingMark)
        .collect::<String>()
        .to_lowercase()
}

/// `text`'s words as the text index keeps and finds them: runs of letters and digits of its [`fold`], joined by a
/// space.
pub(crate) fn words(text: &str) -> String {
    Words::split(&fold(text)).collect::<Vec<_>>().join(" ")
}

/// A facet value one layer of an item states, or a person's rejection of a value, with what the query finds it by:
/// keyed by a number the database assigns, in the order written.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct ValueRow {
    /// The item the value is about.
    pub item: String,
    /// The value as text: what `=`, `in`, `under` and the counts compare.
    pub text: String,
    /// The value as a number, when it is one.
    pub num: Option<f64>,
    /// Whether this row rejects every value of the item with its facet and text, rather than stating one.
    pub rejected: bool,
    /// The value, a column per field; its source is the layer's, or the rejecting person's.
    pub value: FacetValue,
    /// For a value of a record's field, its place: 0 for a field of one value, the element's index for a list;
    /// empty for a value stated on its own.
    pub position: Option<i64>,
    /// For a field of a row of the layer's own table, that table's record name.
    pub own: Option<String>,
    /// For a text value a layer wrote, its [`words`]: what the text term finds; empty for a number or a rejection.
    pub words: Option<String>,
}

/// That one layer of an item holds a record: what [`Store::record`](crate::store::Store::record) finds, an empty
/// record included.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct RecordLayer {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
}

/// A field of a layer's record, at its place among the record's fields: its value is kept here when it is not text,
/// a number or a bool (or a list of them, not empty), else as facet values.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct FieldRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Its place among the record's fields, from 0.
    pub position: i64,
    /// The field.
    pub field: String,
    /// Whether its facet values are a list's elements rather than one value.
    #[map(default)]
    pub list: bool,
    /// Its value, when it is not kept as facet values.
    pub value: Option<Value>,
}

/// One of a record's ids in another catalog, found by catalog and id.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct IdRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Its place among the record's ids, from 0.
    pub position: i64,
    /// The catalog: `imdb`, `tmdb`, `isbn`.
    pub catalog: String,
    /// The id, as text: a number or a bool as written.
    pub id: String,
    /// The id as given, when it is not text.
    pub value: Option<Value>,
}

/// A person a record names, at their place in it.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct PersonRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Their place among the record's people, from 0.
    pub position: i64,
    /// The person, a column per field.
    pub person: Person,
}

/// Where a record places its item in a set, at its place among them.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct PositionRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Its place among the record's positions, from 0.
    pub position: i64,
    /// The position, a column per field.
    pub at: Position,
}

/// Artwork a record names, at its place among them.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct ArtRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Its place among the record's artwork, from 0.
    pub position: i64,
    /// The artwork, a column per field.
    pub art: ArtRef,
}

/// A record of one of the item's parts, as a record carries it, at its place among them.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct ChildRow {
    /// The item.
    pub item: String,
    /// The layer.
    pub layer: String,
    /// Its place among the record's children, from 0.
    pub position: i64,
    /// The child record.
    pub child: Map,
}

/// A time one layer of an item states: keyed by a number the database assigns, in the order written.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct TimeRow {
    /// The item the layer is about.
    pub item: String,
    /// The time, a column per field; its source is the layer's.
    pub time: TimeValue,
}

/// A relation one layer of an item states, in the order written: keyed by a number the database assigns.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct RelationRow {
    /// The item the layer is about.
    pub item: String,
    /// The layer's source.
    pub source: String,
    /// The relation, a column per field.
    pub relation: Relation,
}

/// A place one layer of an item states, with the box around it, in the order written: keyed by a number the database
/// assigns. The table's bounds index finds it by its box.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct PlaceRow {
    /// The item the layer is about.
    pub item: String,
    /// The layer's source.
    pub source: String,
    /// Southmost latitude.
    pub min_lat: f64,
    /// Northmost latitude.
    pub max_lat: f64,
    /// Westmost longitude.
    pub min_lon: f64,
    /// Eastmost longitude.
    pub max_lon: f64,
    /// The place, a column per field.
    pub place: PlaceValue,
}

/// A layer of an item to write again.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct StaleRow {
    /// The item.
    pub item: String,
    /// The layer's source.
    pub source: String,
}

/// An item of a hand-picked collection, at its place in it.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct Member {
    /// The collection.
    pub collection: String,
    /// Its place, from 0.
    pub position: i64,
    /// The item.
    pub item: String,
}

/// Who holds a named lease, and until when.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct LeaseRow {
    /// The lease.
    pub name: String,
    /// Its holder; empty while none holds it.
    pub holder: String,
    /// When it lapses, in milliseconds since the Unix epoch by the database's clock.
    pub until: i64,
}

/// One setting, by family and id: a server's record, whose shape the core never reads.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct Setting {
    /// The family: libraries, a source's settings, profiles.
    pub family: String,
    /// The id within the family.
    pub id: String,
    /// The setting; null when the value written was null.
    #[map(default)]
    pub value: Value,
}

/// One of a server's records of its people, by kind and key.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct AccessRow {
    /// The kind: keys, accounts, grants.
    pub kind: String,
    /// What identifies it among its kind's records.
    pub key: String,
    /// The record; null when the value written was null.
    #[map(default)]
    pub record: Value,
}

/// How many changes a kind of people's records has seen.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct AccessRevision {
    /// The kind.
    pub kind: String,
    /// Its revision: 0 before its first change.
    pub revision: i64,
}

/// The tables kept as records, each declared once when the store opens.
#[derive(Debug, Clone)]
pub(crate) struct Tables {
    pub nodes: Table<Node>,
    pub playlists: Table<Playlist>,
    pub settings: Table<Setting>,
    pub facet_defs: Table<FacetDef>,
    pub access_records: Table<AccessRow>,
    pub access_revisions: Table<AccessRevision>,
    pub entries: Table<EntryRow>,
    /// Lines in the order appended: keyed by a number outside the line, the largest kept plus one.
    pub audit: Table<AuditLine>,
    pub collections: Table<Collection>,
    /// Items with their shape, the part they are and their source a column per field.
    pub items: Table<Item>,
    pub entities: Table<Entity>,
    pub relations: Table<RelationRow>,
    pub places: Table<PlaceRow>,
    pub links: Table<MetaLink>,
    pub user_state: Table<UserState>,
    pub stale: Table<StaleRow>,
    pub members: Table<Member>,
    pub leases: Table<LeaseRow>,
    pub facet_values: Table<ValueRow>,
    pub times: Table<TimeRow>,
    pub record_layers: Table<RecordLayer>,
    pub layer_fields: Table<FieldRow>,
    pub external_ids: Table<IdRow>,
    pub people: Table<PersonRow>,
    pub layer_positions: Table<PositionRow>,
    pub artwork: Table<ArtRow>,
    pub layer_children: Table<ChildRow>,
    /// The providers' own tables, by their record schema's name.
    pub record_tables: Table<RecordTable>,
    /// Jobs by their own id, which the database assigns: what a job needs a column per field.
    pub jobs: Table<Job>,
}

/// The audit's key column.
pub(crate) const AUDIT_ID: &str = "id";

/// The jobs' key: the job's own id.
pub(crate) const JOB_ID: &str = "id";

/// The key column of relations, places, facet values and times: a number the database assigns, in the order rows are
/// written.
pub(crate) const ROW_ID: &str = "id";

/// A place's box, as its bounds index reads it: longitude is x, latitude y.
const PLACE_BOX: Bounds<'static> = Bounds {
    min_x: "min_lon",
    max_x: "max_lon",
    min_y: "min_lat",
    max_y: "max_lat",
};

impl Tables {
    pub(crate) fn new() -> Tables {
        Tables {
            nodes: Table::new::<Node>("nodes").key(&["id"]),
            playlists: Table::new::<Playlist>("playlists").key(&["id"]),
            settings: Table::new::<Setting>("settings").key(&["family", "id"]),
            facet_defs: Table::new::<FacetDef>("facet_defs").key(&["id"]),
            access_records: Table::new::<AccessRow>("access_records").key(&["kind", "key"]),
            access_revisions: Table::new::<AccessRevision>("access_revisions").key(&["kind"]),
            entries: Table::new::<EntryRow>("entries").key(&["source", "key"]),
            audit: Table::new::<AuditLine>("audit")
                .key_column(AUDIT_ID, ColumnKind::Int)
                .index(&["item"]),
            collections: Table::new::<Collection>("collections").key(&["id"]),
            items: Table::new::<Item>("items")
                .key(&["id"])
                .flatten("shape")
                .flatten("part_of")
                .flatten("part_of_selector")
                .flatten("source")
                .index(&["hash"])
                .index(&["parent"]),
            entities: Table::new::<Entity>("entities").key(&["id"]),
            relations: Table::new::<RelationRow>("relations")
                .assigned_key(ROW_ID)
                .flatten("relation")
                .index(&["item", "source"]),
            places: Table::new::<PlaceRow>("places")
                .assigned_key(ROW_ID)
                .flatten("place")
                .index(&["item", "source"])
                .bounds_index(PLACE_BOX),
            links: Table::new::<MetaLink>("links").key(&["item", "provider"]),
            user_state: Table::new::<UserState>("user_state").key(&["person", "item"]),
            stale: Table::new::<StaleRow>("stale").key(&["item", "source"]),
            members: Table::new::<Member>("members").key(&["collection", "position"]),
            leases: Table::new::<LeaseRow>("leases").key(&["name"]),
            facet_values: Table::new::<ValueRow>("facet_values")
                .assigned_key(ROW_ID)
                .flatten("value")
                .index(&["item", column::VALUE_SOURCE])
                .index(&[column::FACET, "num"])
                // The rejections `effective` looks up for each value: without it, counting facets over every item
                // reads all values sharing a facet and text once per value.
                .index_where(
                    &["item", column::FACET, "text"],
                    &Filter::eq("rejected", true),
                )
                // A hash, not an ordered index: an ordered index may refuse an entry as long as a text value.
                .hash_index("text")
                .text_index_where(
                    column::WORDS,
                    TextSearch::Words,
                    &Filter::not_null(column::WORDS),
                ),
            times: Table::new::<TimeRow>("times")
                .assigned_key(ROW_ID)
                .flatten("time")
                .index(&["item", column::TIME_SOURCE])
                .index(&[column::TIME_START]),
            record_layers: Table::new::<RecordLayer>("record_layers").key(&["item", "layer"]),
            layer_fields: Table::new::<FieldRow>("layer_fields")
                .key(&["item", "layer", "position"]),
            external_ids: Table::new::<IdRow>("external_ids")
                .key(&["item", "layer", "position"])
                .index(&["catalog", "id"]),
            people: Table::new::<PersonRow>("people")
                .key(&["item", "layer", "position"])
                .flatten("person"),
            layer_positions: Table::new::<PositionRow>("layer_positions")
                .key(&["item", "layer", "position"])
                .flatten("at"),
            artwork: Table::new::<ArtRow>("artwork")
                .key(&["item", "layer", "position"])
                .flatten("art"),
            layer_children: Table::new::<ChildRow>("layer_children")
                .key(&["item", "layer", "position"]),
            record_tables: Table::new::<RecordTable>("record_tables")
                .key(&["name"])
                .index(&["layer"]),
            // The queue by priority and the claims by when they lapse, as a claim reads them; an item's jobs go
            // with it.
            jobs: Table::new::<Job>("jobs")
                .assigned_key_field(JOB_ID)
                .flatten("needs")
                .index(&["state", "priority"])
                .index(&["state", "lease_until"])
                .index(&["item"]),
        }
    }

    /// The facet values that stand, as a filter of `facet_values`: written by a layer, and not rejected by a person
    /// (no rejection of the same item, facet and text).
    pub(crate) fn effective(&self) -> Filter {
        let shared = ["item", column::FACET, "text"];
        Filter::eq("rejected", false).and(
            Filter::tuple_in_query(
                &shared,
                Query::table(&self.facet_values)
                    .columns(&shared)
                    .filter(Filter::eq("rejected", true)),
            )
            .not(),
        )
    }

    /// The record tables' schema. A catalog that holds any of these tables but has never been opened
    /// with records starts at version 0, the layout of whole-model blobs: each blob table is copied into its columns,
    /// and `entries` and `access_revisions`, whose columns were already the model's, are taken as they are. Version 2
    /// copies the tables version 1 left in SQL the same way, jobs keeping their ids; `stale`, `members` and
    /// `leases`, whose columns were already their rows', are copied as they are; and the audit, the one table of
    /// version 1 with an instant, is copied into itself, its time converted from Unix seconds to the nearest
    /// microsecond. Every instant column is coqui-db's default `TimeSpec`, exact to the nanosecond.
    ///
    /// Version 4 copies the facet values into themselves with each text value's words, which the text index is
    /// built from, and lets the declared indexes replace what earlier versions made outside the schema: the
    /// full-text table and its rows, the index by text, the view `effective` and the index of the places' boxes,
    /// which is taken over as it is where it matches the declared one. A build older than version 4 refuses the
    /// catalog from then on.
    pub(crate) fn schema(&self) -> Result<RecordSchema> {
        Ok(RecordSchema::builder(NAME, VERSION)
            .table(&self.nodes)
            .table(&self.playlists)
            .table(&self.settings)
            .table(&self.facet_defs)
            .table(&self.access_records)
            .table(&self.access_revisions)
            .table(&self.entries)
            .table(&self.audit)
            .table(&self.collections)
            .table(&self.items)
            .table(&self.entities)
            .table(&self.relations)
            .table(&self.places)
            .table(&self.links)
            .table(&self.user_state)
            .table(&self.stale)
            .table(&self.members)
            .table(&self.leases)
            .table(&self.facet_values)
            .table(&self.times)
            .table(&self.jobs)
            .table(&self.record_layers)
            .table(&self.layer_fields)
            .table(&self.external_ids)
            .table(&self.people)
            .table(&self.layer_positions)
            .table(&self.artwork)
            .table(&self.layer_children)
            .table(&self.record_tables)
            .existing(
                0,
                &[
                    "nodes",
                    "playlists",
                    "settings",
                    "facet_defs",
                    "access_records",
                    "access_revisions",
                    "entries",
                    "audit",
                    "collections",
                    "items",
                    "entities",
                    "relations",
                    "places",
                    "links",
                    "user_state",
                    "stale",
                    "members",
                    "leases",
                    "facet_values",
                    "times",
                    "jobs",
                ],
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<NodeBlob>("nodes").key(&["id"]),
                    "nodes",
                    whole::<Node>("node"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<PlaylistBlob>("playlists").key(&["id"]),
                    "playlists",
                    whole::<Playlist>("playlist"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<SettingBlob>("settings").key(&["family", "id"]),
                    "settings",
                    setting,
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<FacetDefBlob>("facet_defs").key(&["id"]),
                    "facet_defs",
                    whole::<FacetDef>("def"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<AccessBlob>("access_records").key(&["kind", "key"]),
                    "access_records",
                    access,
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<AuditBlob>("audit").key_column(AUDIT_ID, ColumnKind::Int),
                    "audit",
                    whole::<AuditLine>("line"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<CollectionBlob>("collections").key(&["id"]),
                    "collections",
                    whole::<Collection>("collection"),
                ),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<ItemBlob>("items").key(&["id"]),
                    "items",
                    whole::<Item>("item"),
                ),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<EntityBlob>("entities").key(&["id"]),
                    "entities",
                    whole::<Entity>("entity"),
                ),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<RelationBlob>("relations").key_column(ROW_ID, ColumnKind::Int),
                    "relations",
                    relation,
                ),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<PlaceBlob>("places").key_column(ROW_ID, ColumnKind::Int),
                    "places",
                    place,
                )
                // The box PostgreSQL kept as a column of its own, and its index: the objects index the box of the
                // columns instead.
                .dropping(&["bounds", "places_bounds"]),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<LinkBlob>("links").key(&["item", "provider"]),
                    "links",
                    whole::<MetaLink>("link"),
                ),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<UserStateBlob>("user_state").key(&["person", "item"]),
                    "user_state",
                    whole::<UserState>("state"),
                ),
            )
            .step(2, Step::copy(&self.audit, "audit", Ok))
            .step(2, Step::copy(&self.stale, "stale", Ok))
            .step(2, Step::copy(&self.members, "members", Ok))
            .step(2, Step::copy(&self.leases, "leases", Ok))
            .step(
                2,
                Step::copy(
                    &Table::new::<ValueBlob>("facet_values").key_column(ROW_ID, ColumnKind::Int),
                    "facet_values",
                    facet_value,
                )
                .dropping(&[
                    "facet_values_item",
                    MADE_TEXT_INDEX,
                    "facet_values_num",
                    "facet_values_rejected",
                    MADE_VIEW,
                ]),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<TimeBlob>("times").key_column(ROW_ID, ColumnKind::Int),
                    "times",
                    time,
                )
                .dropping(&["times_item", "times_start"]),
            )
            .step(
                2,
                Step::copy(
                    &Table::new::<JobBlob>("jobs").key_column(JOB_ID, ColumnKind::Int),
                    "jobs",
                    job,
                ),
            )
            .step(3, Step::add_column("facet_values", "position"))
            .step(3, Step::add_column("facet_values", "own"))
            .step(3, Step::add_table("record_layers"))
            .step(3, Step::add_table("layer_fields"))
            .step(3, Step::add_table("external_ids"))
            .step(3, Step::add_table("people"))
            .step(3, Step::add_table("layer_positions"))
            .step(3, Step::add_table("artwork"))
            .step(3, Step::add_table("layer_children"))
            .step(3, Step::add_table("record_tables"))
            .step(4, Step::add_column("facet_values", column::WORDS))
            .step(
                4,
                Step::copy(&self.facet_values, "facet_values", with_words)
                    .dropping(&[MADE_TEXT_INDEX, MADE_VIEW]),
            )
            .step(
                4,
                Step::add_text_index("facet_values", column::WORDS).replacing(&[
                    "texts",
                    "text_rows",
                    MADE_TEXT_INDEX,
                    MADE_VIEW,
                ]),
            )
            .step(
                4,
                Step::add_bounds_index("places").replacing(&["place_index", "places_bounds"]),
            )
            .build()?)
    }
}

// The tables of version 0, as far as a copy reads them: the key and the model's blob. Columns copied out of the model
// beside it (`facet_defs`' `type_id` and `value_kind`) are not read; `type_id`, the type that declared the facet, was
// never read back.

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct NodeBlob {
    id: String,
    node: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct PlaylistBlob {
    id: String,
    playlist: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct SettingBlob {
    family: String,
    id: String,
    value: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct FacetDefBlob {
    id: String,
    def: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct AccessBlob {
    kind: String,
    key: String,
    record: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct AuditBlob {
    item: String,
    line: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct CollectionBlob {
    id: String,
    collection: Bytes,
}

// The tables version 2 copies, as version 1 left them in SQL, as far as a copy reads them: the key and the model's
// blob, and the columns beside it the model does not hold. The columns copied out of the model are not read.

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct ItemBlob {
    id: String,
    item: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct EntityBlob {
    id: String,
    entity: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct RelationBlob {
    item: String,
    source: String,
    relation: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct PlaceBlob {
    item: String,
    source: String,
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
    value: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct LinkBlob {
    item: String,
    provider: String,
    link: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct UserStateBlob {
    person: String,
    item: String,
    state: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct ValueBlob {
    item: String,
    text: String,
    num: Option<f64>,
    rejected: i64,
    value: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct TimeBlob {
    item: String,
    value: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct JobBlob {
    job: Bytes,
}

/// Field `name` of an old row, as `T`.
fn field<T: FromValue>(old: &Value, name: &str) -> core::result::Result<T, MapError> {
    let row: &Map = old.try_as_ref().ok_or_else(|| MapError::BadValue {
        key: String::new(),
        expected: "a row as a map of its columns".to_string(),
    })?;
    let value = row.get(name).ok_or_else(|| MapError::MissingKey {
        key: name.to_string(),
    })?;
    T::from_value(value)
}

/// Field `name` of an old row, as `T`; `None` when the row holds no value there, as a copy reads an empty column.
fn optional<T: FromValue>(old: &Value, name: &str) -> core::result::Result<Option<T>, MapError> {
    match field::<Value>(old, name) {
        Ok(value) => Option::<T>::from_value(&value),
        Err(MapError::MissingKey { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The model `T` the blob in field `name` holds, checked by reading it as `T`.
fn decoded<T: FromWalk>(old: &Value, name: &str) -> core::result::Result<T, MapError> {
    let blob: Bytes = field(old, name)?;
    wire::decode(&blob.0).map_err(|e| MapError::BadValue {
        key: name.to_string(),
        expected: format!("the wire encoding of the model it keeps ({e})"),
    })
}

fn as_row<T: ToValue>(model: &T, name: &str) -> core::result::Result<Value, MapError> {
    model.to_value().map_err(|e| MapError::BadValue {
        key: name.to_string(),
        expected: format!("a model with a Guatiao value ({e:?})"),
    })
}

/// A copy whose new row is the model the old row's field `name` kept whole.
fn whole<T: FromWalk + ToValue>(
    name: &'static str,
) -> impl Fn(Value) -> core::result::Result<Value, MapError> + Send + Sync + 'static {
    move |old| as_row(&decoded::<T>(&old, name)?, name)
}

fn setting(old: Value) -> core::result::Result<Value, MapError> {
    let row = Setting {
        family: field(&old, "family")?,
        id: field(&old, "id")?,
        value: decoded(&old, "value")?,
    };
    as_row(&row, "value")
}

fn access(old: Value) -> core::result::Result<Value, MapError> {
    let row = AccessRow {
        kind: field(&old, "kind")?,
        key: field(&old, "key")?,
        record: decoded(&old, "record")?,
    };
    as_row(&row, "record")
}

fn relation(old: Value) -> core::result::Result<Value, MapError> {
    let row = RelationRow {
        item: field(&old, "item")?,
        source: field(&old, "source")?,
        relation: decoded(&old, "relation")?,
    };
    as_row(&row, "relation")
}

fn place(old: Value) -> core::result::Result<Value, MapError> {
    let row = PlaceRow {
        item: field(&old, "item")?,
        source: field(&old, "source")?,
        min_lat: field(&old, "min_lat")?,
        max_lat: field(&old, "max_lat")?,
        min_lon: field(&old, "min_lon")?,
        max_lon: field(&old, "max_lon")?,
        place: decoded(&old, "value")?,
    };
    as_row(&row, "value")
}

fn facet_value(old: Value) -> core::result::Result<Value, MapError> {
    let rejected: i64 = field(&old, "rejected")?;
    let mut row = ValueRow {
        item: field(&old, "item")?,
        text: field(&old, "text")?,
        num: optional(&old, "num")?,
        rejected: rejected != 0,
        value: decoded(&old, "value")?,
        position: None,
        own: None,
        words: None,
    };
    row.words = words_of(&row);
    as_row(&row, "value")
}

/// A facet value with the words of its text, which version 4 keeps.
fn with_words(old: Value) -> core::result::Result<Value, MapError> {
    let mut row = ValueRow::from_value(&old)?;
    row.words = words_of(&row);
    as_row(&row, column::WORDS)
}

/// What [`ValueRow::words`] holds for `row`: the words of a text a layer wrote; none for a number or a rejection.
pub(crate) fn words_of(row: &ValueRow) -> Option<String> {
    (row.num.is_none() && !row.rejected).then(|| words(&row.text))
}

fn time(old: Value) -> core::result::Result<Value, MapError> {
    let row = TimeRow {
        item: field(&old, "item")?,
        time: decoded(&old, "value")?,
    };
    as_row(&row, "value")
}

/// A job as its blob kept it, under the id its row was kept by: the copy carries that id across by position, so
/// the record leaves it 0.
fn job(old: Value) -> core::result::Result<Value, MapError> {
    let row = Job {
        id: 0,
        ..decoded(&old, "job")?
    };
    as_row(&row, "job")
}

/// The index of facet values by text that version 3 made outside the schema.
const MADE_TEXT_INDEX: &str = "facet_values_text";

/// The view of the facet values no rejection hides that version 3 made outside the schema; [`Tables::effective`] is its filter.
const MADE_VIEW: &str = "effective";

/// The version 0 tables a copy reads, made empty where a catalog lacks one (made before nodes or people's records),
/// so every copy finds its table.
pub(crate) const SQLITE_BLOBS: &str = r"
CREATE TABLE IF NOT EXISTS entries (
    source TEXT NOT NULL, key TEXT NOT NULL, stamp TEXT NOT NULL, item TEXT, gone INTEGER, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS nodes (id TEXT PRIMARY KEY, node BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT PRIMARY KEY, playlist BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS audit (id INTEGER PRIMARY KEY, item TEXT NOT NULL, line BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS settings (family TEXT NOT NULL, id TEXT NOT NULL, value BLOB NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT NOT NULL, key TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT PRIMARY KEY, revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT PRIMARY KEY, type_id TEXT NOT NULL, value_kind TEXT NOT NULL, def BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS collections (id TEXT PRIMARY KEY, collection BLOB NOT NULL);
";

/// As [`SQLITE_BLOBS`], on PostgreSQL.
pub(crate) const POSTGRES_BLOBS: &str = r#"
CREATE TABLE IF NOT EXISTS entries (
    source TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, stamp TEXT COLLATE "C" NOT NULL,
    item TEXT COLLATE "C", gone BIGINT, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS nodes (id TEXT COLLATE "C" PRIMARY KEY, node BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT COLLATE "C" PRIMARY KEY, playlist BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS audit (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL, line BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS settings (
    family TEXT COLLATE "C" NOT NULL, id TEXT COLLATE "C" NOT NULL, value BYTEA NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL,
    PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT COLLATE "C" PRIMARY KEY, revision BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT COLLATE "C" PRIMARY KEY, type_id TEXT COLLATE "C" NOT NULL, value_kind TEXT COLLATE "C" NOT NULL,
    def BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS collections (id TEXT COLLATE "C" PRIMARY KEY, collection BYTEA NOT NULL);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn names<T>(table: &Table<T>) -> Vec<&str> {
        table.columns().iter().map(|c| c.name()).collect()
    }

    /// `table.column` of each column of `table` that keeps an instant, of either kind; each must be a `TimeSpec`.
    fn instants<T>(table: &Table<T>) -> Vec<String> {
        table
            .columns()
            .iter()
            .filter(|c| matches!(c.kind(), ColumnKind::TimeSpec | ColumnKind::Timestamp))
            .map(|c| {
                let name = format!("{}.{}", table.name(), c.name());
                assert_eq!(
                    c.kind(),
                    ColumnKind::TimeSpec,
                    "{name} keeps its instant to the nanosecond"
                );
                name
            })
            .collect()
    }

    /// The columns that keep an instant, each a `TimeSpec`. Of version 1's tables only the audit has one, which
    /// version 2 copies to convert it; the others are made at version 2.
    #[test]
    fn the_instants_are_these_columns() {
        let t = Tables::new();
        let first = [
            instants(&t.nodes),
            instants(&t.playlists),
            instants(&t.settings),
            instants(&t.facet_defs),
            instants(&t.access_records),
            instants(&t.access_revisions),
            instants(&t.entries),
            instants(&t.audit),
            instants(&t.collections),
        ]
        .concat();
        assert_eq!(first, ["audit.at"]);
        let second = [
            instants(&t.items),
            instants(&t.entities),
            instants(&t.relations),
            instants(&t.places),
            instants(&t.links),
            instants(&t.user_state),
            instants(&t.stale),
            instants(&t.members),
            instants(&t.leases),
            instants(&t.facet_values),
            instants(&t.times),
            instants(&t.jobs),
        ]
        .concat();
        assert_eq!(
            second,
            [
                "user_state.last_played",
                "facet_values.value_at",
                "times.time_start",
                "times.time_end",
            ]
        );
        let third = [
            instants(&t.record_layers),
            instants(&t.layer_fields),
            instants(&t.external_ids),
            instants(&t.people),
            instants(&t.layer_positions),
            instants(&t.artwork),
            instants(&t.layer_children),
            instants(&t.record_tables),
        ]
        .concat();
        assert!(third.is_empty(), "{third:?}");
    }

    /// A record's tables are keyed by item, layer and the place of each row, and a facet value names its place and
    /// its provider's table by the columns the record code filters on.
    #[test]
    fn a_records_tables_are_keyed_by_item_layer_and_place() {
        let t = Tables::new();
        let values = names(&t.facet_values);
        assert!(
            values.contains(&"position") && values.contains(&"own"),
            "{values:?}"
        );
        for table in [
            names(&t.layer_fields),
            names(&t.external_ids),
            names(&t.people),
            names(&t.layer_positions),
            names(&t.artwork),
            names(&t.layer_children),
        ] {
            assert_eq!(table[..3], ["item", "layer", "position"], "{table:?}");
        }
        assert_eq!(names(&t.record_layers)[..2], ["item", "layer"]);
        assert_eq!(names(&t.record_tables)[0], "name");
    }

    /// Every column the query's SQL reads by name is a column of its table as records make it.
    #[test]
    fn the_columns_the_sql_names_are_the_tables_own() {
        let t = Tables::new();
        let items = names(&t.items);
        for name in [
            "id",
            "content_type",
            "item_kind",
            "hash",
            "parent",
            column::TEMPORALITY,
            column::STRUCTURE,
            column::PART_LAYER,
        ] {
            assert!(
                items.contains(&name),
                "items has no column {name}: {items:?}"
            );
        }
        let places = names(&t.places);
        for name in [
            ROW_ID,
            "item",
            "min_lat",
            "max_lat",
            "min_lon",
            "max_lon",
            column::PLACE_REASON,
        ] {
            assert!(
                places.contains(&name),
                "places has no column {name}: {places:?}"
            );
        }
        let values = names(&t.facet_values);
        for name in [
            ROW_ID,
            "item",
            "text",
            "num",
            "rejected",
            column::FACET,
            column::VALUE_SOURCE,
        ] {
            assert!(
                values.contains(&name),
                "facet_values has no column {name}: {values:?}"
            );
        }
        let times = names(&t.times);
        for name in [
            ROW_ID,
            "item",
            column::TIME_START,
            column::TIME_END,
            column::TIME_REASON,
            column::TIME_SOURCE,
        ] {
            assert!(
                times.contains(&name),
                "times has no column {name}: {times:?}"
            );
        }
        let jobs = names(&t.jobs);
        for name in [JOB_ID, "item", "task", "state"] {
            assert!(jobs.contains(&name), "jobs has no column {name}: {jobs:?}");
        }
        let relations = names(&t.relations);
        for name in [ROW_ID, "item", "source", column::RELATION_KIND] {
            assert!(
                relations.contains(&name),
                "relations has no column {name}: {relations:?}"
            );
        }
    }
}
