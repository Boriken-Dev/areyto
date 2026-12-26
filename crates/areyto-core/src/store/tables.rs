//! The catalog's models kept as typed columns through coqui-db's records: each table's columns are its model's
//! fields, read from the model's Guatiao schema, a nested field one column in the wire encoding.
//!
//! The query reads some of these tables by name: [`column`] names each column read whose
//! name records make, and a test checks every name against the tables' descriptions.

use areyto_api::facets::{Entity, FacetDef, FacetValue, Relation};
use areyto_api::guatiao::{
    Bytes, FromValue, FromWalk, Map, MapError, Schema, Timestamp, ToValue, TryAsRef, Value,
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
use crate::store::{EntryRow, EventRow, RecordTable};
use crate::{Result, wire};
use coqui_access_kit::db::{AccessTables, TableNames};

/// The name the record tables' version is kept under.
const NAME: &str = "areyto-catalog";

/// The record tables' version. Version 8 keeps the events as records: the catalog before it kept them in a table of
/// its own, which the step of this version copies. Version 9 adds the roles of an item's pictures (`items.art`).
/// Version 10 adds what lookups keep: a job's `not_before` and `needs_service`, a node's `services`, a link's `version` and
/// `candidates`, a picture's `edge`. Version 11 adds whose each of the people's records is (`access_records.account`).
/// Version 12 adds an item's visibility and what keeps it out of view (`items.visibility_*`, `items.out_of_view`),
/// and what each person's own hiding keeps out of their view (`veils`). Version 13 changes no table: the people's
/// records hold sign-ins as sessions and every certificate pin names its owner, which a build before it would neither
/// read nor keep, so such a build refuses the catalog rather than open it. Version 14 keeps a job's claim and wait as
/// instants and what it needs as its lane ([`JobRow`]), and orders the queue by state, lane, priority and id.
const VERSION: i64 = 14;

/// The oldest version this build opens: the records of a catalog older than it have no step here.
pub(crate) const OLDEST: i64 = 4;

/// The names the query reads that records make of a nested field: `<field>_<field of it>`.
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
    /// An item's own visibility word; empty for one never set, which is shown.
    pub(crate) const VISIBILITY: &str = "visibility_word";
    /// When an item's `temporary` visibility ends.
    pub(crate) const VISIBILITY_UNTIL: &str = "visibility_until";
    /// What keeps an item out of view for everyone; empty while it is in view.
    pub(crate) const OUT_OF_VIEW: &str = "out_of_view";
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

/// A job as the jobs table keeps it: [`Job`] with its claim's end and its wait as instants on the database's clock,
/// and what it needs as its lane ([`crate::nodes::Needs::lane`]), which a claim names.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct JobRow {
    /// Its id; 0 until the database gives one.
    #[map(default)]
    pub id: i64,
    pub item: String,
    pub task: String,
    pub device: Option<String>,
    pub state: String,
    pub priority: i32,
    #[map(default)]
    pub attempts: u32,
    pub model_version: Option<String>,
    pub reason: Option<String>,
    /// What a node must have to run it, written one way; empty for nothing.
    pub lane: String,
    #[map(default)]
    pub requires: Vec<String>,
    /// Who holds it while it runs, and ran it once it ends.
    pub node: Option<String>,
    /// When its claim lapses unless renewed.
    pub lease_until: Option<Timestamp>,
    /// Not claimed before this.
    pub not_before: Option<Timestamp>,
    /// Never written: the step of version 10 adds it to the jobs of a catalog older than that, for the step of
    /// version 14 to read into the lane, and a step may add only a column the table still declares.
    pub needs_service: Option<String>,
}

/// `ms` since the Unix epoch as an instant.
///
/// # Errors
///
/// [`crate::Error::Invalid`] past what an instant holds (years 0 to 9999).
pub(crate) fn instant_of_ms(ms: i64) -> Result<Timestamp> {
    let nanos = u32::try_from(ms.rem_euclid(1000) * 1_000_000).unwrap_or(0);
    Timestamp::from_unix(ms.div_euclid(1000), nanos)
        .map_err(|e| crate::Error::Invalid(format!("{ms} ms is no instant: {e:?}")))
}

