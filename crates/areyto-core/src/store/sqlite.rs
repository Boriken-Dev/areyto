//! The store in SQLite: typed columns for facet values, FTS5 for text, an R*Tree for places.
//!
//! Each model is kept whole beside its indexed columns, as Guatiao's wire encoding, so what is read back is what
//! was written. A query compiles to one compound `SELECT` of item ids (`INTERSECT` for `all`, `UNION` within `any`,
//! `EXCEPT` for `not`), which the counts, views, clusters, histogram and graph reuse as a subquery.

use alloc::collections::{BTreeMap, BTreeSet};
use core::time::Duration;
use std::path::Path;

use areyto_api::facets::{Entity, FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{FromValue, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record};
use areyto_api::names::{place_reason, relation};
use areyto_api::place::PlaceValue;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params, params_from_iter};

use crate::collections::Collection;
use crate::entities::Graph;
use crate::facets::{filed_as, indexed, under_pattern};
use crate::jobs::{Job, priority, state};
use crate::model::Item;
use crate::nodes::{Node, now_ms};
use crate::pair::MetaLink;
use crate::places::{Bounds, Cluster, Line, cell, lines};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::{Query, Term, field, op};
use crate::state::UserState;
use crate::store::{EntryRow, FacetCount, QueryResult, Store};
use crate::times::{Bucket, histogram, span};
use crate::{Error, Result, Settings, views};

const SCHEMA: &str = r"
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
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT PRIMARY KEY, type_id TEXT NOT NULL, value_kind TEXT NOT NULL, def BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS facet_values (
    item TEXT NOT NULL, facet TEXT NOT NULL, source TEXT NOT NULL, text TEXT NOT NULL, num REAL,
    rejected INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS facet_values_item ON facet_values (item, source);
CREATE INDEX IF NOT EXISTS facet_values_text ON facet_values (facet, text);
CREATE INDEX IF NOT EXISTS facet_values_num ON facet_values (facet, num);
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

/// The store, in one SQLite database.
#[derive(Debug)]
pub struct SqliteStore {
    conn: Connection,
    settings: Settings,
}

fn encode<T: ToValue>(model: &T) -> Result<Vec<u8>> {
    Ok(wire::to_bytes(&model.to_value()?)?)
}

fn decode<T: FromValue>(bytes: &[u8]) -> Result<T> {
    let value = wire::decode(bytes).map_err(|e| Error::Value(format!("{e:?}")))?;
    Ok(T::from_value(&value)?)
}

/// How long a write waits for another connection's to finish.
const BUSY: Duration = Duration::from_secs(10);

/// `lease` in milliseconds.
fn millis(lease: Duration) -> i64 {
    i64::try_from(lease.as_millis()).unwrap_or(i64::MAX)
}

/// Writes `job` under its id, with its claim columns.
fn write_job(tx: &rusqlite::Transaction<'_>, job: &Job) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO jobs (id, item, task, state, priority, job, node, lease_until) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            job.id,
            job.item,
            job.task,
            job.state,
            job.priority,
            encode(job)?,
            job.node,
            job.lease_until
        ],
    )?;
    Ok(())
}

/// The job `id` when `node` holds it running.
fn held(tx: &rusqlite::Transaction<'_>, id: i64, node: &str) -> Result<Option<Job>> {
    let bytes: Option<Vec<u8>> = tx
        .query_row(
            "SELECT job FROM jobs WHERE id = ? AND state = ? AND node = ?",
            params![id, state::RUNNING, node],
            |row| row.get(0),
        )
        .optional()?;
    bytes.map(|b| decode(&b)).transpose()
}

fn text(value: &str) -> Sql {
    Sql::Text(value.to_string())
}

/// A compiled query: a `SELECT` of item ids and its parameters, in order.
struct Compiled {
    sql: String,
    params: Vec<Sql>,
}

impl SqliteStore {
    /// The store in the database file at `path`, created if missing.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the file cannot be opened or its schema made.
    pub fn open(path: &Path, settings: Settings) -> Result<SqliteStore> {
        // Switching to WAL and making the schema can answer "busy" at once, without waiting, while another
        // connection does the same: the whole opening is tried again until the same deadline a write waits for.
        let deadline = std::time::Instant::now() + BUSY;
        loop {
            match SqliteStore::open_once(path, settings.clone()) {
                Err(Error::Database(rusqlite::Error::SqliteFailure(e, _)))
                    if e.code == rusqlite::ErrorCode::DatabaseBusy
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                opened => return opened,
            }
        }
    }

