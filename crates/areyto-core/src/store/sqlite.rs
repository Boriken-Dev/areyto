//! The store's SQLite side: the tables kept in SQL (FTS5 for text, an R*Tree over the places' boxes), and what an
//! older catalog file gains when opened.

use coqui_db::{Database, Location, Transaction};

use crate::Result;
use crate::store::sql::{BUSY, VERSION_TABLE};
use crate::store::tables;

/// The store, under the name it has on SQLite: a [`SqlStore`](crate::store::sql::SqlStore) opened at a file or in
/// memory.
pub type SqliteStore = crate::store::sql::SqlStore;

pub(crate) const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS records (item TEXT NOT NULL, layer TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE IF NOT EXISTS jobs (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, task TEXT NOT NULL, state TEXT NOT NULL, priority INTEGER NOT NULL,
    job BLOB NOT NULL, node TEXT, lease_until INTEGER);
CREATE INDEX IF NOT EXISTS jobs_state ON jobs (state, priority);
CREATE INDEX IF NOT EXISTS jobs_lease ON jobs (state, lease_until);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, audience TEXT NOT NULL, event BLOB NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS events_at ON events (at);
CREATE TABLE IF NOT EXISTS facet_values (
    item TEXT NOT NULL, facet TEXT NOT NULL, source TEXT NOT NULL, text TEXT NOT NULL, num REAL,
    rejected INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS facet_values_item ON facet_values (item, source);
CREATE INDEX IF NOT EXISTS facet_values_text ON facet_values (facet, text);
CREATE INDEX IF NOT EXISTS facet_values_num ON facet_values (facet, num);
-- The rejections `effective` looks up for each value: without it, counting facets over every item reads all values sharing
-- a facet and text once per value.
CREATE INDEX IF NOT EXISTS facet_values_rejected ON facet_values (item, facet, text) WHERE rejected = 1;
CREATE VIEW IF NOT EXISTS effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE VIRTUAL TABLE IF NOT EXISTS texts USING fts5 (item UNINDEXED, facet UNINDEXED, source UNINDEXED, body);
-- Each row of `texts` by its item and source, which FTS5 finds only by reading every row: a layer's texts are
-- removed by rowid.
CREATE TABLE IF NOT EXISTS text_rows (id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS text_rows_item ON text_rows (item, source);
CREATE TABLE IF NOT EXISTS times (
    item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER,
    value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS times_item ON times (item, source);
CREATE INDEX IF NOT EXISTS times_start ON times (start);
CREATE VIRTUAL TABLE IF NOT EXISTS place_index USING rtree (id, min_lon, max_lon, min_lat, max_lat);
";

/// Version 6's step: the tables version 6 keeps as records, in the layout they had before, made where a catalog
/// lacks one so that each copy into columns finds its table; a table already in columns is left as it is.
pub(crate) const MOVED: &str = r"
CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY, content_type TEXT NOT NULL, item_kind TEXT NOT NULL,
    temporality TEXT NOT NULL, structure TEXT NOT NULL, title TEXT, library TEXT, parent TEXT, hash TEXT,
    part_layer TEXT, item BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS links (item TEXT NOT NULL, provider TEXT NOT NULL, link BLOB NOT NULL, PRIMARY KEY (item, provider));
CREATE TABLE IF NOT EXISTS stale (item TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE IF NOT EXISTS leases (name TEXT PRIMARY KEY, holder TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS user_state (person TEXT NOT NULL, item TEXT NOT NULL, state BLOB NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE IF NOT EXISTS entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, label TEXT NOT NULL, entity BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS relations (
    id INTEGER, item TEXT NOT NULL, source TEXT NOT NULL, from_id TEXT NOT NULL, to_id TEXT NOT NULL, kind TEXT NOT NULL,
    relation BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS places (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL, reason TEXT NOT NULL,
    min_lat REAL NOT NULL, max_lat REAL NOT NULL, min_lon REAL NOT NULL, max_lon REAL NOT NULL, value BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS members (
    collection TEXT NOT NULL, position INTEGER NOT NULL, item TEXT NOT NULL, PRIMARY KEY (collection, position));
";

/// Version 3's step: the events table made again with its event as bytes, its rows dropped. SQLite cannot change a
/// column's type in place; the index is made again by opening, as a missing one.
pub(crate) const EVENTS_AS_BYTES: &str = r"
DROP TABLE events;
CREATE TABLE events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, audience TEXT NOT NULL, event BLOB NOT NULL, at INTEGER NOT NULL);
";

/// `text_rows` made for a catalog's texts written before it, with each text's rowid.
const TEXT_ROWS: &str = r"
CREATE TABLE text_rows (id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL);
INSERT INTO text_rows (id, item, source) SELECT rowid, item, source FROM texts;
";

/// Adds what a catalog file made before parts, claims or `text_rows` lacks: `CREATE TABLE IF NOT EXISTS` leaves an
/// existing table as it is, and the schema check refuses a table without a column the schema names. `text_rows` is
/// filled here rather than by a schema step, since a catalog from before the schema was versioned runs no step.
pub(crate) fn add_missing(location: &Location) -> Result<()> {
    let db = Database::builder(location.clone())
        .busy_timeout(BUSY)
        .open()?;
    db.write(|tx| {
        let items = columns(tx, "items")?;
        if !items.is_empty() && !items.iter().any(|c| c == "part_layer") {
            tx.batch("ALTER TABLE items ADD COLUMN part_layer TEXT")?;
        }
        let jobs = columns(tx, "jobs")?;
        if !jobs.is_empty() && !jobs.iter().any(|c| c == "lease_until") {
            tx.batch(
                "ALTER TABLE jobs ADD COLUMN node TEXT; ALTER TABLE jobs ADD COLUMN lease_until INTEGER;",
            )?;
        }
        if has_table(tx, "texts")? && !has_table(tx, "text_rows")? {
            tx.batch(TEXT_ROWS)?;
        }
        // An unversioned catalog runs no schema step, so its record tables' copies find their tables here instead.
        if has_table(tx, "items")? && !has_table(tx, VERSION_TABLE)? {
            tx.batch(tables::SQLITE_BLOBS)?;
            tx.batch(MOVED)?;
        }
        // Relations kept in SQL are in the order of their rowid, which the copy into columns carries over as their
        // key: named as a column first.
        let relations = columns(tx, "relations")?;
        if !relations.is_empty() && !relations.iter().any(|c| c == "id") {
            tx.batch("ALTER TABLE relations ADD COLUMN id INTEGER; UPDATE relations SET id = rowid;")?;
        }
        Ok(())
    })
}

fn has_table(tx: &mut Transaction<'_>, name: &str) -> Result<bool> {
    Ok(tx
        .query_opt(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = $1",
            &[name.into()],
        )?
        .is_some())
}

/// The columns of `table`; none when there is no such table.
fn columns(tx: &mut Transaction<'_>, table: &str) -> Result<Vec<String>> {
    tx.query("SELECT name FROM pragma_table_info($1)", &[table.into()])?
        .iter()
        .map(|row| Ok(row.text(0)?))
        .collect()
}