/// `at` in whole milliseconds since the Unix epoch, as [`Job`] keeps its times.
pub(crate) fn ms_of_instant(at: Timestamp) -> i64 {
    at.seconds()
        .saturating_mul(1000)
        .saturating_add(i64::from(at.nanoseconds() / 1_000_000))
}

impl JobRow {
    /// `job` as the table keeps it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Invalid`] for a time past what an instant holds.
    pub(crate) fn of(job: &Job) -> Result<JobRow> {
        Ok(JobRow {
            id: job.id,
            item: job.item.clone(),
            task: job.task.clone(),
            device: job.device.clone(),
            state: job.state.clone(),
            priority: job.priority,
            attempts: job.attempts,
            model_version: job.model_version.clone(),
            reason: job.reason.clone(),
            lane: job.needs.lane(),
            requires: job.requires.clone(),
            node: job.node.clone(),
            lease_until: job.lease_until.map(instant_of_ms).transpose()?,
            not_before: job.not_before.map(instant_of_ms).transpose()?,
            needs_service: None,
        })
    }

    /// The job this row keeps.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Invalid`] for a lane no needs write.
    pub(crate) fn job(self) -> Result<Job> {
        let needs = crate::nodes::Needs::from_lane(&self.lane).ok_or_else(|| {
            crate::Error::Invalid(format!("job {} has a lane no needs write", self.id))
        })?;
        Ok(Job {
            id: self.id,
            item: self.item,
            task: self.task,
            device: self.device,
            state: self.state,
            priority: self.priority,
            attempts: self.attempts,
            model_version: self.model_version,
            reason: self.reason,
            needs,
            requires: self.requires,
            node: self.node,
            lease_until: self.lease_until.map(ms_of_instant),
            not_before: self.not_before.map(ms_of_instant),
        })
    }
}

/// That an item is out of one person's view: they hid it ([`UserState::hidden`]), or something it is in or a part
/// of. Worked out by the store from the people's states as items and states are written; never written otherwise.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct Veil {
    /// The person (`person:<id>`).
    pub person: String,
    /// The item.
    pub item: String,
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

/// The tables kept as records, each declared once when the store opens.
#[derive(Debug, Clone)]
pub(crate) struct Tables {
    pub nodes: Table<Node>,
    pub playlists: Table<Playlist>,
    pub settings: Table<Setting>,
    pub facet_defs: Table<FacetDef>,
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
    /// What each person's own hiding keeps out of their view.
    pub veils: Table<Veil>,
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
    /// The events the processes sharing a catalog tell each other: keyed by their own id, which the database assigns.
    pub events: Table<EventRow>,
    /// Jobs by their own id, which the database assigns: what a job needs is its lane.
    pub jobs: Table<JobRow>,
}

/// The audit's key column.
pub(crate) const AUDIT_ID: &str = "id";

/// The jobs' key: the job's own id.
pub(crate) const JOB_ID: &str = "id";