    fn open_once(path: &Path, settings: Settings) -> Result<SqliteStore> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY)?;
        // Readers do not wait on the writer, and several processes can share the file.
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        SqliteStore::with(conn, settings)
    }

    /// A store in memory, gone when dropped.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when SQLite cannot start.
    pub fn in_memory(settings: Settings) -> Result<SqliteStore> {
        SqliteStore::with(Connection::open_in_memory()?, settings)
    }

    fn with(conn: Connection, settings: Settings) -> Result<SqliteStore> {
        // Another connection's write waits its turn rather than failing at once.
        conn.busy_timeout(BUSY)?;
        // A catalog made before parts, or before claims, lacks columns `CREATE TABLE IF NOT EXISTS`
        // would not add.
        let columns = |table: &str| -> Result<Vec<String>> {
            match conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")) {
                Ok(mut stmt) => Ok(stmt
                    .query_map([], |row| row.get(0))?
                    .collect::<core::result::Result<_, _>>()?),
                Err(_) => Ok(Vec::new()),
            }
        };
        let items = columns("items")?;
        if !items.is_empty() && !items.iter().any(|c| c == "part_layer") {
            conn.execute_batch("ALTER TABLE items ADD COLUMN part_layer TEXT")?;
        }
        let jobs = columns("jobs")?;
        if !jobs.is_empty() && !jobs.iter().any(|c| c == "lease_until") {
            conn.execute_batch(
                "ALTER TABLE jobs ADD COLUMN node TEXT; ALTER TABLE jobs ADD COLUMN lease_until INTEGER;",
            )?;
        }
        conn.execute_batch(SCHEMA)?;
        Ok(SqliteStore { conn, settings })
    }

    /// The options SQLite was compiled with (`ENABLE_FTS5`, `ENABLE_RTREE`, ...).
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the pragma fails.
    pub fn compile_options(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("PRAGMA compile_options")?;
        let options = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(options.collect::<core::result::Result<_, _>>()?)
    }

    /// The `SELECT` of item ids one term matches.
    fn term(&self, t: &Term, params: &mut Vec<Sql>) -> Result<String> {
        let column = match t.facet.as_str() {
            field::TYPE => Some("content_type"),
            field::KIND => Some("item_kind"),
            field::TEMPORALITY => Some("temporality"),
            field::STRUCTURE => Some("structure"),
            field::PART => Some("part_layer"),
            _ => None,
        };
        if let Some(column) = column {
            return self.item_term(column, t, params);
        }
        let facet = text(&t.facet);
        let sql = match t.op.as_str() {
            op::EQ => {
                params.extend([facet, text(&t.value)]);
                "SELECT item FROM effective WHERE facet = ? AND text = ?".to_string()
            }
            op::NE => {
                params.extend([facet, text(&t.value)]);
                "SELECT id FROM items EXCEPT SELECT item FROM effective WHERE facet = ? AND text = ?".to_string()
            }
            op::LT | op::LE | op::GT | op::GE => {
                let number: f64 = t
                    .value
                    .trim()
                    .parse()
                    .map_err(|_| Error::Invalid(format!("'{}' is not a number", t.value)))?;
                params.extend([facet, Sql::Real(number)]);
                format!(
                    "SELECT item FROM effective WHERE facet = ? AND num {} ?",
                    t.op
                )
            }
            op::IN => {
                let values: Vec<&str> = t.value.split(',').map(str::trim).collect();
                params.push(facet);
                params.extend(values.iter().map(|v| text(v)));
                format!(
                    "SELECT item FROM effective WHERE facet = ? AND text IN ({})",
                    vec!["?"; values.len()].join(", ")
                )
            }
            op::UNDER => {
                params.extend([facet, text(&t.value), Sql::Text(under_pattern(&t.value))]);
                r"SELECT item FROM effective WHERE facet = ? AND (text = ? OR text LIKE ? ESCAPE '\')".to_string()
            }
            op::TEXT => {
                params.push(Sql::Text(format!("\"{}\"", t.value.replace('"', "\"\""))));
                let mut sql = "SELECT item FROM texts WHERE texts MATCH ? AND EXISTS (SELECT 1 FROM effective e \
                               WHERE e.item = texts.item AND e.facet = texts.facet AND e.text = texts.body)"
                    .to_string();
                if t.facet != field::ANY_TEXT {
                    params.push(facet);
                    sql.push_str(" AND texts.facet = ?");
                }
                sql
            }
            op::DURING => {
                let (from, to) = span(&t.value)?;
                params.extend([Sql::Integer(to), Sql::Integer(from)]);
                let mut sql =
                    "SELECT item FROM times WHERE start < ? AND COALESCE(stop, start) >= ?"
                        .to_string();
                if t.facet != field::ANY_TIME {
                    params.push(facet);
                    sql.push_str(" AND reason = ?");
                }
                sql
            }
            op::WITHIN => {
                let b = Bounds::parse(&t.value)?;
                params.extend(
                    [
                        b.west, b.east, b.south, b.north, b.west, b.east, b.south, b.north,
                    ]
                    .map(Sql::Real),
                );
                // The R*Tree keeps 32-bit bounds rounded outwards: it narrows, the columns decide.
                let mut sql = "SELECT item FROM places WHERE id IN (SELECT id FROM place_index \
                               WHERE max_lon >= ? AND min_lon <= ? AND max_lat >= ? AND min_lat <= ?) \
                               AND min_lon >= ? AND max_lon <= ? AND min_lat >= ? AND max_lat <= ?"
                    .to_string();
                if t.facet != field::ANY_PLACE {
                    params.push(facet);
                    sql.push_str(" AND reason = ?");
                }
                sql
            }
            op::EXISTS => match t.facet.as_str() {
                field::ANY_TIME => "SELECT item FROM times".to_string(),
                field::ANY_PLACE => "SELECT item FROM places".to_string(),
                _ => {
                    params.extend([facet.clone(), facet.clone(), facet]);
                    "SELECT item FROM effective WHERE facet = ? UNION SELECT item FROM times WHERE reason = ? \
                     UNION SELECT item FROM places WHERE reason = ?"
                        .to_string()
                }
            },
            other => return Err(Error::Invalid(format!("'{other}' is not an operator"))),
        };
        Ok(sql)
    }

    /// A term on one of the item's own columns.
    fn item_term(&self, column: &str, t: &Term, params: &mut Vec<Sql>) -> Result<String> {
        Ok(match t.op.as_str() {
            op::EQ | op::NE => {
                params.push(text(&t.value));
                format!("SELECT id FROM items WHERE {column} {} ?", t.op)
            }
            op::IN => {
                let values: Vec<&str> = t.value.split(',').map(str::trim).collect();
                params.extend(values.iter().map(|v| text(v)));
                format!(
                    "SELECT id FROM items WHERE {column} IN ({})",
                    vec!["?"; values.len()].join(", ")
                )
            }
            op::EXISTS => format!("SELECT id FROM items WHERE {column} IS NOT NULL"),
            other => {
                return Err(Error::Invalid(format!(
                    "'{other}' does not apply to '{}'",
                    t.facet
                )));
            }
        })
    }

    fn compile(&self, q: &Query) -> Result<Compiled> {
        let mut params = Vec::new();
        let mut sql = String::from("SELECT id FROM items");
        for t in &q.all {
            let sub = self.term(t, &mut params)?;
            sql.push_str(&format!(" INTERSECT SELECT * FROM ({sub})"));
        }
        if !q.any.is_empty() {
            let mut subs = Vec::new();
            for t in &q.any {
                subs.push(format!("SELECT * FROM ({})", self.term(t, &mut params)?));
            }
            sql.push_str(&format!(
                " INTERSECT SELECT * FROM ({})",
                subs.join(" UNION ")
            ));
        }
        for t in &q.not {
            let sub = self.term(t, &mut params)?;
            sql.push_str(&format!(" EXCEPT SELECT * FROM ({sub})"));
        }
        Ok(Compiled { sql, params })
    }

    fn exists(&self, sql: &str, params: &[Sql]) -> Result<bool> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        Ok(stmt.query_row(params_from_iter(params), |row| row.get(0))?)
    }
}

