//! A catalog in the store's layout at schema version 5, written by raw SQL as the store writes one: nine tables kept
//! as coqui-db records, a column per field of each model and a nested field in Guatiao's wire encoding, and the other
//! tables in SQL with their models kept whole as wire blobs, as at version 3.
//!
//! The tables are copied from the store's schema at version 5 (made by coqui-db 9037993) and frozen here, as the
//! version 3 ones are in [`super::v3`]; the models are that fixture's [`Catalog`].

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{FromValue, Map, Timestamp, ToValue, TryAsRef, Value};
use coqui_db::{Database, Dialect, Transaction, Value as Sql};

use super::v3::{ACCESS_KIND, CUTTER, Catalog, LEASE, bytes, item_row, layer_rows};
use super::{ENRICHER, PERSON};

/// The schema version this layout is.
pub const VERSION: i64 = 5;

/// The name the record tables' version is kept under.
pub const RECORDS: &str = "areyto-catalog";

/// The version 5 tables on SQLite.
pub const SQLITE: &str = r#"
CREATE TABLE catalog_version (version BIGINT NOT NULL);
CREATE TABLE items (
    id TEXT PRIMARY KEY, content_type TEXT NOT NULL, item_kind TEXT NOT NULL,
    temporality TEXT NOT NULL, structure TEXT NOT NULL, title TEXT, library TEXT, parent TEXT, hash TEXT,
    part_layer TEXT, item BLOB NOT NULL);