/// The events' key: the event's own id.
pub(crate) const EVENT_ID: &str = "id";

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
                .flatten("visibility")
                .index(&["hash"])
                .index(&["parent"])
                // A page of what is in view reads this index in id order; the sweep finds a temporary end by the other.
                .index(&[column::OUT_OF_VIEW, "id"])
                .index(&[column::VISIBILITY, column::VISIBILITY_UNTIL]),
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
            user_state: Table::new::<UserState>("user_state")
                .key(&["person", "item"])
                .index(&["item"]),
            veils: Table::new::<Veil>("veils")
                .key(&["person", "item"])
                .index(&["item"]),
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
            events: Table::new::<EventRow>("events")
                .assigned_key_field(EVENT_ID)
                .index(&["at"]),
            // The queue as a claim reads it: one ordered run per state and lane, so a claim walks only the lanes its
            // node may take and stops at its limit; an item's jobs go with it, and wait on each other.
            jobs: Table::new::<JobRow>("jobs")
                .assigned_key_field(JOB_ID)
                .index_ordered(&["state", "lane", "priority", JOB_ID], &["priority"])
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

    /// The record tables' schema. A catalog is made at its version; one whose records are older than [`OLDEST`] is
    /// refused, as this build has no step from one. Every instant column is coqui-db's default `TimeSpec`, exact to the
    /// nanosecond.
    pub(crate) fn schema(&self) -> Result<RecordSchema> {
        let schema = self
            .builder(VERSION)
            .oldest(OLDEST)
            .table(&self.events)
            // The events table of versions before 8: the copy keeps every id and moves the new table's next id past
            // the old one's, and drops the index the old table was made with.
            .step(
                8,
                Step::copy(&Self::legacy_events(), "events", events_from_blob)
                    .dropping(&["events_at"]),
            )
            // Every item kept before has no pictures named until it is paired again.
            .step(9, Step::add_column("items", "art"))
            // Lookups: a job that waits, one asked of a service, a node that asks services, a link's candidates and
            // version, a picture asked at a size. Every row kept before has none of them.
            .step(10, Step::add_column("jobs", "not_before"))
            .step(10, Step::add_column("jobs", "needs_service"))
            .step(10, Step::add_column("nodes", "services"))
            .step(10, Step::add_column("links", "version"))
            .step(10, Step::add_column("links", "candidates"))
            .step(10, Step::add_column("artwork", "art_edge"));
        // Whose each of the people's records is, so an account's go together.
        let schema = AccessTables::step_account(schema, &TableNames::default(), 11);
        // Visibility: every item kept before is shown, and nobody's own hiding was read; the store works out the
        // veils of the states kept hidden when it opens.
        let schema = [
            "visibility_word",
            "visibility_by",
            "visibility_at",
            column::VISIBILITY_UNTIL,
            column::OUT_OF_VIEW,
        ]
        .into_iter()
        .fold(schema, |schema, c| {
            schema.step(12, Step::add_column("items", c))
        })
        .step(12, Step::add_index("items", &[column::OUT_OF_VIEW, "id"]))
        .step(
            12,
            Step::add_index("items", &[column::VISIBILITY, column::VISIBILITY_UNTIL]),
        )
        .step(12, Step::add_index("user_state", &["item"]))
        .step(12, Step::add_table("veils"))
        // Every job kept, its times to the millisecond as instants and what it needs as its lane; the indexes of the
        // table as it was go with it.
        .step(
            14,
            Step::copy(&Self::jobs_before_14(), "jobs", jobs_from_13),
        );
        Ok(schema.build()?)
    }

    /// The jobs as versions 10 to 13 kept them: [`Job`]'s fields, what it needs a column per field, times in
    /// milliseconds.
    pub(crate) fn jobs_before_14() -> Table<Job> {
        Table::new::<Job>("jobs")
            .assigned_key_field(JOB_ID)
            .flatten("needs")
            .index(&["state", "priority"])
            .index(&["state", "lease_until"])
            .index(&["item"])
    }

    /// The events as the table before version 8 kept them: each whole, in the wire encoding.
    pub(crate) fn legacy_events() -> Table<EventBlob> {
        Table::new::<EventBlob>("events").assigned_key(EVENT_ID)
    }

    /// Every table of the catalog but the events, in a schema at `version`.
    pub(crate) fn builder(&self, version: i64) -> coqui_db::records::RecordSchemaBuilder {
        self.builder_of(version, &self.items)
    }

    /// Every table of the catalog but the events, with `items` as given: a test makes a catalog of an older build
    /// with the items it kept. The jobs are the table `version` kept.
    pub(crate) fn builder_of<I>(
        &self,
        version: i64,
        items: &Table<I>,
    ) -> coqui_db::records::RecordSchemaBuilder {
        // The people's records are the kit's two tables, in the catalog's own schema so they are made and stepped with it.
        let schema = RecordSchema::builder(NAME, version)
            .table(&self.nodes)
            .table(&self.playlists)
            .table(&self.settings)
            .table(&self.facet_defs);
        let schema = AccessTables::declare(schema, &TableNames::default())
            .table(&self.entries)
            .table(&self.audit)
            .table(&self.collections)
            .table(items)
            .table(&self.entities)
            .table(&self.relations)
            .table(&self.places)
            .table(&self.links)
            .table(&self.user_state)
            .table(&self.veils)
            .table(&self.stale)
            .table(&self.members)
            .table(&self.leases)
            .table(&self.facet_values)
            .table(&self.times);
        let schema = if version < 14 {
            schema.table(&Self::jobs_before_14())
        } else {
            schema.table(&self.jobs)
        };
        schema
            .table(&self.record_layers)
            .table(&self.layer_fields)
            .table(&self.external_ids)
            .table(&self.people)
            .table(&self.layer_positions)
            .table(&self.artwork)
            .table(&self.layer_children)
            .table(&self.record_tables)
    }
}