fn put_item_in(conn: &Connection, item: &Item) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO items \
         (id, content_type, item_kind, temporality, structure, title, library, parent, hash, part_layer, item) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            item.id,
            item.content_type,
            item.item_kind,
            item.shape.temporality,
            item.shape.structure,
            item.title,
            item.library,
            item.parent,
            item.hash,
            item.part_of.as_ref().map(|p| p.layer.as_str()),
            encode(item)?
        ],
    )?;
    Ok(())
}

/// Removes `id` and what is said about it; its parts first.
fn remove_in(conn: &Connection, id: &str) -> Result<()> {
    let parts: Vec<String> = {
        let mut stmt = conn
            .prepare_cached("SELECT id FROM items WHERE parent = ? AND part_layer IS NOT NULL")?;
        stmt.query_map([id], |row| row.get(0))?
            .collect::<core::result::Result<_, _>>()?
    };
    for part in &parts {
        remove_in(conn, part)?;
    }
    conn.execute(
        "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = ?)",
        [id],
    )?;
    for table in [
        "facet_values",
        "texts",
        "relations",
        "times",
        "places",
        "records",
        "links",
        "stale",
        "jobs",
        "members",
        "user_state",
    ] {
        conn.execute(&format!("DELETE FROM {table} WHERE item = ?"), [id])?;
    }
    conn.execute("DELETE FROM items WHERE id = ?", [id])?;
    Ok(())
}

