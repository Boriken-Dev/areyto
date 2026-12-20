//! A catalog in the store's layout at schema version 3, written by raw SQL as the store writes one: every model kept
//! whole in Guatiao's wire encoding beside the columns it is indexed by, one row or more in every table.
//!
//! The tables are copied from the store's schema at version 3, and frozen here: they stay what a version 3 catalog
//! holds after the store's layout moves on, so a later build is checked against them by opening this catalog.
//! [`Catalog`] holds the models written, for a test to compare with what the store reads back.

use areyto_api::facets::{Anchor, Entity, FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{FromValue, List, Map, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{IconRef, ItemRef, Person, Record};
use areyto_api::names;
use areyto_api::place::{Geometry, PlaceName, PlaceValue};
use areyto_api::shape::{
    Position, SetRef, Shape, StreamShape, Track, clock, structure, temporality,
};
use areyto_api::time::TimeValue;
use areyto_core::collections::Collection;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::model::SourceRef;
use areyto_core::nodes::{Needs, Node};
use areyto_core::pair::{AUTO, MetaLink, link_state};
use areyto_core::play::AuditLine;
use areyto_core::playlists::{Playlist, PlaylistEntry};
use areyto_core::profile::DeviceLimit;
use areyto_core::query::{Query, Term, op};
use areyto_core::state::UserState;
use areyto_core::store::EntryRow;
use areyto_core::{Item, PartOf};
use coqui_db::{Database, Dialect, Transaction, Value as Sql};

use super::{ENRICHER, PERSON, at};

/// The schema version this layout is.
pub const VERSION: i64 = 3;

/// The table the store records its schema's version in.
pub const VERSION_TABLE: &str = "catalog_version";

/// The layer the whole's parts are written as.
pub const CUTTER: &str = "enricher:cutter";

/// The source the entries were scanned from.
pub const SOURCE: &str = "mem";

/// The access kind the fixture keeps a record of.
pub const ACCESS_KIND: &str = "key";

/// The lease the fixture's node holds.
pub const LEASE: &str = "leader";

/// The version 3 tables on SQLite: an FTS5 table for text and an R*Tree for places.
pub const SQLITE: &str = r"
CREATE TABLE IF NOT EXISTS catalog_version (version BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY, content_type TEXT NOT NULL, item_kind TEXT NOT NULL,
    temporality TEXT NOT NULL, structure TEXT NOT NULL, title TEXT, library TEXT, parent TEXT, hash TEXT,
    part_layer TEXT, item BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS items_hash ON items (hash);
CREATE INDEX IF NOT EXISTS items_parent ON items (parent);
CREATE TABLE IF NOT EXISTS entries (
    source TEXT NOT NULL, key TEXT NOT NULL, stamp TEXT NOT NULL, item TEXT, gone INTEGER, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS records (item TEXT NOT NULL, layer TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE IF NOT EXISTS links (item TEXT NOT NULL, provider TEXT NOT NULL, link BLOB NOT NULL, PRIMARY KEY (item, provider));
CREATE TABLE IF NOT EXISTS stale (item TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE IF NOT EXISTS jobs (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, task TEXT NOT NULL, state TEXT NOT NULL, priority INTEGER NOT NULL,
    job BLOB NOT NULL, node TEXT, lease_until INTEGER);
CREATE INDEX IF NOT EXISTS jobs_state ON jobs (state, priority);
CREATE INDEX IF NOT EXISTS jobs_lease ON jobs (state, lease_until);
CREATE TABLE IF NOT EXISTS nodes (id TEXT PRIMARY KEY, node BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS leases (name TEXT PRIMARY KEY, holder TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT PRIMARY KEY, playlist BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS user_state (person TEXT NOT NULL, item TEXT NOT NULL, state BLOB NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE IF NOT EXISTS audit (id INTEGER PRIMARY KEY, item TEXT NOT NULL, line BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS audit_item ON audit (item);
CREATE TABLE IF NOT EXISTS settings (family TEXT NOT NULL, id TEXT NOT NULL, value BLOB NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, audience TEXT NOT NULL, event BLOB NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS events_at ON events (at);
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT NOT NULL, key TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT PRIMARY KEY, revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT PRIMARY KEY, type_id TEXT NOT NULL, value_kind TEXT NOT NULL, def BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS facet_values (
    item TEXT NOT NULL, facet TEXT NOT NULL, source TEXT NOT NULL, text TEXT NOT NULL, num REAL,
    rejected INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS facet_values_item ON facet_values (item, source);
CREATE INDEX IF NOT EXISTS facet_values_text ON facet_values (facet, text);
CREATE INDEX IF NOT EXISTS facet_values_num ON facet_values (facet, num);
CREATE INDEX IF NOT EXISTS facet_values_rejected ON facet_values (item, facet, text) WHERE rejected = 1;
CREATE VIEW IF NOT EXISTS effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE VIRTUAL TABLE IF NOT EXISTS texts USING fts5 (item UNINDEXED, facet UNINDEXED, source UNINDEXED, body);
CREATE TABLE IF NOT EXISTS entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, label TEXT NOT NULL, entity BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS relations (
    item TEXT NOT NULL, source TEXT NOT NULL, from_id TEXT NOT NULL, to_id TEXT NOT NULL, kind TEXT NOT NULL,
    relation BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS relations_item ON relations (item, source);
CREATE TABLE IF NOT EXISTS times (
    item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER,
    value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS times_item ON times (item, source);
CREATE INDEX IF NOT EXISTS times_start ON times (start);
CREATE TABLE IF NOT EXISTS places (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL,
    min_lat REAL NOT NULL, max_lat REAL NOT NULL, min_lon REAL NOT NULL, max_lon REAL NOT NULL, value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS places_item ON places (item, source);
CREATE VIRTUAL TABLE IF NOT EXISTS place_index USING rtree (id, min_lon, max_lon, min_lat, max_lat);
CREATE TABLE IF NOT EXISTS collections (id TEXT PRIMARY KEY, collection BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS members (
    collection TEXT NOT NULL, position INTEGER NOT NULL, item TEXT NOT NULL, PRIMARY KEY (collection, position));
";

/// The version 3 tables on PostgreSQL: a generated `tsvector` for text and a generated `box` for places.
pub const POSTGRES: &str = r#"
CREATE TABLE IF NOT EXISTS catalog_version (version BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS items (
    id TEXT COLLATE "C" PRIMARY KEY, content_type TEXT COLLATE "C" NOT NULL, item_kind TEXT COLLATE "C" NOT NULL,
    temporality TEXT COLLATE "C" NOT NULL, structure TEXT COLLATE "C" NOT NULL, title TEXT COLLATE "C",
    library TEXT COLLATE "C", parent TEXT COLLATE "C", hash TEXT COLLATE "C", part_layer TEXT COLLATE "C",
    item BYTEA NOT NULL);
CREATE INDEX IF NOT EXISTS items_hash ON items (hash);
CREATE INDEX IF NOT EXISTS items_parent ON items (parent);
CREATE TABLE IF NOT EXISTS entries (
    source TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, stamp TEXT COLLATE "C" NOT NULL,
    item TEXT COLLATE "C", gone BIGINT, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS records (
    item TEXT COLLATE "C" NOT NULL, layer TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE IF NOT EXISTS links (
    item TEXT COLLATE "C" NOT NULL, provider TEXT COLLATE "C" NOT NULL, link BYTEA NOT NULL,
    PRIMARY KEY (item, provider));
CREATE TABLE IF NOT EXISTS stale (
    item TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE IF NOT EXISTS jobs (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    task TEXT COLLATE "C" NOT NULL, state TEXT COLLATE "C" NOT NULL, priority BIGINT NOT NULL, job BYTEA NOT NULL,
    node TEXT COLLATE "C", lease_until BIGINT);
CREATE INDEX IF NOT EXISTS jobs_state ON jobs (state, priority);
CREATE INDEX IF NOT EXISTS jobs_lease ON jobs (state, lease_until);
CREATE TABLE IF NOT EXISTS nodes (id TEXT COLLATE "C" PRIMARY KEY, node BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS leases (
    name TEXT COLLATE "C" PRIMARY KEY, holder TEXT COLLATE "C" NOT NULL, until BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT COLLATE "C" PRIMARY KEY, playlist BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS user_state (
    person TEXT COLLATE "C" NOT NULL, item TEXT COLLATE "C" NOT NULL, state BYTEA NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE IF NOT EXISTS audit (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL, line BYTEA NOT NULL);
CREATE INDEX IF NOT EXISTS audit_item ON audit (item);
CREATE TABLE IF NOT EXISTS settings (
    family TEXT COLLATE "C" NOT NULL, id TEXT COLLATE "C" NOT NULL, value BYTEA NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS events (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, audience TEXT COLLATE "C" NOT NULL,
    event BYTEA NOT NULL, at BIGINT NOT NULL);
CREATE INDEX IF NOT EXISTS events_at ON events (at);
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL,
    PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT COLLATE "C" PRIMARY KEY, revision BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT COLLATE "C" PRIMARY KEY, type_id TEXT COLLATE "C" NOT NULL, value_kind TEXT COLLATE "C" NOT NULL,
    def BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS facet_values (
    item TEXT COLLATE "C" NOT NULL, facet TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL,
    text TEXT COLLATE "C" NOT NULL, num DOUBLE PRECISION, rejected BIGINT NOT NULL DEFAULT 0, value BYTEA NOT NULL);
CREATE INDEX IF NOT EXISTS facet_values_item ON facet_values (item, source);
CREATE INDEX IF NOT EXISTS facet_values_text ON facet_values USING hash (text);
CREATE INDEX IF NOT EXISTS facet_values_num ON facet_values (facet, num);
CREATE INDEX IF NOT EXISTS facet_values_rejected ON facet_values (item, facet, text) WHERE rejected = 1;
CREATE OR REPLACE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE TABLE IF NOT EXISTS texts (
    item TEXT COLLATE "C" NOT NULL, facet TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL,
    body TEXT COLLATE "C" NOT NULL,
    words tsvector GENERATED ALWAYS AS (to_tsvector('simple'::regconfig, body)) STORED);
CREATE INDEX IF NOT EXISTS texts_item ON texts (item, source);
CREATE INDEX IF NOT EXISTS texts_words ON texts USING gin (words);
CREATE TABLE IF NOT EXISTS entities (
    id TEXT COLLATE "C" PRIMARY KEY, kind TEXT COLLATE "C" NOT NULL, label TEXT COLLATE "C" NOT NULL,
    entity BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS relations (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    source TEXT COLLATE "C" NOT NULL, from_id TEXT COLLATE "C" NOT NULL, to_id TEXT COLLATE "C" NOT NULL,
    kind TEXT COLLATE "C" NOT NULL, relation BYTEA NOT NULL);
CREATE INDEX IF NOT EXISTS relations_item ON relations (item, source);
CREATE TABLE IF NOT EXISTS times (
    item TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL, reason TEXT COLLATE "C" NOT NULL,
    start BIGINT NOT NULL, stop BIGINT, value BYTEA NOT NULL);
CREATE INDEX IF NOT EXISTS times_item ON times (item, source);
CREATE INDEX IF NOT EXISTS times_start ON times (start);
CREATE TABLE IF NOT EXISTS places (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    source TEXT COLLATE "C" NOT NULL, reason TEXT COLLATE "C" NOT NULL,
    min_lat DOUBLE PRECISION NOT NULL, max_lat DOUBLE PRECISION NOT NULL,
    min_lon DOUBLE PRECISION NOT NULL, max_lon DOUBLE PRECISION NOT NULL, value BYTEA NOT NULL,
    bounds box GENERATED ALWAYS AS (box(point(min_lon, min_lat), point(max_lon, max_lat))) STORED);
CREATE INDEX IF NOT EXISTS places_item ON places (item, source);
CREATE INDEX IF NOT EXISTS places_bounds ON places USING gist (bounds);
CREATE TABLE IF NOT EXISTS collections (id TEXT COLLATE "C" PRIMARY KEY, collection BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS members (
    collection TEXT COLLATE "C" NOT NULL, position BIGINT NOT NULL, item TEXT COLLATE "C" NOT NULL,
    PRIMARY KEY (collection, position));
"#;

/// Every table of the layout with the columns a row is compared by, and the order that makes two catalogs' rows
/// line up. Identity columns PostgreSQL alone has (`relations.id`) and generated columns are left out.
pub const TABLES: &[(&str, &str, &str)] = &[
    (VERSION_TABLE, "version", "version"),
    (
        "items",
        "id, content_type, item_kind, temporality, structure, title, library, parent, hash, part_layer, item",
        "id",
    ),
    ("entries", "source, key, stamp, item, gone", "source, key"),
    ("records", "item, layer, record", "item, layer"),
    ("links", "item, provider, link", "item, provider"),
    ("stale", "item, source", "item, source"),
    (
        "jobs",
        "id, item, task, state, priority, job, node, lease_until",
        "id",
    ),
    ("nodes", "id, node", "id"),
    ("leases", "name, holder, until", "name"),
    ("playlists", "id, playlist", "id"),
    ("user_state", "person, item, state", "person, item"),
    ("audit", "id, item, line", "id"),
    ("settings", "family, id, value", "family, id"),
    ("events", "id, audience, event, at", "id"),
    ("access_records", "kind, key, record", "kind, key"),
    ("access_revisions", "kind, revision", "kind"),
    ("facet_defs", "id, type_id, value_kind, def", "id"),
    (
        "facet_values",
        "item, facet, source, text, num, rejected, value",
        "item, facet, source, text, rejected",
    ),
    (
        "texts",
        "item, facet, source, body",
        "item, facet, source, body",
    ),
    ("entities", "id, kind, label, entity", "id"),
    (
        "relations",
        "item, source, from_id, to_id, kind, relation",
        "item, source, from_id, to_id, kind",
    ),
    (
        "times",
        "item, source, reason, start, stop, value",
        "item, source, reason, start",
    ),
    (
        "places",
        "id, item, source, reason, min_lat, max_lat, min_lon, max_lon, value",
        "id",
    ),
    ("collections", "id, collection", "id"),
    (
        "members",
        "collection, position, item",
        "collection, position",
    ),
];

/// The SQLite-only index of places, compared as [`TABLES`] are.
pub const PLACE_INDEX: (&str, &str, &str) = (
    "place_index",
    "id, min_lon, max_lon, min_lat, max_lat",
    "id",
);

/// What the fixture holds, as models.
pub struct Catalog {
    /// A container the whole sits in.
    pub container: Item,
    /// An item with every field the catalog indexes filled.
    pub whole: Item,
    /// Another item with the whole's hash: a duplicate.
    pub twin: Item,
    /// A part of the whole, reported by [`CUTTER`].
    pub part: Item,
    /// The part's own layer.
    pub part_layer: Enrichment,
    /// What [`ENRICHER`] said of the whole: values, entities, a relation, a time and places.
    pub layer: Enrichment,
    /// The value of the layer a person rejected: `labels` `grey wolf`.
    pub rejected: (String, String),
    /// The facet the mock type declares.
    pub def: FacetDef,
    pub entries: Vec<EntryRow>,
    pub record: (String, Record),
    pub link: MetaLink,
    pub stale: String,
    /// Ids 1 and 2, in that order.
    pub jobs: Vec<Job>,
    pub node: Node,
    /// The lease's holder and its end, ms since the epoch.
    pub lease: (String, i64),
    pub playlist: Playlist,
    pub user_state: UserState,
    pub audit: AuditLine,
    /// Family, id and value.
    pub setting: (String, String, Value),
    /// Audience, event and when it was kept; its id is 1.
    pub event: (String, Value, i64),
    /// The record under key `k1` of [`ACCESS_KIND`], at revision 1.
    pub access: Value,
    pub manual: Collection,
    pub members: Vec<String>,
    pub smart: Collection,
}

fn map(entries: &[(&str, Value)]) -> Map {
    let mut map = Map::new();
    for (key, value) in entries {
        map.set(key, value.clone());
    }
    map
}

impl Catalog {
    pub fn new() -> Catalog {
        let container = Item {
            title: Some("Fox".to_string()),
            library: Some("lib".to_string()),
            ..Item::new(
                "lib:group:mock:mockseries:fox",
                "mock",
                "mockseries",
                Shape::new(temporality::STATIC, structure::CONTAINER),
            )
        };
        let whole = Item {
            title: Some("Red fox, café".to_string()),
            library: Some("lib".to_string()),
            parent: Some(container.id.clone()),
            source: Some(SourceRef {
                source: SOURCE.to_string(),
                key: "fox.mock".to_string(),
                stamp: "s1".to_string(),
            }),
            format: Some("application/x-mock".to_string()),
            hash: Some("sample256:aa".to_string()),
            icon: Some(IconRef::symbol("film")),
            positions: vec![Position {
                set: SetRef {
                    item: Some(ItemRef {
                        id: container.id.clone(),
                        ..ItemRef::default()
                    }),
                    group: None,
                },
                axis: names::axis::EPISODE.to_string(),
                index: "1".to_string(),
                label: None,
                of: Some(2),
            }],
            ..Item::new(
                "lib:mem:fox.mock",
                "mock",
                "mockclip",
                Shape {
                    stream: Some(StreamShape {
                        tracks: vec![Track {
                            kind: "video".to_string(),
                            codec: Some("mock".to_string()),
                            ..Track::default()
                        }],
                        clock: clock::MEDIA.to_string(),
                        start_wall: None,
                        duration_ms: Some(7_000),
                    }),
                    ..Shape::new(temporality::RECORDED, structure::STREAM)
                },
            )
        };
        let twin = Item {
            hash: whole.hash.clone(),
            source: Some(SourceRef {
                source: SOURCE.to_string(),
                key: "fox-copy.mock".to_string(),
                stamp: "s2".to_string(),
            }),
            ..Item::new(
                "lib:mem:fox-copy.mock",
                "mock",
                "mockclip",
                Shape::new(temporality::RECORDED, structure::STREAM),
            )
        };
        let part = Item {
            title: Some("Scene 1".to_string()),
            parent: Some(whole.id.clone()),
            source: whole.source.clone(),
            format: whole.format.clone(),
            part_of: Some(PartOf {
                layer: CUTTER.to_string(),
                key: "1".to_string(),
                selector: Selector::time(0, Some(3_000)),
            }),
            ..Item::new(
                &format!("{}#{CUTTER}#1", whole.id),
                "mock",
                "mockscene",
                Shape::new(temporality::RECORDED, structure::STREAM),
            )
        };
        let part_layer = Enrichment {
            facets: vec![FacetValue {
                facet: "mood".to_string(),
                value: Value::from("calm"),
                ..FacetValue::default()
            }],
            ..Enrichment::default()
        };
        let hosts = ["10.0.0.1", "10.0.0.2"];
        let layer = Enrichment {
            facets: vec![
                FacetValue {
                    facet: "labels".to_string(),
                    value: Value::from("red fox"),
                    confidence: Some(92),
                    node: Some("n1".to_string()),
                    anchor: Some(Anchor {
                        kind: names::anchor::BOX.to_string(),
                        unit: Some(0),
                        x: Some(0.25),
                        y: Some(0.5),
                        w: Some(0.125),
                        h: Some(0.0625),
                        ..Anchor::default()
                    }),
                    at: Some(at("2026-12-05T10:30:00.123456789Z")),
                    model: Some("mock@1".to_string()),
                    ..FacetValue::default()
                },
                FacetValue {
                    facet: "labels".to_string(),
                    value: Value::from("grey wolf"),
                    ..FacetValue::default()
                },
                FacetValue {
                    facet: "count".to_string(),
                    value: Value::from(3_i64),
                    ..FacetValue::default()
                },
                FacetValue {
                    facet: "wild".to_string(),
                    value: Value::from(true),
                    ..FacetValue::default()
                },
            ],
            entities: hosts
                .iter()
                .map(|host| Entity {
                    id: (*host).to_string(),
                    kind: names::entity::HOST.to_string(),
                    label: (*host).to_string(),
                    properties: map(&[("seen", Value::from(2_i64))]),
                    merged_from: Vec::new(),
                })
                .collect(),
            relations: vec![Relation {
                from: hosts[0].to_string(),
                to: hosts[1].to_string(),
                kind: names::relation::TALKED_TO.to_string(),
                weight: Some(1_500.0),
                facets: map(&[("packets", Value::from(12_i64))]),
                anchor: None,
            }],
            times: vec![TimeValue {
                start: at("2026-12-05T10:00:00.000000001Z"),
                end: Some(at("2026-12-05T11:00:00.999999999Z")),
                reason: names::time_reason::RECORDED.to_string(),
                precision: names::precision::SECOND.to_string(),
                tz: Some("America/Puerto_Rico".to_string()),
                source: String::new(),
            }],
            places: vec![
                PlaceValue {
                    geometry: Geometry::point(18.4, -66.1),
                    reason: names::place_reason::RECORDED_AT.to_string(),
                    accuracy_m: Some(5.0),
                    name: Some(PlaceName {
                        country: Some("PR".to_string()),
                        locality: Some("San Juan".to_string()),
                        ..PlaceName::default()
                    }),
                    via: "exif".to_string(),
                    entity: None,
                },
                PlaceValue {
                    geometry: Geometry::point(40.7, -74.0),
                    reason: names::place_reason::HOST.to_string(),
                    via: "geoip:test@1".to_string(),
                    entity: Some(hosts[0].to_string()),
                    ..PlaceValue::default()
                },
                PlaceValue {
                    geometry: Geometry::point(51.5, -0.1),
                    reason: names::place_reason::HOST.to_string(),
                    via: "geoip:test@1".to_string(),
                    entity: Some(hosts[1].to_string()),
                    ..PlaceValue::default()
                },
            ],
            ..Enrichment::default()
        };
        let def = FacetDef {
            id: "labels".to_string(),
            title: "Labels".to_string(),
            value: names::value::TERM.to_string(),
            multi: true,
            use_for: vec![names::use_for::FILTER.to_string()],
            ..FacetDef::default()
        };
        let mut ids = map(&[]);
        ids.set("tmdb", "42");
        let record = Record {
            fields: map(&[
                ("title", Value::from("Red fox")),
                ("year", Value::from(2026_i64)),
            ]),
            ids,
            people: vec![Person {
                name: "Ana".to_string(),
                role: "director".to_string(),
                ..Person::default()
            }],
            ..Record::default()
        };
        let needs = Needs {
            devices: vec![names::compute::CPU.to_string()],
            source: Some(SOURCE.to_string()),
            ..Needs::default()
        };
        let jobs = vec![
            Job {
                id: 1,
                item: whole.id.clone(),
                task: "enricher:mock".to_string(),
                device: Some("cpu".to_string()),
                state: state::DONE.to_string(),
                priority: priority::INGEST,
                attempts: 1,
                model_version: Some("1".to_string()),
                needs: needs.clone(),
                node: Some("n1".to_string()),
                ..Job::default()
            },
            Job {
                id: 2,
                item: whole.id.clone(),
                task: "hash".to_string(),
                state: state::QUEUED.to_string(),
                priority: priority::INGEST,
                needs,
                ..Job::default()
            },
        ];
        let mut list = List::new();
        list.push("eth/ipv4");
        list.push(7_i64);
        Catalog {
            entries: vec![
                EntryRow {
                    source: SOURCE.to_string(),
                    key: "fox.mock".to_string(),
                    stamp: "s1".to_string(),
                    item: Some(whole.id.clone()),
                    gone: None,
                },
                EntryRow {
                    source: SOURCE.to_string(),
                    key: "old.mock".to_string(),
                    stamp: "s0".to_string(),
                    item: None,
                    gone: Some(1_765_000_000),
                },
            ],
            record: ("metadata:sidecar".to_string(), record),
            link: MetaLink {
                item: whole.id.clone(),
                provider: "sidecar".to_string(),
                key: "fox.nfo".to_string(),
                confidence: 90,
                chosen_by: AUTO.to_string(),
                locked: false,
                state: link_state::LINKED.to_string(),
            },
            stale: "enricher:old".to_string(),
            jobs,
            node: Node {
                id: "n1".to_string(),
                devices: vec![DeviceLimit {
                    device: "cpu".to_string(),
                    concurrency: 2,
                }],
                sources: vec![SOURCE.to_string()],
                seen: Some(1_766_000_000_000),
                ..Node::default()
            },
            // The year 2100: held through any test run.
            lease: ("n1".to_string(), 4_102_444_800_000),
            playlist: Playlist {
                id: "pl".to_string(),
                owner: Some(PERSON.to_string()),
                name: "Evening".to_string(),
                entries: vec![
                    PlaylistEntry {
                        item: whole.id.clone(),
                        start_ms: Some(1_000),
                        end_ms: Some(2_000),
                    },
                    PlaylistEntry {
                        item: twin.id.clone(),
                        ..PlaylistEntry::default()
                    },
                ],
            },
            user_state: UserState {
                person: PERSON.to_string(),
                item: whole.id.clone(),
                position_ms: Some(1_500),
                played: 2,
                last_played: Some(at("2026-12-06T20:00:00.987654321Z")),
                favourite: true,
                rating: Some(4),
                ..UserState::default()
            },
            audit: AuditLine {
                at: at("2026-12-06T21:00:00.123456789Z"),
                person: PERSON.to_string(),
                item: whole.id.clone(),
                target: "replay".to_string(),
                mode: names::mode::REPLAY.to_string(),
                destination: "eth0".to_string(),
            },
            setting: (
                "library".to_string(),
                "lib".to_string(),
                map(&[
                    ("name", Value::from("Library")),
                    ("sources", Value::from(list)),
                ])
                .into(),
            ),
            event: (
                "everyone".to_string(),
                map(&[("type", Value::from("item.added"))]).into(),
                1_766_000_000_123,
            ),
            access: map(&[
                ("hash", Value::from("argon2:x")),
                ("rights", Value::from("admin")),
            ])
            .into(),
            manual: Collection::manual("c-manual", "Picked", true),
            members: vec![whole.id.clone(), twin.id.clone()],
            smart: Collection::smart(
                "c-smart",
                "Foxes",
                Query {
                    all: vec![Term::new("labels", op::EQ, "red fox")],
                    ..Query::default()
                },
            ),
            container,
            whole,
            twin,
            part,
            part_layer,
            layer,
            rejected: ("labels".to_string(), "grey wolf".to_string()),
            def,
        }
    }

    /// Writes the catalog into the empty database `db`, as the store at version 3 writes each row.
    pub fn write(&self, db: &Database) {
        db.write(|tx| self.write_in(tx))
            .expect("the version 3 catalog is written");
    }

    fn write_in(&self, tx: &mut Transaction<'_>) -> coqui_db::Result<()> {
        let sqlite = tx.dialect() == Dialect::Sqlite;
        tx.batch(if sqlite { SQLITE } else { POSTGRES })?;
        // A catalog made at version 3 records that version alone.
        tx.execute(
            &format!("INSERT INTO {VERSION_TABLE} (version) VALUES ($1)"),
            &[Sql::Int(VERSION)],
        )?;
        for item in [&self.container, &self.whole, &self.twin, &self.part] {
            item_row(tx, item)?;
        }
        layer_rows(tx, &self.part.id, CUTTER, &self.part_layer)?;
        tx.execute(
            "INSERT INTO facet_defs (id, type_id, value_kind, def) VALUES ($1, $2, $3, $4)",
            &[
                Sql::from(self.def.id.as_str()),
                Sql::from("mock"),
                Sql::from(self.def.value.as_str()),
                bytes(&self.def),
            ],
        )?;
        layer_rows(tx, &self.whole.id, ENRICHER, &self.layer)?;
        let (facet, value) = &self.rejected;
        let rejection = FacetValue {
            facet: facet.clone(),
            value: Value::from(value.as_str()),
            source: PERSON.to_string(),
            ..FacetValue::default()
        };
        tx.execute(
            "INSERT INTO facet_values (item, facet, source, text, num, rejected, value) \
             VALUES ($1, $2, $3, $4, NULL, 1, $5)",
            &[
                Sql::from(self.whole.id.as_str()),
                Sql::from(facet.as_str()),
                Sql::from(PERSON),
                Sql::from(value.as_str()),
                bytes(&rejection),
            ],
        )?;
        for entry in &self.entries {
            tx.execute(
                "INSERT INTO entries (source, key, stamp, item, gone) VALUES ($1, $2, $3, $4, $5)",
                &[
                    Sql::from(entry.source.as_str()),
                    Sql::from(entry.key.as_str()),
                    Sql::from(entry.stamp.as_str()),
                    Sql::from(entry.item.as_deref()),
                    Sql::from(entry.gone),
                ],
            )?;
        }
        let (layer, record) = &self.record;
        tx.execute(
            "INSERT INTO records (item, layer, record) VALUES ($1, $2, $3)",
            &[
                Sql::from(self.whole.id.as_str()),
                Sql::from(layer.as_str()),
                bytes(record),
            ],
        )?;
        tx.execute(
            "INSERT INTO links (item, provider, link) VALUES ($1, $2, $3)",
            &[
                Sql::from(self.link.item.as_str()),
                Sql::from(self.link.provider.as_str()),
                bytes(&self.link),
            ],
        )?;
        tx.execute(
            "INSERT INTO stale (item, source) VALUES ($1, $2)",
            &[
                Sql::from(self.whole.id.as_str()),
                Sql::from(self.stale.as_str()),
            ],
        )?;
        for job in &self.jobs {
            // As the store adds a job: a row first, for the database to number, then the job under that number.
            let id = tx
                .query_opt(
                    "INSERT INTO jobs (item, task, state, priority, job) VALUES ($1, $2, $3, $4, $5) RETURNING id",
                    &[
                        Sql::from(job.item.as_str()),
                        Sql::from(job.task.as_str()),
                        Sql::from(job.state.as_str()),
                        Sql::from(job.priority),
                        Sql::Bytes(Vec::new()),
                    ],
                )?
                .expect("a job's id")
                .int(0)?;
            assert_eq!(id, job.id, "the jobs are numbered from 1");
            tx.execute(
                "UPDATE jobs SET job = $2, node = $3, lease_until = $4 WHERE id = $1",
                &[
                    Sql::from(id),
                    bytes(job),
                    Sql::from(job.node.as_deref()),
                    Sql::from(job.lease_until),
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO nodes (id, node) VALUES ($1, $2)",
            &[Sql::from(self.node.id.as_str()), bytes(&self.node)],
        )?;
        tx.execute(
            "INSERT INTO leases (name, holder, until) VALUES ($1, $2, $3)",
            &[
                Sql::from(LEASE),
                Sql::from(self.lease.0.as_str()),
                Sql::from(self.lease.1),
            ],
        )?;
        tx.execute(
            "INSERT INTO playlists (id, playlist) VALUES ($1, $2)",
            &[Sql::from(self.playlist.id.as_str()), bytes(&self.playlist)],
        )?;
        tx.execute(
            "INSERT INTO user_state (person, item, state) VALUES ($1, $2, $3)",
            &[
                Sql::from(self.user_state.person.as_str()),
                Sql::from(self.user_state.item.as_str()),
                bytes(&self.user_state),
            ],
        )?;
        tx.execute(
            "INSERT INTO audit (item, line) VALUES ($1, $2)",
            &[Sql::from(self.audit.item.as_str()), bytes(&self.audit)],
        )?;
        let (family, id, value) = &self.setting;
        tx.execute(
            "INSERT INTO settings (family, id, value) VALUES ($1, $2, $3)",
            &[
                Sql::from(family.as_str()),
                Sql::from(id.as_str()),
                bytes(value),
            ],
        )?;
        let (audience, event, kept) = &self.event;
        let id = tx
            .query_opt(
                "INSERT INTO events (audience, event, at) VALUES ($1, $2, $3) RETURNING id",
                &[Sql::from(audience.as_str()), bytes(event), Sql::from(*kept)],
            )?
            .expect("an event's id")
            .int(0)?;
        assert_eq!(id, 1, "the event is the first");
        tx.execute(
            "INSERT INTO access_records (kind, key, record) VALUES ($1, $2, $3)",
            &[Sql::from(ACCESS_KIND), Sql::from("k1"), bytes(&self.access)],
        )?;
        tx.execute(
            "INSERT INTO access_revisions (kind, revision) VALUES ($1, 1)",
            &[Sql::from(ACCESS_KIND)],
        )?;
        for collection in [&self.manual, &self.smart] {
            tx.execute(
                "INSERT INTO collections (id, collection) VALUES ($1, $2)",
                &[Sql::from(collection.id.as_str()), bytes(collection)],
            )?;
        }
        for (position, item) in self.members.iter().enumerate() {
            tx.execute(
                "INSERT INTO members (collection, position, item) VALUES ($1, $2, $3)",
                &[
                    Sql::from(self.manual.id.as_str()),
                    Sql::from(position),
                    Sql::from(item.as_str()),
                ],
            )?;
        }
        Ok(())
    }
}

impl Default for Catalog {
    fn default() -> Catalog {
        Catalog::new()
    }
}

/// A model as the store keeps it: its Guatiao value in the wire encoding.
pub fn bytes<T: ToValue>(model: &T) -> Sql {
    Sql::Bytes(wire::to_bytes(&model.to_value().expect("a value")).expect("encoded"))
}

pub fn item_row(tx: &mut Transaction<'_>, item: &Item) -> coqui_db::Result<()> {
    tx.execute(
        "INSERT INTO items (id, content_type, item_kind, temporality, structure, title, library, parent, hash, \
         part_layer, item) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        &[
            Sql::from(item.id.as_str()),
            Sql::from(item.content_type.as_str()),
            Sql::from(item.item_kind.as_str()),
            Sql::from(item.shape.temporality.as_str()),
            Sql::from(item.shape.structure.as_str()),
            Sql::from(item.title.as_deref()),
            Sql::from(item.library.as_deref()),
            Sql::from(item.parent.as_deref()),
            Sql::from(item.hash.as_deref()),
            Sql::from(item.part_of.as_ref().map(|p| p.layer.as_str())),
            bytes(item),
        ],
    )?;
    Ok(())
}

/// A facet value's text and number as the version 3 index keeps them: text as written, a bool as `true` or `false`,
/// an integer in decimal with its number beside it.
fn indexed(value: &Value) -> (String, Option<f64>) {
    if let Ok(text) = <&str>::try_from(value) {
        return (text.to_string(), None);
    }
    if let Ok(flag) = bool::from_value(value) {
        return (flag.to_string(), None);
    }
    let number = i64::from_value(value).expect("the fixture's numbers are integers");
    (number.to_string(), Some(number as f64))
}

/// The rows of what `source` said about `item`, as the store's `write_layer` writes them.
pub fn layer_rows(
    tx: &mut Transaction<'_>,
    item: &str,
    source: &str,
    layer: &Enrichment,
) -> coqui_db::Result<()> {
    let sqlite = tx.dialect() == Dialect::Sqlite;
    for value in &layer.facets {
        let (text, number) = indexed(&value.value);
        let stored = FacetValue {
            source: source.to_string(),
            ..value.clone()
        };
        tx.execute(
            "INSERT INTO facet_values (item, facet, source, text, num, rejected, value) \
             VALUES ($1, $2, $3, $4, $5, 0, $6)",
            &[
                Sql::from(item),
                Sql::from(value.facet.as_str()),
                Sql::from(source),
                Sql::from(text.as_str()),
                Sql::from(number),
                bytes(&stored),
            ],
        )?;
        // Numbers are found by `num`; everything else is also a text.
        if number.is_none() {
            tx.execute(
                "INSERT INTO texts (item, facet, source, body) VALUES ($1, $2, $3, $4)",
                &[
                    Sql::from(item),
                    Sql::from(value.facet.as_str()),
                    Sql::from(source),
                    Sql::from(text.as_str()),
                ],
            )?;
        }
    }
    for entity in &layer.entities {
        tx.execute(
            "INSERT INTO entities (id, kind, label, entity) VALUES ($1, $2, $3, $4)",
            &[
                Sql::from(entity.id.as_str()),
                Sql::from(entity.kind.as_str()),
                Sql::from(entity.label.as_str()),
                bytes(entity),
            ],
        )?;
    }
    for relation in &layer.relations {
        tx.execute(
            "INSERT INTO relations (item, source, from_id, to_id, kind, relation) VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                Sql::from(item),
                Sql::from(source),
                Sql::from(relation.from.as_str()),
                Sql::from(relation.to.as_str()),
                Sql::from(relation.kind.as_str()),
                bytes(relation),
            ],
        )?;
    }
    for time in &layer.times {
        let stored = TimeValue {
            source: source.to_string(),
            ..time.clone()
        };
        tx.execute(
            "INSERT INTO times (item, source, reason, start, stop, value) VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                Sql::from(item),
                Sql::from(source),
                Sql::from(time.reason.as_str()),
                Sql::from(time.start.seconds()),
                Sql::from(time.end.map(|e| e.seconds())),
                bytes(&stored),
            ],
        )?;
    }
    for place in &layer.places {
        let point = place
            .geometry
            .point
            .as_ref()
            .expect("the fixture's places are points");
        let id = tx
            .query_opt(
                "INSERT INTO places (item, source, reason, min_lat, max_lat, min_lon, max_lon, value) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
                &[
                    Sql::from(item),
                    Sql::from(source),
                    Sql::from(place.reason.as_str()),
                    Sql::from(point.lat),
                    Sql::from(point.lat),
                    Sql::from(point.lon),
                    Sql::from(point.lon),
                    bytes(place),
                ],
            )?
            .expect("a place's id")
            .int(0)?;
        if sqlite {
            tx.execute(
                "INSERT INTO place_index (id, min_lon, max_lon, min_lat, max_lat) VALUES ($1, $2, $3, $4, $5)",
                &[
                    Sql::from(id),
                    Sql::from(point.lon),
                    Sql::from(point.lon),
                    Sql::from(point.lat),
                    Sql::from(point.lat),
                ],
            )?;
        }
    }
    Ok(())
}