CREATE INDEX items_hash ON items (hash);
CREATE INDEX items_parent ON items (parent);
CREATE TABLE records (item TEXT NOT NULL, layer TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE links (item TEXT NOT NULL, provider TEXT NOT NULL, link BLOB NOT NULL, PRIMARY KEY (item, provider));
CREATE TABLE stale (item TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE jobs (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, task TEXT NOT NULL, state TEXT NOT NULL, priority INTEGER NOT NULL,
    job BLOB NOT NULL, node TEXT, lease_until INTEGER);
CREATE INDEX jobs_state ON jobs (state, priority);
CREATE INDEX jobs_lease ON jobs (state, lease_until);
CREATE TABLE leases (name TEXT PRIMARY KEY, holder TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE user_state (person TEXT NOT NULL, item TEXT NOT NULL, state BLOB NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, audience TEXT NOT NULL, event BLOB NOT NULL, at INTEGER NOT NULL);
CREATE INDEX events_at ON events (at);
CREATE TABLE facet_values (
    item TEXT NOT NULL, facet TEXT NOT NULL, source TEXT NOT NULL, text TEXT NOT NULL, num REAL,
    rejected INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
CREATE INDEX facet_values_item ON facet_values (item, source);
CREATE INDEX facet_values_text ON facet_values (facet, text);
CREATE INDEX facet_values_num ON facet_values (facet, num);
CREATE INDEX facet_values_rejected ON facet_values (item, facet, text) WHERE rejected = 1;
CREATE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE VIRTUAL TABLE texts USING fts5 (item UNINDEXED, facet UNINDEXED, source UNINDEXED, body);
CREATE TABLE text_rows (id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL);
CREATE INDEX text_rows_item ON text_rows (item, source);
CREATE TABLE entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, label TEXT NOT NULL, entity BLOB NOT NULL);
CREATE TABLE relations (
    item TEXT NOT NULL, source TEXT NOT NULL, from_id TEXT NOT NULL, to_id TEXT NOT NULL, kind TEXT NOT NULL,
    relation BLOB NOT NULL);
CREATE INDEX relations_item ON relations (item, source);
CREATE TABLE times (
    item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER,
    value BLOB NOT NULL);
CREATE INDEX times_item ON times (item, source);
CREATE INDEX times_start ON times (start);
CREATE TABLE places (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL,
    min_lat REAL NOT NULL, max_lat REAL NOT NULL, min_lon REAL NOT NULL, max_lon REAL NOT NULL, value BLOB NOT NULL);
CREATE INDEX places_item ON places (item, source);
CREATE VIRTUAL TABLE place_index USING rtree (id, min_lon, max_lon, min_lat, max_lat);
CREATE TABLE members (
    collection TEXT NOT NULL, position INTEGER NOT NULL, item TEXT NOT NULL, PRIMARY KEY (collection, position));
CREATE TABLE coqui_db_schema (name TEXT PRIMARY KEY, version INTEGER NOT NULL);
CREATE TABLE coqui_db_revisions (tbl TEXT PRIMARY KEY, owner TEXT NOT NULL, revision INTEGER NOT NULL);
CREATE TABLE "nodes" ("id" TEXT NOT NULL, "devices" BLOB NOT NULL, "sources" BLOB NOT NULL, "interfaces" BLOB NOT NULL,
    "networks" BLOB NOT NULL, "converters" BLOB NOT NULL, "seen" INTEGER,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("id")) STRICT;
CREATE TABLE "playlists" ("id" TEXT NOT NULL, "owner" TEXT, "name" TEXT NOT NULL, "entries" BLOB NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("id")) STRICT;
CREATE TABLE "settings" ("family" TEXT NOT NULL, "id" TEXT NOT NULL, "value" BLOB NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("family", "id")) STRICT;
CREATE TABLE "facet_defs" ("id" TEXT NOT NULL, "title" TEXT NOT NULL, "value" TEXT NOT NULL, "multi" INTEGER NOT NULL,
    "vocabulary" TEXT, "hierarchical" INTEGER NOT NULL, "unit" TEXT, "applies_to" BLOB NOT NULL,
    "use_for" BLOB NOT NULL, "sensitive" INTEGER NOT NULL, "coqui_db_revision" INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY ("id")) STRICT;
CREATE TABLE "access_records" ("kind" TEXT NOT NULL, "key" TEXT NOT NULL, "record" BLOB NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("kind", "key")) STRICT;
CREATE TABLE "access_revisions" ("kind" TEXT NOT NULL, "revision" INTEGER NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("kind")) STRICT;
CREATE TABLE "entries" ("source" TEXT NOT NULL, "key" TEXT NOT NULL, "stamp" TEXT NOT NULL, "item" TEXT,
    "gone" INTEGER, "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("source", "key")) STRICT;
CREATE TABLE "audit" ("id" INTEGER NOT NULL, "at" REAL NOT NULL, "person" TEXT NOT NULL, "item" TEXT NOT NULL,
    "target" TEXT NOT NULL, "mode" TEXT NOT NULL, "destination" TEXT NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("id")) STRICT;
CREATE INDEX "coqui_ix_85fd40d571f0c6a5" ON "audit" ("item");
CREATE TABLE "collections" ("id" TEXT NOT NULL, "name" TEXT NOT NULL, "query" BLOB, "ordered" INTEGER NOT NULL,
    "coqui_db_revision" INTEGER NOT NULL DEFAULT 0, PRIMARY KEY ("id")) STRICT;
"#;

/// The version 5 tables on PostgreSQL.
pub const POSTGRES: &str = r#"
CREATE TABLE catalog_version (version BIGINT NOT NULL);
CREATE TABLE items (
    id TEXT COLLATE "C" PRIMARY KEY, content_type TEXT COLLATE "C" NOT NULL, item_kind TEXT COLLATE "C" NOT NULL,
    temporality TEXT COLLATE "C" NOT NULL, structure TEXT COLLATE "C" NOT NULL, title TEXT COLLATE "C",
    library TEXT COLLATE "C", parent TEXT COLLATE "C", hash TEXT COLLATE "C", part_layer TEXT COLLATE "C",
    item BYTEA NOT NULL);
CREATE INDEX items_hash ON items (hash);
CREATE INDEX items_parent ON items (parent);
CREATE TABLE records (
    item TEXT COLLATE "C" NOT NULL, layer TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE links (
    item TEXT COLLATE "C" NOT NULL, provider TEXT COLLATE "C" NOT NULL, link BYTEA NOT NULL,
    PRIMARY KEY (item, provider));
CREATE TABLE stale (
    item TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE jobs (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    task TEXT COLLATE "C" NOT NULL, state TEXT COLLATE "C" NOT NULL, priority BIGINT NOT NULL, job BYTEA NOT NULL,
    node TEXT COLLATE "C", lease_until BIGINT);
CREATE INDEX jobs_state ON jobs (state, priority);
CREATE INDEX jobs_lease ON jobs (state, lease_until);
CREATE TABLE leases (
    name TEXT COLLATE "C" PRIMARY KEY, holder TEXT COLLATE "C" NOT NULL, until BIGINT NOT NULL);
CREATE TABLE user_state (
    person TEXT COLLATE "C" NOT NULL, item TEXT COLLATE "C" NOT NULL, state BYTEA NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE events (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, audience TEXT COLLATE "C" NOT NULL,
    event BYTEA NOT NULL, at BIGINT NOT NULL);
CREATE INDEX events_at ON events (at);
CREATE TABLE facet_values (
    item TEXT COLLATE "C" NOT NULL, facet TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL,
    text TEXT COLLATE "C" NOT NULL, num DOUBLE PRECISION, rejected BIGINT NOT NULL DEFAULT 0, value BYTEA NOT NULL);
CREATE INDEX facet_values_item ON facet_values (item, source);
CREATE INDEX facet_values_text ON facet_values USING hash (text);
CREATE INDEX facet_values_num ON facet_values (facet, num);
CREATE INDEX facet_values_rejected ON facet_values (item, facet, text) WHERE rejected = 1;
CREATE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE TABLE texts (
    item TEXT COLLATE "C" NOT NULL, facet TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL,
    body TEXT COLLATE "C" NOT NULL,
    words tsvector GENERATED ALWAYS AS (to_tsvector('simple'::regconfig, body)) STORED);
CREATE INDEX texts_item ON texts (item, source);
CREATE INDEX texts_words ON texts USING gin (words);
CREATE TABLE entities (
    id TEXT COLLATE "C" PRIMARY KEY, kind TEXT COLLATE "C" NOT NULL, label TEXT COLLATE "C" NOT NULL,
    entity BYTEA NOT NULL);
CREATE TABLE relations (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    source TEXT COLLATE "C" NOT NULL, from_id TEXT COLLATE "C" NOT NULL, to_id TEXT COLLATE "C" NOT NULL,
    kind TEXT COLLATE "C" NOT NULL, relation BYTEA NOT NULL);
CREATE INDEX relations_item ON relations (item, source);
CREATE TABLE times (
    item TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL, reason TEXT COLLATE "C" NOT NULL,
    start BIGINT NOT NULL, stop BIGINT, value BYTEA NOT NULL);
CREATE INDEX times_item ON times (item, source);
CREATE INDEX times_start ON times (start);
CREATE TABLE places (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL,
    source TEXT COLLATE "C" NOT NULL, reason TEXT COLLATE "C" NOT NULL,
    min_lat DOUBLE PRECISION NOT NULL, max_lat DOUBLE PRECISION NOT NULL,
    min_lon DOUBLE PRECISION NOT NULL, max_lon DOUBLE PRECISION NOT NULL, value BYTEA NOT NULL,
    bounds box GENERATED ALWAYS AS (box(point(min_lon, min_lat), point(max_lon, max_lat))) STORED);
CREATE INDEX places_item ON places (item, source);
CREATE INDEX places_bounds ON places USING gist (bounds);
CREATE TABLE members (
    collection TEXT COLLATE "C" NOT NULL, position BIGINT NOT NULL, item TEXT COLLATE "C" NOT NULL,
    PRIMARY KEY (collection, position));
CREATE TABLE coqui_db_schema (name TEXT PRIMARY KEY, version BIGINT NOT NULL);
CREATE TABLE coqui_db_revisions (tbl TEXT PRIMARY KEY, owner TEXT NOT NULL, revision BIGINT NOT NULL);
CREATE TABLE nodes (
    id TEXT COLLATE "C" NOT NULL PRIMARY KEY, devices BYTEA NOT NULL, sources BYTEA NOT NULL,
    interfaces BYTEA NOT NULL, networks BYTEA NOT NULL, converters BYTEA NOT NULL, seen BIGINT,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0);
CREATE TABLE playlists (
    id TEXT COLLATE "C" NOT NULL PRIMARY KEY, owner TEXT COLLATE "C", name TEXT COLLATE "C" NOT NULL,
    entries BYTEA NOT NULL, coqui_db_revision BIGINT NOT NULL DEFAULT 0);
CREATE TABLE settings (
    family TEXT COLLATE "C" NOT NULL, id TEXT COLLATE "C" NOT NULL, value BYTEA NOT NULL,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0, PRIMARY KEY (family, id));
CREATE TABLE facet_defs (
    id TEXT COLLATE "C" NOT NULL PRIMARY KEY, title TEXT COLLATE "C" NOT NULL, value TEXT COLLATE "C" NOT NULL,
    multi BOOLEAN NOT NULL, vocabulary TEXT COLLATE "C", hierarchical BOOLEAN NOT NULL, unit TEXT COLLATE "C",
    applies_to BYTEA NOT NULL, use_for BYTEA NOT NULL, sensitive BOOLEAN NOT NULL,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0);
CREATE TABLE access_records (
    kind TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0, PRIMARY KEY (kind, key));
CREATE TABLE access_revisions (
    kind TEXT COLLATE "C" NOT NULL PRIMARY KEY, revision BIGINT NOT NULL,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0);
CREATE TABLE entries (
    source TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, stamp TEXT COLLATE "C" NOT NULL,
    item TEXT COLLATE "C", gone BIGINT, coqui_db_revision BIGINT NOT NULL DEFAULT 0, PRIMARY KEY (source, key));
CREATE TABLE audit (
    id BIGINT NOT NULL PRIMARY KEY, at DOUBLE PRECISION NOT NULL, person TEXT COLLATE "C" NOT NULL,
    item TEXT COLLATE "C" NOT NULL, target TEXT COLLATE "C" NOT NULL, mode TEXT COLLATE "C" NOT NULL,
    destination TEXT COLLATE "C" NOT NULL, coqui_db_revision BIGINT NOT NULL DEFAULT 0);
CREATE INDEX coqui_ix_85fd40d571f0c6a5 ON audit (item);
CREATE TABLE collections (
    id TEXT COLLATE "C" NOT NULL PRIMARY KEY, name TEXT COLLATE "C" NOT NULL, query BYTEA, ordered BOOLEAN NOT NULL,
    coqui_db_revision BIGINT NOT NULL DEFAULT 0);
"#;

/// The record tables in the order the store declares them.
pub const RECORD_TABLES: [&str; 9] = [
    "nodes",
    "playlists",
    "settings",
    "facet_defs",
    "access_records",
    "access_revisions",
    "entries",
    "audit",
    "collections",
];

/// Every table of the layout with the columns a row is compared by and the order that lines two catalogs' rows up,
/// as [`super::v3::TABLES`]: the tables kept in SQL as there, the record tables by their fields (each row's revision
/// follows the writes that made it), the records' bookkeeping by name.
pub const TABLES: &[(&str, &str, &str)] = &[
    ("catalog_version", "version", "version"),
    (
        "items",
        "id, content_type, item_kind, temporality, structure, title, library, parent, hash, part_layer, item",
        "id",
    ),
    ("records", "item, layer, record", "item, layer"),
    ("links", "item, provider, link", "item, provider"),
    ("stale", "item, source", "item, source"),
    (
        "jobs",
        "id, item, task, state, priority, job, node, lease_until",
        "id",
    ),
    ("leases", "name, holder, until", "name"),
    ("user_state", "person, item, state", "person, item"),
    ("events", "id, audience, event, at", "id"),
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
    (
        "members",
        "collection, position, item",
        "collection, position",
    ),
    ("coqui_db_schema", "name, version", "name"),
    ("coqui_db_revisions", "tbl, owner", "tbl"),
    (
        "nodes",
        "id, devices, sources, interfaces, networks, converters, seen",
        "id",
    ),
    ("playlists", "id, owner, name, entries", "id"),
    ("settings", "family, id, value", "family, id"),
    (
        "facet_defs",
        "id, title, value, multi, vocabulary, hierarchical, unit, applies_to, use_for, sensitive",
        "id",
    ),
    ("access_records", "kind, key, record", "kind, key"),
    ("access_revisions", "kind, revision", "kind"),
    ("entries", "source, key, stamp, item, gone", "source, key"),
    (
        "audit",
        "id, at, person, item, target, mode, destination",
        "id",
    ),
    ("collections", "id, name, query, ordered", "id"),
];

/// How a record column holds its field.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Int,
    Bool,
    /// Unix seconds, as a real number.
    Time,
    /// The field's value in the wire encoding.
    Nested,
}

use Kind::{Bool, Int, Nested, Text, Time};

fn map(entries: &[(&str, Value)]) -> Map {
    let mut map = Map::new();
    for (key, value) in entries {
        map.set(key, value.clone());
    }
    map
}

/// The cell `kind` makes of `field`; `NULL` when the model leaves it out.
fn cell(field: Option<&Value>, kind: Kind) -> Sql {
    let Some(value) = field.filter(|v| **v != Value::null()) else {
        return Sql::Null;
    };
    match kind {
        Text => Sql::from(<&str>::try_from(value).expect("a text field")),
        Int => Sql::from(i64::from_value(value).expect("an integer field")),
        Bool => Sql::from(bool::from_value(value).expect("a boolean field")),
        Time => {
            let at = Timestamp::from_value(value).expect("a time field");
            Sql::Real(at.seconds() as f64 + f64::from(at.nanoseconds()) / 1e9)
        }
        Nested => Sql::Bytes(wire::to_bytes(value).expect("encoded")),
    }
}

/// Writes `model` as a row of the record table `table`: `key` first (the key columns outside the model), then each
/// of `columns` from the model's field of that name, at revision 1.
fn record<T: ToValue>(
    tx: &mut Transaction<'_>,
    table: &str,
    key: &[(&str, Sql)],
    columns: &[(&str, Kind)],
    model: &T,
) -> coqui_db::Result<()> {
    let value = model.to_value().expect("a value");
    let fields: &Map = value.try_as_ref().expect("a model is a map");
    let mut names: Vec<&str> = key.iter().map(|(name, _)| *name).collect();
    let mut cells: Vec<Sql> = key.iter().map(|(_, cell)| cell.clone()).collect();
    for (name, kind) in columns {
        names.push(name);
        cells.push(cell(fields.get(name), *kind));
    }
    names.push("coqui_db_revision");
    cells.push(Sql::Int(1));
    let places: Vec<String> = (1..=cells.len()).map(|n| format!("${n}")).collect();
    tx.execute(
        &format!(
            "INSERT INTO {table} ({}) VALUES ({})",
            names.join(", "),
            places.join(", ")
        ),
        &cells,
    )?;
    Ok(())
}

/// The version 5 catalog of `c` in the empty database `db`, as the store at version 5 writes each row.
pub fn write(c: &Catalog, db: &Database) {
    db.write(|tx| write_in(c, tx))
        .expect("the version 5 catalog is written");
}

fn write_in(c: &Catalog, tx: &mut Transaction<'_>) -> coqui_db::Result<()> {
    let sqlite = tx.dialect() == Dialect::Sqlite;
    tx.batch(if sqlite { SQLITE } else { POSTGRES })?;
    tx.execute(
        "INSERT INTO catalog_version (version) VALUES ($1)",
        &[Sql::Int(VERSION)],
    )?;
    for item in [&c.container, &c.whole, &c.twin, &c.part] {
        item_row(tx, item)?;
    }
    layer_rows(tx, &c.part.id, CUTTER, &c.part_layer)?;
    record(
        tx,
        "facet_defs",
        &[],
        &[
            ("id", Text),
            ("title", Text),
            ("value", Text),
            ("multi", Bool),
            ("vocabulary", Text),
            ("hierarchical", Bool),
            ("unit", Text),
            ("applies_to", Nested),
            ("use_for", Nested),
            ("sensitive", Bool),
        ],
        &c.def,
    )?;
    layer_rows(tx, &c.whole.id, ENRICHER, &c.layer)?;
    let (facet, value) = &c.rejected;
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
            Sql::from(c.whole.id.as_str()),
            Sql::from(facet.as_str()),
            Sql::from(PERSON),
            Sql::from(value.as_str()),
            bytes(&rejection),
        ],
    )?;
    if sqlite {
        // Version 4 finds each text's item and source by its rowid.
        tx.batch("INSERT INTO text_rows (id, item, source) SELECT rowid, item, source FROM texts")?;
    }
    for entry in &c.entries {
        record(
            tx,
            "entries",
            &[],
            &[
                ("source", Text),
                ("key", Text),
                ("stamp", Text),
                ("item", Text),
                ("gone", Int),
            ],
            entry,
        )?;
    }
    let (layer, kept) = &c.record;
    tx.execute(
        "INSERT INTO records (item, layer, record) VALUES ($1, $2, $3)",
        &[
            Sql::from(c.whole.id.as_str()),
            Sql::from(layer.as_str()),
            bytes(kept),
        ],
    )?;
    tx.execute(
        "INSERT INTO links (item, provider, link) VALUES ($1, $2, $3)",
        &[
            Sql::from(c.link.item.as_str()),
            Sql::from(c.link.provider.as_str()),
            bytes(&c.link),
        ],
    )?;
    tx.execute(
        "INSERT INTO stale (item, source) VALUES ($1, $2)",
        &[Sql::from(c.whole.id.as_str()), Sql::from(c.stale.as_str())],
    )?;
    for job in &c.jobs {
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
    record(
        tx,
        "nodes",
        &[],
        &[
            ("id", Text),
            ("devices", Nested),
            ("sources", Nested),
            ("interfaces", Nested),
            ("networks", Nested),
            ("converters", Nested),
            ("seen", Int),
        ],
        &c.node,
    )?;
    tx.execute(
        "INSERT INTO leases (name, holder, until) VALUES ($1, $2, $3)",
        &[
            Sql::from(LEASE),
            Sql::from(c.lease.0.as_str()),
            Sql::from(c.lease.1),
        ],
    )?;
    record(
        tx,
        "playlists",
        &[],
        &[
            ("id", Text),
            ("owner", Text),
            ("name", Text),
            ("entries", Nested),
        ],
        &c.playlist,
    )?;
    tx.execute(
        "INSERT INTO user_state (person, item, state) VALUES ($1, $2, $3)",
        &[
            Sql::from(c.user_state.person.as_str()),
            Sql::from(c.user_state.item.as_str()),
            bytes(&c.user_state),
        ],
    )?;
    record(
        tx,
        "audit",
        &[("id", Sql::Int(1))],
        &[
            ("at", Time),
            ("person", Text),
            ("item", Text),
            ("target", Text),
            ("mode", Text),
            ("destination", Text),
        ],
        &c.audit,
    )?;
    let (family, id, value) = &c.setting;
    let setting = map(&[
        ("family", Value::from(family.as_str())),
        ("id", Value::from(id.as_str())),
        ("value", value.clone()),
    ]);
    record(
        tx,
        "settings",
        &[],
        &[("family", Text), ("id", Text), ("value", Nested)],
        &Value::from(setting),
    )?;
    let (audience, event, at) = &c.event;
    let id = tx
        .query_opt(
            "INSERT INTO events (audience, event, at) VALUES ($1, $2, $3) RETURNING id",
            &[Sql::from(audience.as_str()), bytes(event), Sql::from(*at)],
        )?
        .expect("an event's id")
        .int(0)?;
    assert_eq!(id, 1, "the event is the first");
    let access = map(&[
        ("kind", Value::from(ACCESS_KIND)),
        ("key", Value::from("k1")),
        ("record", c.access.clone()),
    ]);
    record(
        tx,
        "access_records",
        &[],
        &[("kind", Text), ("key", Text), ("record", Nested)],
        &Value::from(access),
    )?;
    let revision = map(&[
        ("kind", Value::from(ACCESS_KIND)),
        ("revision", Value::from(1_i64)),
    ]);
    record(
        tx,
        "access_revisions",
        &[],
        &[("kind", Text), ("revision", Int)],
        &Value::from(revision),
    )?;
    for collection in [&c.manual, &c.smart] {
        record(
            tx,
            "collections",
            &[],
            &[
                ("id", Text),
                ("name", Text),
                ("query", Nested),
                ("ordered", Bool),
            ],
            collection,
        )?;
    }
    for (position, item) in c.members.iter().enumerate() {
        tx.execute(
            "INSERT INTO members (collection, position, item) VALUES ($1, $2, $3)",
            &[
                Sql::from(c.manual.id.as_str()),
                Sql::from(position),
                Sql::from(item.as_str()),
            ],
        )?;
    }
    tx.execute(
        "INSERT INTO coqui_db_schema (name, version) VALUES ($1, 1)",
        &[Sql::from(RECORDS)],
    )?;
    for table in RECORD_TABLES {
        tx.execute(
            "INSERT INTO coqui_db_revisions (tbl, owner, revision) VALUES ($1, $2, 1)",
            &[Sql::from(table), Sql::from(RECORDS)],
        )?;
    }
    Ok(())
}