/// Replaces what `source` said about `item`, inside `tx`.
fn write_layer_in(tx: &Connection, item: &str, source: &str, layer: &Enrichment) -> Result<()> {
    tx.execute(
        "DELETE FROM facet_values WHERE item = ? AND source = ? AND rejected = 0",
        [item, source],
    )?;
    tx.execute(
        "DELETE FROM texts WHERE item = ? AND source = ?",
        [item, source],
    )?;
    for value in &layer.facets {
        let (indexed_text, number) = indexed(&value.value)?;
        let stored = FacetValue {
            source: source.to_string(),
            ..value.clone()
        };
        tx.execute(
            "INSERT INTO facet_values (item, facet, source, text, num, rejected, value) \
                 VALUES (?, ?, ?, ?, ?, 0, ?)",
            params![
                item,
                value.facet,
                source,
                indexed_text,
                number,
                encode(&stored)?
            ],
        )?;
        if number.is_none() {
            tx.execute(
                "INSERT INTO texts (item, facet, source, body) VALUES (?, ?, ?, ?)",
                params![item, value.facet, source, indexed_text],
            )?;
        }
    }
    for entity in &layer.entities {
        tx.execute(
            "INSERT OR REPLACE INTO entities (id, kind, label, entity) VALUES (?, ?, ?, ?)",
            params![entity.id, entity.kind, entity.label, encode(entity)?],
        )?;
    }
    tx.execute(
        "DELETE FROM relations WHERE item = ? AND source = ?",
        [item, source],
    )?;
    for relation in &layer.relations {
        tx.execute(
                "INSERT INTO relations (item, source, from_id, to_id, kind, relation) VALUES (?, ?, ?, ?, ?, ?)",
                params![item, source, relation.from, relation.to, relation.kind, encode(relation)?],
            )?;
    }
    tx.execute(
        "DELETE FROM times WHERE item = ? AND source = ?",
        [item, source],
    )?;
    for time in &layer.times {
        let stored = areyto_api::time::TimeValue {
            source: source.to_string(),
            ..time.clone()
        };
        tx.execute(
                "INSERT INTO times (item, source, reason, start, stop, value) VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    item,
                    source,
                    time.reason,
                    time.start.seconds(),
                    time.end.map(|e| e.seconds()),
                    encode(&stored)?
                ],
            )?;
    }
    tx.execute(
        "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = ? AND source = ?)",
        [item, source],
    )?;
    tx.execute(
        "DELETE FROM places WHERE item = ? AND source = ?",
        [item, source],
    )?;
    for place in &layer.places {
        let b = Bounds::of(&place.geometry)?;
        tx.execute(
            "INSERT INTO places (item, source, reason, min_lat, max_lat, min_lon, max_lon, value) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                item,
                source,
                place.reason,
                b.south,
                b.north,
                b.west,
                b.east,
                encode(place)?
            ],
        )?;
        tx.execute(
                "INSERT INTO place_index (id, min_lon, max_lon, min_lat, max_lat) VALUES (?, ?, ?, ?, ?)",
                params![tx.last_insert_rowid(), b.west, b.east, b.south, b.north],
            )?;
    }
    tx.execute(
        "DELETE FROM stale WHERE item = ? AND source = ?",
        [item, source],
    )?;
    Ok(())
}

impl Store for SqliteStore {
    fn put_item(&mut self, item: &Item) -> Result<()> {
        put_item_in(&self.conn, item)
    }