/// An event as the table before version 8 kept it, as far as the copy reads it: its audience, the event whole in the
/// wire encoding, and when it was kept. Its id is the table's key.
#[derive(ToValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct EventBlob {
    pub audience: String,
    pub event: Bytes,
    pub at: i64,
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

/// The model `T` the blob in field `name` holds, checked by reading it as `T`.
fn decoded<T: FromWalk>(old: &Value, name: &str) -> core::result::Result<T, MapError> {
    let blob: Bytes = field(old, name)?;
    wire::decode(&blob.0).map_err(|e| MapError::BadValue {
        key: name.to_string(),
        expected: format!("the wire encoding of the model it keeps ({e})"),
    })
}

/// An old event row as the row the events table keeps: its id left out, which the key carries across.
fn events_from_blob(old: Value) -> core::result::Result<Value, MapError> {
    let row = EventRow {
        id: 0,
        audience: field(&old, "audience")?,
        event: decoded(&old, "event")?,
        at: field(&old, "at")?,
    };
    row.to_value().map_err(|e| MapError::BadValue {
        key: "event".to_string(),
        expected: format!("an event with a Guatiao value ({e:?})"),
    })
}

/// A job as version 13 kept it as the row version 14 keeps: its id left out, which the key carries across.
fn jobs_from_13(old: Value) -> core::result::Result<Value, MapError> {
    let bad = |e: String| MapError::BadValue {
        key: "job".to_string(),
        expected: e,
    };
    let job = Job::from_value(&old)?;
    let row = JobRow {
        id: 0,
        ..JobRow::of(&job).map_err(|e| bad(e.to_string()))?
    };
    row.to_value()
        .map_err(|e| bad(format!("a job as a Guatiao value ({e:?})")))
}

/// What [`ValueRow::words`] holds for `row`: the words of a text a layer wrote; none for a number or a rejection.
pub(crate) fn words_of(row: &ValueRow) -> Option<String> {
    (row.num.is_none() && !row.rejected).then(|| words(&row.text))
}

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

    /// The columns that keep an instant, each a `TimeSpec`.
    #[test]
    fn the_instants_are_these_columns() {
        let t = Tables::new();
        let first = [
            instants(&t.nodes),
            instants(&t.playlists),
            instants(&t.settings),
            instants(&t.facet_defs),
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
            instants(&t.veils),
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
                "items.visibility_at",
                "items.visibility_until",
                "user_state.last_played",
                "facet_values.value_at",
                "times.time_start",
                "times.time_end",
                "jobs.lease_until",
                "jobs.not_before",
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

    /// Every column the query reads by name is a column of its table as records make it.
    #[test]
    fn the_columns_the_query_names_are_the_tables_own() {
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
            column::VISIBILITY,
            column::VISIBILITY_UNTIL,
            column::OUT_OF_VIEW,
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