    fn item(&self, id: &str) -> Result<Option<Item>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT item FROM items WHERE id = ?", [id], |row| {
                row.get(0)
            })
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>> {
        let mut notices = Vec::new();
        for def in defs {
            let existing = self.facet_def(&def.id)?;
            let (filed, notice) = filed_as(type_id, def, existing.as_ref());
            if existing.is_some() && notice.is_none() {
                continue;
            }
            notices.extend(notice);
            let stored = FacetDef {
                id: filed.clone(),
                ..def.clone()
            };
            self.conn.execute(
                "INSERT OR REPLACE INTO facet_defs (id, type_id, value_kind, def) VALUES (?, ?, ?, ?)",
                params![filed, type_id, def.value, encode(&stored)?],
            )?;
        }
        Ok(notices)
    }

    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT def FROM facet_defs WHERE id = ?", [id], |row| {
                row.get(0)
            })
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()> {
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_layer_in(&tx, item, source, layer)?;
        tx.commit()?;
        Ok(())
    }

    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>> {
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before: BTreeMap<String, Option<Selector>> = {
            let mut stmt = tx
                .prepare_cached("SELECT id, item FROM items WHERE parent = ? AND part_layer = ?")?;
            let rows: Vec<(String, Vec<u8>)> = stmt
                .query_map([parent, layer], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<core::result::Result<_, _>>()?;
            rows.into_iter()
                .map(|(id, bytes)| {
                    let item: Item = decode(&bytes)?;
                    Ok((id, item.part_of.map(|o| o.selector)))
                })
                .collect::<Result<_>>()?
        };
        let mut new = Vec::new();
        for (part, values) in parts {
            put_item_in(&tx, part)?;
            write_layer_in(&tx, &part.id, layer, values)?;
            let selector = part.part_of.as_ref().map(|o| o.selector.clone());
            if before.get(&part.id) != Some(&selector) {
                new.push(part.id.clone());
            }
        }
        let kept: BTreeSet<&str> = parts.iter().map(|(p, _)| p.id.as_str()).collect();
        for gone in before.keys().filter(|id| !kept.contains(id.as_str())) {
            remove_in(&tx, gone)?;
        }
        tx.commit()?;
        Ok(new)
    }

    fn parts(&self, item: &str) -> Result<Vec<Item>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT item FROM items WHERE parent = ? AND part_layer IS NOT NULL")?;
        let bytes: Vec<Vec<u8>> = stmt
            .query_map([item], |row| row.get(0))?
            .collect::<core::result::Result<_, _>>()?;
        let mut parts = bytes
            .iter()
            .map(|b| decode::<Item>(b))
            .collect::<Result<Vec<Item>>>()?;
        parts.sort_by_cached_key(|p| {
            let position = p
                .positions
                .first()
                .and_then(|pos| pos.index.parse::<u64>().ok())
                .unwrap_or(u64::MAX);
            let part_of = p.part_of.as_ref();
            let start = part_of.and_then(|o| o.selector.start()).unwrap_or(u64::MAX);
            let key = part_of.map(|o| o.key.clone()).unwrap_or_default();
            // Numbered keys (a person's 1, 2, ... 10) in number order.
            (position, start, key.parse::<u64>().unwrap_or(u64::MAX), key)
        });
        Ok(parts)
    }

    fn remove_item(&mut self, id: &str) -> Result<()> {
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        remove_in(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()> {
        let rejection = FacetValue {
            facet: facet.to_string(),
            value: Value::from(value),
            source: source.to_string(),
            ..FacetValue::default()
        };
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM facet_values WHERE item = ? AND facet = ? AND text = ? AND source = ? AND rejected = 1",
            [item, facet, value, source],
        )?;
        tx.execute(
            "INSERT INTO facet_values (item, facet, source, text, num, rejected, value) VALUES (?, ?, ?, ?, NULL, 1, ?)",
            params![item, facet, source, value, encode(&rejection)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn values(&self, item: &str) -> Result<Vec<FacetValue>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT value FROM effective WHERE item = ? ORDER BY facet, text, source",
        )?;
        let rows = stmt.query_map([item], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| decode(&bytes?)).collect()
    }

    fn query(&self, query: &Query) -> Result<QueryResult> {
        let q = self.compile(query)?;
        let ids: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare_cached(&format!("SELECT id FROM ({}) ORDER BY id", q.sql))?;
            let rows = stmt.query_map(params_from_iter(&q.params), |row| row.get(0))?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        let counts: Vec<FacetCount> = {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT facet, text, COUNT(DISTINCT item) FROM effective WHERE item IN ({}) \
                 GROUP BY facet, text ORDER BY facet, text",
                q.sql
            ))?;
            let rows = stmt.query_map(params_from_iter(&q.params), |row| {
                Ok(FacetCount {
                    facet: row.get(0)?,
                    value: row.get(1)?,
                    count: row.get::<_, i64>(2)?.unsigned_abs(),
                })
            })?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        let has = |table: &str| {
            self.exists(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM {table} WHERE item IN ({}))",
                    q.sql
                ),
                &q.params,
            )
        };
        Ok(QueryResult {
            ids,
            counts,
            views: views::applicable(has("places")?, has("times")?, has("relations")?),
        })
    }

    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>> {
        if zoom > self.settings.max_zoom {
            return Err(Error::Invalid(format!(
                "zoom {zoom} is past the store's max_zoom of {}",
                self.settings.max_zoom
            )));
        }
        let q = self.compile(query)?;
        let (width, height) = cell(zoom);
        let last = i64::from((1u32 << zoom) - 1);
        let mut params = vec![
            Sql::Real(width),
            Sql::Integer(last),
            Sql::Real(height),
            Sql::Integer(last),
        ];
        params.extend(q.params);
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT MIN(CAST((lon + 180.0) / ? AS INTEGER), ?) AS x, MIN(CAST((lat + 90.0) / ? AS INTEGER), ?) AS y, \
             COUNT(DISTINCT item), AVG(lat), AVG(lon) FROM (SELECT item, (min_lat + max_lat) / 2 AS lat, \
             (min_lon + max_lon) / 2 AS lon FROM places WHERE item IN ({})) GROUP BY x, y ORDER BY x, y",
            q.sql
        ))?;
        let rows = stmt.query_map(params_from_iter(&params), |row| {
            Ok(Cluster {
                x: u32::try_from(row.get::<_, i64>(0)?).unwrap_or_default(),
                y: u32::try_from(row.get::<_, i64>(1)?).unwrap_or_default(),
                count: row.get::<_, i64>(2)?.unsigned_abs(),
                lat: row.get(3)?,
                lon: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<core::result::Result<_, _>>()?)
    }

    fn lines(&self, query: &Query) -> Result<Vec<Line>> {
        let q = self.compile(query)?;
        let mut params = vec![
            text(place_reason::HOST),
            text(place_reason::SOURCE),
            text(place_reason::DESTINATION),
        ];
        params.extend(q.params.iter().cloned());
        let places: Vec<PlaceValue> = {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT value FROM places WHERE reason IN (?, ?, ?) AND item IN ({}) ORDER BY id",
                q.sql
            ))?;
            let rows = stmt.query_map(params_from_iter(&params), |row| row.get::<_, Vec<u8>>(0))?;
            rows.map(|bytes| decode(&bytes?)).collect::<Result<_>>()?
        };
        let mut params = vec![text(relation::TALKED_TO)];
        params.extend(q.params);
        let relations: Vec<(String, Relation)> = {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT item, relation FROM relations WHERE kind = ? AND item IN ({}) ORDER BY item, source, rowid",
                q.sql
            ))?;
            let rows = stmt.query_map(params_from_iter(&params), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?;
            rows.map(|row| {
                let (item, bytes) = row?;
                Ok((item, decode(&bytes)?))
            })
            .collect::<Result<_>>()?
        };
        Ok(lines(&places, &relations))
    }

    fn places(&self, item: &str) -> Result<Vec<PlaceValue>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM places WHERE item = ? ORDER BY id")?;
        let rows = stmt.query_map(params![item], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| decode(&bytes?)).collect()
    }

    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>> {
        let mut q = self.compile(query)?;
        let mut sql = format!(
            "SELECT item, start, COALESCE(stop, start) FROM times WHERE item IN ({})",
            q.sql
        );
        if let Some(reason) = reason {
            sql.push_str(" AND reason = ?");
            q.params.push(text(reason));
        }
        let spans: Vec<(String, i64, i64)> = {
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(&q.params), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        histogram(&spans, unit, self.settings.max_buckets)
    }

    fn graph(&self, query: &Query) -> Result<Graph> {
        let q = self.compile(query)?;
        let edges: Vec<Relation> = {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT relation FROM relations WHERE item IN ({}) ORDER BY item, source, rowid",
                q.sql
            ))?;
            let rows =
                stmt.query_map(params_from_iter(&q.params), |row| row.get::<_, Vec<u8>>(0))?;
            rows.map(|bytes| decode(&bytes?)).collect::<Result<_>>()?
        };
        let ids: BTreeSet<&str> = edges
            .iter()
            .flat_map(|e| [e.from.as_str(), e.to.as_str()])
            .collect();
        let mut nodes = Vec::new();
        let mut stmt = self
            .conn
            .prepare_cached("SELECT entity FROM entities WHERE id = ?")?;
        for id in ids {
            let bytes: Option<Vec<u8>> = stmt.query_row([id], |row| row.get(0)).optional()?;
            if let Some(bytes) = bytes {
                nodes.push(decode::<Entity>(&bytes)?);
            }
        }
        Ok(Graph { nodes, edges })
    }

    fn put_collection(&mut self, collection: &Collection) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO collections (id, collection) VALUES (?, ?)",
            params![collection.id, encode(collection)?],
        )?;
        Ok(())
    }

    fn collection(&self, id: &str) -> Result<Option<Collection>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT collection FROM collections WHERE id = ?",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()> {
        let collection = self
            .collection(id)?
            .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?;
        if collection.query.is_some() {
            return Err(Error::Invalid(format!(
                "'{id}' is a smart collection: its query chooses its members"
            )));
        }
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM members WHERE collection = ?", [id])?;
        for (position, item) in items.iter().enumerate() {
            tx.execute(
                "INSERT INTO members (collection, position, item) VALUES (?, ?, ?)",
                params![id, i64::try_from(position).unwrap_or(i64::MAX), item],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn collection_items(&self, id: &str) -> Result<Vec<String>> {
        let collection = self
            .collection(id)?
            .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?;
        if let Some(query) = &collection.query {
            return Ok(self.query(query)?.ids);
        }
        let order = if collection.ordered {
            "position"
        } else {
            "item"
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT item FROM members WHERE collection = ? ORDER BY {order}"
        ))?;
        let rows = stmt.query_map([id], |row| row.get(0))?;
        Ok(rows.collect::<core::result::Result<_, _>>()?)
    }

    fn entries(&self, source: &str) -> Result<Vec<EntryRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, stamp, item, gone FROM entries WHERE source = ? ORDER BY key",
        )?;
        let rows = stmt.query_map([source], |row| {
            Ok(EntryRow {
                source: source.to_string(),
                key: row.get(0)?,
                stamp: row.get(1)?,
                item: row.get(2)?,
                gone: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<core::result::Result<_, _>>()?)
    }

    fn put_entry(&mut self, entry: &EntryRow) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO entries (source, key, stamp, item, gone) VALUES (?, ?, ?, ?, ?)",
            params![entry.source, entry.key, entry.stamp, entry.item, entry.gone],
        )?;
        Ok(())
    }

    fn put_record(&mut self, item: &str, layer: &str, record: &Record) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO records (item, layer, record) VALUES (?, ?, ?)",
            params![item, layer, encode(record)?],
        )?;
        Ok(())
    }

    fn records(&self, item: &str) -> Result<Vec<(String, Record)>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT layer, record FROM records WHERE item = ? ORDER BY layer")?;
        let rows = stmt.query_map([item], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        rows.map(|row| {
            let (layer, bytes) = row?;
            Ok((layer, decode(&bytes)?))
        })
        .collect()
    }

    fn put_link(&mut self, link: &MetaLink) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO links (item, provider, link) VALUES (?, ?, ?)",
            params![link.item, link.provider, encode(link)?],
        )?;
        Ok(())
    }

    fn links(&self, item: &str) -> Result<Vec<MetaLink>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT link FROM links WHERE item = ? ORDER BY provider")?;
        let rows = stmt.query_map([item], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| decode(&bytes?)).collect()
    }

    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()> {
        let sql = if stale {
            "INSERT OR IGNORE INTO stale (item, source) VALUES (?, ?)"
        } else {
            "DELETE FROM stale WHERE item = ? AND source = ?"
        };
        self.conn.execute(sql, [item, source])?;
        Ok(())
    }

    fn stale(&self, item: &str) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT source FROM stale WHERE item = ? ORDER BY source")?;
        let rows = stmt.query_map([item], |row| row.get(0))?;
        Ok(rows.collect::<core::result::Result<_, _>>()?)
    }

    fn put_job(&mut self, job: &Job) -> Result<i64> {
        // Immediate: a deferred transaction that reads first cannot wait out another connection's write.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = if job.id == 0 {
            tx.execute(
                "INSERT INTO jobs (item, task, state, priority, job) VALUES (?, ?, ?, ?, x'')",
                params![job.item, job.task, job.state, job.priority],
            )?;
            tx.last_insert_rowid()
        } else {
            job.id
        };
        write_job(&tx, &Job { id, ..job.clone() })?;
        tx.commit()?;
        Ok(id)
    }

    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT job FROM jobs WHERE ?1 IS NULL OR state = ?1 ORDER BY priority DESC, id",
        )?;
        let rows = stmt.query_map([state], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| decode(&bytes?)).collect()
    }

    fn job(&self, id: i64) -> Result<Option<Job>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT job FROM jobs WHERE id = ?", [id], |row| row.get(0))
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn duplicates(&self) -> Result<Vec<Vec<String>>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT hash, id FROM items WHERE hash IN \
             (SELECT hash FROM items WHERE hash IS NOT NULL GROUP BY hash HAVING COUNT(*) > 1) ORDER BY hash, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for row in rows {
            let (hash, id) = row?;
            match groups.last_mut() {
                Some((last, ids)) if *last == hash => ids.push(id),
                _ => groups.push((hash, vec![id])),
            }
        }
        let mut groups: Vec<Vec<String>> = groups.into_iter().map(|(_, ids)| ids).collect();
        groups.sort();
        Ok(groups)
    }

    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO playlists (id, playlist) VALUES (?, ?)",
            params![playlist.id, encode(playlist)?],
        )?;
        Ok(())
    }

    fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT playlist FROM playlists WHERE id = ?", [id], |row| {
                row.get(0)
            })
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn put_user_state(&mut self, state: &UserState) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO user_state (person, item, state) VALUES (?, ?, ?)",
            params![state.person, state.item, encode(state)?],
        )?;
        Ok(())
    }

    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT state FROM user_state WHERE person = ? AND item = ?",
                [person, item],
                |row| row.get(0),
            )
            .optional()?;
        bytes.map(|b| decode(&b)).transpose()
    }

    fn put_audit(&mut self, line: &AuditLine) -> Result<()> {
        self.conn.execute(
            "INSERT INTO audit (item, line) VALUES (?, ?)",
            params![line.item, encode(line)?],
        )?;
        Ok(())
    }

    fn audit(&self, item: Option<&str>) -> Result<Vec<AuditLine>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT line FROM audit WHERE ?1 IS NULL OR item = ?1 ORDER BY id")?;
        let rows: Vec<Vec<u8>> = stmt
            .query_map([item], |row| row.get(0))?
            .collect::<core::result::Result<_, _>>()?;
        rows.iter().map(|b| decode(b)).collect()
    }

    fn put_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (family, id, value) VALUES (?, ?, ?)",
            params![family, id, wire::to_bytes(value)?],
        )?;
        Ok(())
    }

    fn setting(&self, family: &str, id: &str) -> Result<Option<Value>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE family = ? AND id = ?")?;
        let bytes: Option<Vec<u8>> = stmt
            .query_row(params![family, id], |row| row.get(0))
            .optional()?;
        bytes
            .map(|b| wire::decode(&b).map_err(|e| Error::Value(format!("{e:?}"))))
            .transpose()
    }

    fn settings(&self, family: &str) -> Result<Vec<(String, Value)>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, value FROM settings WHERE family = ? ORDER BY id")?;
        let rows: Vec<(String, Vec<u8>)> = stmt
            .query_map([family], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<core::result::Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, b)| {
                wire::decode(&b)
                    .map(|v| (id, v))
                    .map_err(|e| Error::Value(format!("{e:?}")))
            })
            .collect()
    }

    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool> {
        let gone = self.conn.execute(
            "DELETE FROM settings WHERE family = ? AND id = ?",
            params![family, id],
        )?;
        Ok(gone > 0)
    }

    fn put_node(&mut self, node: &Node) -> Result<()> {
        let node = Node {
            seen: Some(now_ms()),
            ..node.clone()
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO nodes (id, node) VALUES (?, ?)",
            params![node.id, encode(&node)?],
        )?;
        Ok(())
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT node FROM nodes ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|bytes| decode(&bytes?)).collect()
    }

    fn claim(
        &mut self,
        node: &Node,
        lease: Duration,
        limit: usize,
        idle: bool,
    ) -> Result<Vec<Job>> {
        let now = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let lapsed: Vec<Vec<u8>> = {
            let mut stmt = tx.prepare_cached(
                "SELECT job FROM jobs WHERE state = ? AND (lease_until IS NULL OR lease_until < ?)",
            )?;
            let rows = stmt.query_map(params![state::RUNNING, now], |row| row.get(0))?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        for bytes in lapsed {
            let mut job: Job = decode(&bytes)?;
            job.state = state::QUEUED.to_string();
            job.node = None;
            job.lease_until = None;
            write_job(&tx, &job)?;
        }
        let busy: BTreeSet<(String, String)> = {
            let mut stmt =
                tx.prepare_cached("SELECT item, task FROM jobs WHERE state IN (?, ?)")?;
            let rows = stmt.query_map(params![state::QUEUED, state::RUNNING], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        let queued: Vec<Vec<u8>> = {
            let mut stmt = tx.prepare_cached(
                "SELECT job FROM jobs WHERE state = ? ORDER BY priority DESC, id",
            )?;
            let rows = stmt.query_map([state::QUEUED], |row| row.get(0))?;
            rows.collect::<core::result::Result<_, _>>()?
        };
        let mut claimed = Vec::new();
        for bytes in queued {
            if claimed.len() >= limit {
                break;
            }
            let mut job: Job = decode(&bytes)?;
            let waits = job
                .requires
                .iter()
                .any(|task| busy.contains(&(job.item.clone(), task.clone())));
            if (job.priority <= priority::IDLE && !idle) || waits || !node.meets(&job.needs) {
                continue;
            }
            job.state = state::RUNNING.to_string();
            job.node = Some(node.id.clone());
            job.lease_until = Some(now.saturating_add(millis(lease)));
            job.attempts += 1;
            write_job(&tx, &job)?;
            claimed.push(job);
        }
        tx.commit()?;
        Ok(claimed)
    }

    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(mut job) = held(&tx, id, node)? else {
            return Ok(false);
        };
        job.lease_until = Some(now_ms().saturating_add(millis(lease)));
        write_job(&tx, &job)?;
        tx.commit()?;
        Ok(true)
    }

    fn finish(&mut self, job: &Job, node: &str) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if held(&tx, job.id, node)?.is_none() {
            return Ok(false);
        }
        let ended = Job {
            node: Some(node.to_string()),
            lease_until: None,
            ..job.clone()
        };
        write_job(&tx, &ended)?;
        tx.commit()?;
        Ok(true)
    }

    fn hold_lease(&mut self, name: &str, holder: &str, ttl: Duration, take: bool) -> Result<bool> {
        let now = now_ms();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: Option<(String, i64)> = tx
            .query_row(
                "SELECT holder, until FROM leases WHERE name = ?",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let holds = match current {
            Some((by, _)) if by == holder => true,
            Some((_, until)) => take && until < now,
            None => take,
        };
        if holds {
            tx.execute(
                "INSERT OR REPLACE INTO leases (name, holder, until) VALUES (?, ?, ?)",
                params![name, holder, now.saturating_add(millis(ttl))],
            )?;
            tx.commit()?;
        }
        Ok(holds)
    }

    fn release_lease(&mut self, name: &str, holder: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM leases WHERE name = ? AND holder = ?",
            params![name, holder],
        )?;
        Ok(())
    }

    fn lease_holder(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT holder FROM leases WHERE name = ? AND until >= ?",
                params![name, now_ms()],
                |row| row.get(0),
            )
            .optional()?)
    }
}
