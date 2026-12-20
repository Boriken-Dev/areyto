//! The store in SQL, on SQLite or PostgreSQL through one [`Database`]: typed columns for facet values, full-text
//! search for text, a spatial index for places.
//!
//! Items, entities, relations, places, links, people's state, stale marks, collections and their members, nodes,
//! playlists, settings, facet definitions, people's records, entries, the audit, leases, facet values and times are
//! kept through coqui-db's records, their models' fields as typed columns. Jobs, providers' records and events are
//! kept in SQL, each model whole beside its indexed columns in Guatiao's wire encoding, so what is read back is what
//! was written. A query compiles to one compound `SELECT` of item ids (`INTERSECT` for `all`, `UNION`
//! within `any`,
//! `EXCEPT` for `not`), which the counts, views, clusters, histogram and graph reuse as a subquery. A statement is
//! written once where both databases read it alike; text search, places, clusters and row locks differ by dialect.

use alloc::collections::{BTreeMap, BTreeSet};
use core::any::Any;
use core::time::Duration;
use std::path::Path;

use areyto_api::facets::{FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::{FromValue, ToValue, Value, Walk};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record};
use areyto_api::names::{place_reason, relation};
use areyto_api::place::PlaceValue;
use coqui_db::records::{self, Filter, Order, RecordTx, Stored};
use coqui_db::{
    Database, Dialect, ErrorKind, Location, Row, Schema, Text, Transaction, Value as Sql,
};

use crate::collections::Collection;
use crate::entities::Graph;
use crate::facets::{UNDER_ESCAPE, filed_as, indexed, under_pattern};
use crate::jobs::{Job, priority, state};
use crate::model::Item;
use crate::nodes::Node;
use crate::pair::MetaLink;
use crate::places::{Bounds, Cluster, Line, cell, lines};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::{Query, Term, field, op};
use crate::state::UserState;
use crate::store::tables::{
    self, AUDIT_ID, AccessRevision, AccessRow, LeaseRow, Member, PlaceRow, ROW_ID, RelationRow,
    Setting, StaleRow, Tables, TimeRow, ValueRow, column, rejected,
};
use crate::store::{
    AccessChange, AccessRecord, AccessRecords, EVENTS_CHANNEL, EntryRow, EventRow, FacetCount,
    Listener, QueryResult, Store, postgres, sqlite,
};
use crate::times::{Bucket, histogram, span};
use crate::{Error, Result, Settings, views, wire};

/// How long a SQLite write waits for another connection's to finish.
pub(crate) const BUSY: Duration = Duration::from_secs(10);

/// The table that records the SQL schema's version.
pub(crate) const VERSION_TABLE: &str = "catalog_version";

/// How many times an audit line is numbered again when another connection took its number first.
const AUDIT_TRIES: usize = 16;

/// The store, in one SQLite file, in memory, or on a PostgreSQL server.
pub struct SqlStore {
    // Dropped before `held`: a test's schema outlives the connections to it.
    records: records::Store,
    tables: Tables,
    dialect: Dialect,
    settings: Settings,
    held: Vec<Box<dyn Any + Send>>,
}

impl core::fmt::Debug for SqlStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SqlStore")
            .field("location", &self.records.database().map(Database::location))
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// Statement parameters from anything a [`Sql`] value is made from.
macro_rules! params {
    ($($value:expr),* $(,)?) => { &[$(Sql::from($value)),*] };
}

fn encode<T: ToValue>(model: &T) -> Result<Sql> {
    Ok(Sql::Bytes(wire::encode(&model.to_value()?)?))
}

fn decode<T: FromValue>(bytes: &[u8]) -> Result<T> {
    Ok(T::from_value(&decode_value(bytes)?)?)
}

fn decode_value(bytes: &[u8]) -> Result<Value> {
    wire::decode(bytes)
}

/// The model kept whole in column `index`.
fn decoded<T: FromValue>(row: &Row, index: usize) -> Result<T> {
    decode(&row.bytes(index)?)
}

/// The model the first row holds in its first column, if any row.
fn one<T: FromValue>(tx: &mut Transaction<'_>, sql: &str, params: &[Sql]) -> Result<Option<T>> {
    tx.query_opt(sql, params)?
        .map(|row| decoded(&row, 0))
        .transpose()
}

/// The models every row holds in its first column.
fn all<T: FromValue>(tx: &mut Transaction<'_>, sql: &str, params: &[Sql]) -> Result<Vec<T>> {
    tx.query(sql, params)?
        .iter()
        .map(|row| decoded(row, 0))
        .collect()
}

/// The first column of every row, as text.
fn texts(tx: &mut Transaction<'_>, sql: &str, params: &[Sql]) -> Result<Vec<String>> {
    tx.query(sql, params)?
        .iter()
        .map(|row| Ok(row.text(0)?))
        .collect()
}

/// `lease` in milliseconds.
fn millis(lease: Duration) -> i64 {
    i64::try_from(lease.as_millis()).unwrap_or(i64::MAX)
}

/// The database's clock in milliseconds since the Unix epoch: claims and leases are judged on one clock however many
/// hosts share the catalog.
fn now_ms(tx: &mut Transaction<'_>) -> Result<i64> {
    // Truncated to the millisecond, as `lease_until` and `until` are kept.
    Ok((tx.now()? * 1000.0) as i64)
}

/// `sql` with each `?` numbered `$1`, `$2`, ... in order: a compiled query's statement is put together from pieces,
/// each pushing its parameters in the order its text names them.
fn numbered(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len() + 16);
    let mut n = 0;
    for c in sql.chars() {
        if c == '?' {
            n += 1;
            out.push_str(&format!("${n}"));
        } else {
            out.push(c);
        }
    }
    out
}

/// An `INSERT` of `columns` that replaces the row with the same `keys`.
fn upsert(table: &str, keys: &[&str], columns: &[&str]) -> String {
    let values: Vec<String> = (1..=columns.len()).map(|n| format!("${n}")).collect();
    let set: Vec<String> = columns
        .iter()
        .filter(|c| !keys.contains(c))
        .map(|c| format!("{c} = excluded.{c}"))
        .collect();
    let action = if set.is_empty() {
        "NOTHING".to_string()
    } else {
        format!("UPDATE SET {}", set.join(", "))
    };
    format!(
        "INSERT INTO {table} ({}) VALUES ({}) ON CONFLICT ({}) DO {action}",
        columns.join(", "),
        values.join(", "),
        keys.join(", ")
    )
}

/// How a statement keeps the rows it read from other writers until it commits. SQLite's IMMEDIATE transaction holds
/// the whole database's write lock already.
fn row_lock(dialect: Dialect) -> &'static str {
    if dialect == Dialect::Sqlite {
        ""
    } else {
        " FOR UPDATE"
    }
}

/// As [`row_lock`], passing over rows another transaction holds rather than waiting for them.
fn skip_locked(dialect: Dialect) -> &'static str {
    if dialect == Dialect::Sqlite {
        ""
    } else {
        " FOR UPDATE SKIP LOCKED"
    }
}

fn event_row(row: &Row) -> Result<EventRow> {
    Ok(EventRow {
        id: row.int(0)?,
        audience: row.text(1)?,
        event: decode_value(&row.bytes(2)?)?,
        at: row.int(3)?,
    })
}

/// The store's SQL schema on both databases: the tables records do not keep.
fn schema() -> Result<Schema> {
    Ok(Schema::builder(VERSION_TABLE, 6)
        .label("areyto-core")
        .objects(
            Text::new()
                .sqlite(sqlite::SCHEMA)
                .postgres(postgres::SCHEMA),
        )
        // Version 2 keeps people's records in the catalog (`access_records`, `access_revisions`), which opening
        // makes as missing tables; the version itself keeps a build that does not know them from opening it.
        .step(2, Text::new().shared(""))
        // Version 3 keeps an event as wire bytes. Events are kept an hour at most, so those kept as JSON text are
        // dropped rather than converted; PostgreSQL keeps the id sequence, which listeners number events by.
        .step(
            3,
            Text::new()
                .sqlite(sqlite::EVENTS_AS_BYTES)
                .postgres(postgres::EVENTS_AS_BYTES),
        )
        // Version 4 finds SQLite's texts through `text_rows`, which opening makes and fills; the version keeps a build
        // that writes texts without it from opening the catalog.
        .step(4, Text::new().shared(""))
        // Version 5 keeps nodes, playlists, settings, facet definitions, people's records, entries, the audit and
        // collections as records, which copy each such table of blobs into columns as the catalog opens. A catalog
        // older than one of those tables gains it empty here, so every copy finds its table; the version keeps a
        // build that reads the blobs from opening the catalog.
        .step(
            5,
            Text::new()
                .sqlite(tables::SQLITE_BLOBS)
                .postgres(tables::POSTGRES_BLOBS),
        )
        // Version 6 keeps items, entities, relations, places, links, people's state, stale marks, collections'
        // members, leases, facet values and times as records, copied into columns the same way; a catalog older than
        // one of them gains it empty here, and facet values and times gain the number they are copied under.
        .step(
            6,
            Text::new().sqlite(sqlite::MOVED).postgres(postgres::MOVED),
        )
        .build()?)
}

/// The records of `stored`, in order.
fn rows<T>(stored: Vec<Stored<T>>) -> Vec<T> {
    stored.into_iter().map(|s| s.row).collect()
}

/// Whether `error` is records' answer for a key already held, or a row changed since read.
fn is_conflict(error: &coqui_db::Error) -> bool {
    error.kind() == ErrorKind::Conflict
}

/// A revision as kept: a `BIGINT` that only grows from 0.
fn revision(kept: i64) -> u64 {
    u64::try_from(kept).unwrap_or(0)
}

/// The revision of `kind` as `tx` sees it; 0 when it was never written.
fn access_revision_in(tx: &mut RecordTx<'_>, t: &Tables, kind: &str) -> Result<u64> {
    Ok(tx
        .get(&t.access_revisions, &[Sql::from(kind)])?
        .map_or(0, |stored| revision(stored.row.revision)))
}

/// Every record of `kind` as `tx` sees it, by key.
fn access_records_in(tx: &mut RecordTx<'_>, t: &Tables, kind: &str) -> Result<Vec<AccessRecord>> {
    Ok(rows(tx.find(
        &t.access_records,
        &Filter::eq("kind", kind),
        &Order::by_key(),
        usize::MAX,
    )?)
    .into_iter()
    .map(|row| AccessRecord {
        key: row.key,
        record: row.record,
    })
    .collect())
}

/// The largest audit line number kept; 0 when none is.
fn last_audit(tx: &mut RecordTx<'_>, t: &Tables) -> Result<i64> {
    let last = tx.find(&t.audit, &Filter::all(), &Order::desc(AUDIT_ID), 1)?;
    Ok(match last.first().and_then(|stored| stored.key.first()) {
        Some(Sql::Int(id)) => *id,
        _ => 0,
    })
}

/// Runs `work` in SQL inside the records' transaction `tx`, so it commits or rolls back with the records: what the
/// tables kept in SQL are written and read through. A database error goes back through `tx`, so a write the database
/// asks to run again runs again.
fn in_sql<T>(
    tx: &mut RecordTx<'_>,
    work: impl FnOnce(&mut Transaction<'_>) -> Result<T>,
) -> Result<T> {
    let mut stopped = None;
    let done = tx.sql(|sql| match work(sql) {
        Ok(answer) => Ok(Some(answer)),
        Err(Error::Database(e)) => Err(e),
        Err(e) => {
            stopped = Some(e);
            Ok(None)
        }
    })?;
    match (done, stopped) {
        (Some(answer), _) => Ok(answer),
        (None, Some(e)) => Err(e),
        (None, None) => Err(Error::Invalid("SQL work answered nothing".to_string())),
    }
}

/// The database's clock in milliseconds since the Unix epoch, as [`now_ms`], read in a records transaction.
fn now_ms_in(tx: &mut RecordTx<'_>) -> Result<i64> {
    Ok((tx.now()? * 1000.0) as i64)
}

/// The rows of `item` and `source`.
fn of_layer(item: &str, source: &str) -> Filter {
    Filter::eq("item", item).and(Filter::eq("source", source))
}

/// The facet values `source` wrote of `item`; its rejections are not among them.
fn values_of_layer(item: &str, source: &str) -> Filter {
    Filter::eq("item", item)
        .and(Filter::eq(column::VALUE_SOURCE, source))
        .and(Filter::eq("rejected", false))
}

/// The items `q` answers, as a filter on a table's `item` column.
fn answered(q: &Compiled) -> Filter {
    Filter::in_select("item", &numbered(&q.sql), q.params.iter().cloned())
}

/// The `SELECT` of the ids of `parent`'s parts.
fn parts_of() -> String {
    format!(
        "SELECT id FROM items WHERE parent = $1 AND {} IS NOT NULL",
        column::PART_LAYER
    )
}

/// Why [`SqlStore::update_access`] stopped: the store, or the caller's decision.
enum Stopped<E> {
    Store(Error),
    Decided(E),
}

impl<E> From<coqui_db::Error> for Stopped<E> {
    fn from(e: coqui_db::Error) -> Stopped<E> {
        Stopped::Store(Error::from(e))
    }
}

impl<E> From<Error> for Stopped<E> {
    fn from(e: Error) -> Stopped<E> {
        Stopped::Store(e)
    }
}

/// Writes `job` under its id, with its claim columns.
fn write_job(tx: &mut Transaction<'_>, job: &Job) -> Result<()> {
    tx.execute(
        &upsert(
            "jobs",
            &["id"],
            &[
                "id",
                "item",
                "task",
                "state",
                "priority",
                "job",
                "node",
                "lease_until",
            ],
        ),
        &[
            Sql::from(job.id),
            Sql::from(job.item.as_str()),
            Sql::from(job.task.as_str()),
            Sql::from(job.state.as_str()),
            Sql::from(job.priority),
            encode(job)?,
            Sql::from(job.node.as_deref()),
            Sql::from(job.lease_until),
        ],
    )?;
    Ok(())
}

/// Writes `job` over its row only while that row is still in state `was`; whether it was.
fn update_job_if(tx: &mut Transaction<'_>, job: &Job, was: &str) -> Result<bool> {
    let changed = tx.execute(
        "UPDATE jobs SET item = $2, task = $3, state = $4, priority = $5, job = $6, node = $7, lease_until = $8 \
         WHERE id = $1 AND state = $9",
        &[
            Sql::from(job.id),
            Sql::from(job.item.as_str()),
            Sql::from(job.task.as_str()),
            Sql::from(job.state.as_str()),
            Sql::from(job.priority),
            encode(job)?,
            Sql::from(job.node.as_deref()),
            Sql::from(job.lease_until),
            Sql::from(was),
        ],
    )?;
    Ok(changed > 0)
}

/// The job `id` when `node` holds it running, its row kept from other writers until the transaction ends.
fn held(tx: &mut Transaction<'_>, id: i64, node: &str) -> Result<Option<Job>> {
    let sql = format!(
        "SELECT job FROM jobs WHERE id = $1 AND state = $2 AND node = $3{}",
        row_lock(tx.dialect())
    );
    one(tx, &sql, params![id, state::RUNNING, node])
}

fn text(value: &str) -> Sql {
    Sql::Text(value.to_string())
}

/// A compiled query: a `SELECT` of item ids with `?` placeholders, and its parameters in order.
struct Compiled {
    sql: String,
    params: Vec<Sql>,
}

/// Runs `sql`, written with `?` placeholders, with `params` in order.
fn run(tx: &mut Transaction<'_>, sql: &str, params: &[Sql]) -> Result<Vec<Row>> {
    Ok(tx.query(&numbered(sql), params)?)
}

impl SqlStore {
    /// The store at `location`: `sqlite:PATH` (created if missing), `sqlite::memory:`, or `postgres://...`.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the location is malformed, its database's feature was not built (`sqlite`,
    /// `postgres`), it cannot be reached, or its schema cannot be made or is newer than this build's.
    pub fn connect(location: &str, settings: Settings) -> Result<SqlStore> {
        SqlStore::at(Location::parse(location)?, None, settings)
    }

    /// As [`SqlStore::connect`], logging in with `password` when the location names none (a password kept in a file
    /// of its own rather than in the location).
    ///
    /// # Errors
    ///
    /// As [`SqlStore::connect`].
    pub fn connect_with_password(
        location: &str,
        password: Option<&str>,
        settings: Settings,
    ) -> Result<SqlStore> {
        SqlStore::at(Location::parse(location)?, password, settings)
    }

    /// The store in the SQLite file at `path`, created if missing.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the file cannot be opened or its schema made.
    pub fn open(path: &Path, settings: Settings) -> Result<SqlStore> {
        SqlStore::at(
            Location::parse(&format!("sqlite://{}", path.display()))?,
            None,
            settings,
        )
    }

    /// A SQLite store in memory, gone when dropped.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when SQLite cannot start.
    pub fn in_memory(settings: Settings) -> Result<SqlStore> {
        SqlStore::at(Location::parse("sqlite::memory:")?, None, settings)
    }

    fn at(location: Location, password: Option<&str>, settings: Settings) -> Result<SqlStore> {
        if location
            .sqlite_path()
            .is_some_and(|path| path != ":memory:")
        {
            sqlite::add_missing(&location)?;
        }
        let mut builder = Database::builder(location)
            .busy_timeout(BUSY)
            .schema(schema()?);
        if let Some(password) = password {
            builder = builder.password(password);
        }
        let db = builder.open()?;
        let dialect = db.dialect();
        let tables = Tables::new();
        let records = records::Store::with_database(db, &tables.schema()?)?;
        Ok(SqlStore {
            records,
            tables,
            dialect,
            settings,
            held: Vec::new(),
        })
    }

    /// The database, for the tables kept in SQL and the query's statements.
    fn db(&self) -> Result<&Database> {
        self.records
            .database()
            .ok_or_else(|| Error::Invalid("the catalog's records are kept outside SQL".to_string()))
    }

    /// The database the store is in.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// The options SQLite was compiled with (`ENABLE_FTS5`, `ENABLE_RTREE`, ...); none on PostgreSQL.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the pragma fails.
    pub fn compile_options(&self) -> Result<Vec<String>> {
        if self.dialect() != Dialect::Sqlite {
            return Ok(Vec::new());
        }
        self.db()?
            .read(|tx| texts(tx, "PRAGMA compile_options", &[]))
    }

    /// Keeps `event`, in the wire encoding, for whoever reads the catalog's events, heard by `audience` (as the
    /// caller encodes it), and answers its id. On PostgreSQL the id is announced on [`EVENTS_CHANNEL`] in the same
    /// transaction, so a listener hears it once the row can be read.
    ///
    /// # Errors
    ///
    /// [`Error::Value`] when the event has no Guatiao value, [`Error::Database`] when it cannot be written.
    pub fn put_event<T: Walk + ?Sized>(&mut self, audience: &str, event: &T) -> Result<i64> {
        let event = wire::encode(event)?;
        self.db()?.write(|tx| {
            let at = now_ms(tx)?;
            let id = tx
                .query_opt(
                    "INSERT INTO events (audience, event, at) VALUES ($1, $2, $3) RETURNING id",
                    &[Sql::from(audience), Sql::Bytes(event), Sql::from(at)],
                )?
                .ok_or_else(|| Error::Value("the event was kept without an id".to_string()))?
                .int(0)?;
            if tx.dialect().supports_listen() {
                tx.notify(EVENTS_CHANNEL, &id.to_string())?;
            }
            Ok(id)
        })
    }

    /// The event `id`, while kept.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read.
    pub fn event(&self, id: i64) -> Result<Option<EventRow>> {
        self.db()?.read(|tx| {
            tx.query_opt(
                "SELECT id, audience, event, at FROM events WHERE id = $1",
                params![id],
            )?
            .map(|row| event_row(&row))
            .transpose()
        })
    }

    /// Up to `limit` events with ids above `after`, oldest first.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be read.
    pub fn events_after(&self, after: i64, limit: usize) -> Result<Vec<EventRow>> {
        self.db()?.read(|tx| {
            tx.query(
                "SELECT id, audience, event, at FROM events WHERE id > $1 ORDER BY id LIMIT $2",
                params![after, limit],
            )?
            .iter()
            .map(event_row)
            .collect()
        })
    }

    /// The largest event id kept; 0 when none is.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read.
    pub fn last_event(&self) -> Result<i64> {
        self.db()?.read(|tx| {
            Ok(tx
                .query_opt("SELECT MAX(id) FROM events", &[])?
                .map(|row| row.opt_int(0))
                .transpose()?
                .flatten()
                .unwrap_or(0))
        })
    }

    /// Forgets the events kept longer ago than `kept`, by the database's clock; how many.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be removed.
    pub fn prune_events(&mut self, kept: Duration) -> Result<u64> {
        self.db()?.write(|tx| {
            let before = now_ms(tx)?.saturating_sub(millis(kept));
            Ok(tx.execute("DELETE FROM events WHERE at < $1", params![before])?)
        })
    }

    /// Listens on `channels` on a connection of its own (PostgreSQL only): [`EVENTS_CHANNEL`] hears each event's id
    /// as it commits. Notifications sent while the connection was down are lost; the listener then answers
    /// [`Heard::Reconnected`](crate::store::Heard::Reconnected) or `Lagged`, and the reader reads again.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] on SQLite (`Unsupported`: one process holds a SQLite catalog) or when the server cannot
    /// be reached.
    pub fn listen(&self, channels: &[&str]) -> Result<Listener> {
        Ok(self.db()?.listen(channels)?)
    }

    /// Every record of `kind`, by key, with the kind's revision, read at one moment.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be read or a record does not read back.
    pub fn access_records(&self, kind: &str) -> Result<AccessRecords> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(AccessRecords {
                kind: kind.to_string(),
                revision: access_revision_in(tx, t, kind)?,
                records: access_records_in(tx, t, kind)?,
            })
        })
    }

    /// The revision of `kind` alone, in one small read: what to ask before reading its records again.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read.
    pub fn access_revision(&self, kind: &str) -> Result<u64> {
        let t = &self.tables;
        self.records.read(|tx| access_revision_in(tx, t, kind))
    }

    /// The record of `kind` under `key`, if there is one.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read or does not read back.
    pub fn access_record(&self, kind: &str, key: &str) -> Result<Option<Value>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.access_records, &[Sql::from(kind), Sql::from(key)])?
                .map(|stored| stored.row.record))
        })
    }

    /// Reads `kinds` and changes them in one write transaction: `decide` is given each kind's records and revision,
    /// in the order of `kinds`, and answers the changes to make and what to return. While it decides, no other
    /// connection changes any people's records: the transaction writes the kinds' revision rows first, and a write
    /// holds their table until it commits (on PostgreSQL; SQLite's IMMEDIATE transaction holds the whole database),
    /// so a record added only when absent is added once however many connections try. Each kind a change alters
    /// moves its revision by one; a put of the record already there or a removal of none alters nothing. An `Err`
    /// from `decide` writes nothing.
    ///
    /// # Errors
    ///
    /// `decide`'s error; else [`Error::Database`] when the kinds cannot be read or written, [`Error::Value`] for a
    /// record that does not encode or decode, and [`Error::Invalid`] for a change to a kind not in `kinds`, or when
    /// the database made the transaction run again after `decide` had answered.
    pub fn update_access<R, E: From<Error>>(
        &mut self,
        kinds: &[&str],
        decide: impl FnOnce(&[AccessRecords]) -> core::result::Result<(Vec<AccessChange>, R), E>,
    ) -> core::result::Result<R, E> {
        let locked: BTreeSet<&str> = kinds.iter().copied().collect();
        let t = &self.tables;
        // Records run a transaction again only when PostgreSQL ends it for a deadlock, which these writes, always in
        // one order, do not meet.
        let mut decide = Some(decide);
        let done = self.records.write(|tx| {
            for kind in &locked {
                let row = AccessRevision {
                    kind: (*kind).to_string(),
                    revision: 0,
                };
                // Made when missing. The attempt is the transaction's first write to the table, which holds it from
                // here to the commit whether or not the row was there.
                match tx.insert(&t.access_revisions, &row) {
                    Err(e) if !is_conflict(&e) => return Err(Stopped::from(e)),
                    _ => {}
                }
            }
            let mut read = Vec::with_capacity(kinds.len());
            for kind in kinds {
                read.push(AccessRecords {
                    kind: (*kind).to_string(),
                    revision: access_revision_in(tx, t, kind)?,
                    records: access_records_in(tx, t, kind)?,
                });
            }
            let decide = decide.take().ok_or_else(|| {
                Stopped::Store(Error::Invalid(
                    "the database ran the change again after it was decided".to_string(),
                ))
            })?;
            let (changes, answer) = decide(&read).map_err(Stopped::Decided)?;
            let mut altered = BTreeSet::new();
            for change in changes {
                let (kind, key) = match &change {
                    AccessChange::Put { kind, key, .. } | AccessChange::Remove { kind, key } => {
                        (kind.clone(), key.clone())
                    }
                };
                if !locked.contains(kind.as_str()) {
                    return Err(Stopped::Store(Error::Invalid(format!(
                        "a change to the kind `{kind}`, which was not read"
                    ))));
                }
                let changed = match change {
                    AccessChange::Put { record, .. } => {
                        let at = [Sql::from(kind.as_str()), Sql::from(key.as_str())];
                        let had = tx.get(&t.access_records, &at)?;
                        if had.is_some_and(|stored| stored.row.record == record) {
                            false
                        } else {
                            tx.put(
                                &t.access_records,
                                &AccessRow {
                                    kind: kind.clone(),
                                    key,
                                    record,
                                },
                            )?;
                            true
                        }
                    }
                    AccessChange::Remove { .. } => tx.delete(
                        &t.access_records,
                        &[Sql::from(kind.as_str()), Sql::from(key.as_str())],
                    )?,
                };
                if changed {
                    altered.insert(kind);
                }
            }
            for kind in altered {
                let revision = tx
                    .get(&t.access_revisions, &[Sql::from(kind.as_str())])?
                    .map_or(0, |stored| stored.row.revision);
                tx.put(
                    &t.access_revisions,
                    &AccessRevision {
                        kind,
                        revision: revision.saturating_add(1),
                    },
                )?;
            }
            Ok(answer)
        });
        done.map_err(|stopped| match stopped {
            Stopped::Store(e) => E::from(e),
            Stopped::Decided(e) => e,
        })
    }

    /// Keeps `guard` until the store is dropped, after its connections close: what a test's own PostgreSQL schema
    /// needs.
    #[doc(hidden)]
    #[must_use]
    pub fn holding(mut self, guard: impl Any + Send) -> SqlStore {
        self.held.push(Box::new(guard));
        self
    }
}

/// The `SELECT` of item ids one term matches.
fn term(dialect: Dialect, t: &Term, params: &mut Vec<Sql>) -> Result<String> {
    let column = match t.facet.as_str() {
        field::TYPE => Some("content_type"),
        field::KIND => Some("item_kind"),
        field::TEMPORALITY => Some(column::TEMPORALITY),
        field::STRUCTURE => Some(column::STRUCTURE),
        field::PART => Some(column::PART_LAYER),
        _ => None,
    };
    if let Some(column) = column {
        return item_term(column, t, params);
    }
    let sqlite = dialect == Dialect::Sqlite;
    let facet = text(&t.facet);
    let f = column::FACET;
    let sql = match t.op.as_str() {
        op::EQ => {
            params.extend([facet, text(&t.value)]);
            format!("SELECT item FROM effective WHERE {f} = ? AND text = ?")
        }
        op::NE => {
            params.extend([facet, text(&t.value)]);
            format!(
                "SELECT id FROM items EXCEPT SELECT item FROM effective WHERE {f} = ? AND text = ?"
            )
        }
        op::LT | op::LE | op::GT | op::GE => {
            let number: f64 = t
                .value
                .trim()
                .parse()
                .map_err(|_| Error::Invalid(format!("'{}' is not a number", t.value)))?;
            params.extend([facet, Sql::Real(number)]);
            format!(
                "SELECT item FROM effective WHERE {f} = ? AND num {} ?",
                t.op
            )
        }
        op::IN => {
            let values: Vec<&str> = t.value.split(',').map(str::trim).collect();
            params.push(facet);
            params.extend(values.iter().map(|v| text(v)));
            format!(
                "SELECT item FROM effective WHERE {f} = ? AND text IN ({})",
                vec!["?"; values.len()].join(", ")
            )
        }
        op::UNDER => {
            params.extend([facet, text(&t.value), Sql::Text(under_pattern(&t.value))]);
            format!(
                "SELECT item FROM effective WHERE {f} = ? AND (text = ? OR text LIKE ? ESCAPE '{UNDER_ESCAPE}')"
            )
        }
        op::TEXT => {
            // The words as one phrase, on either database: FTS5 escapes a quote by doubling it, while
            // `websearch_to_tsquery` has no escape and a quote only ends the phrase.
            let mut sql = if sqlite {
                params.push(Sql::Text(format!("\"{}\"", t.value.replace('"', "\"\""))));
                "SELECT item FROM texts WHERE texts MATCH ?"
            } else {
                params.push(Sql::Text(format!("\"{}\"", t.value.replace('"', " "))));
                "SELECT item FROM texts WHERE words @@ websearch_to_tsquery('simple', ?)"
            }
            .to_string();
            // A text row is written and removed with its layer's value, so it stands unless the value was rejected.
            // Asked of `effective` instead, the planner reads every value sharing the facet and text per match.
            sql.push_str(&format!(
                " AND NOT EXISTS (SELECT 1 FROM facet_values r WHERE {} \
                 AND r.item = texts.item AND r.{f} = texts.facet AND r.text = texts.body)",
                rejected(dialect, "r", true)
            ));
            if t.facet != field::ANY_TEXT {
                params.push(facet);
                sql.push_str(" AND texts.facet = ?");
            }
            sql
        }
        op::DURING => {
            // Whole seconds, compared with instants kept to the microsecond: the same spans as whole seconds of them.
            let (from, to) = span(&t.value)?;
            params.extend([Sql::Real(to as f64), Sql::Real(from as f64)]);
            let (start, end) = (column::TIME_START, column::TIME_END);
            let mut sql = format!(
                "SELECT item FROM times WHERE {start} < ? AND COALESCE({end}, {start}) >= ?"
            );
            if t.facet != field::ANY_TIME {
                params.push(facet);
                sql.push_str(&format!(" AND {} = ?", column::TIME_REASON));
            }
            sql
        }
        op::WITHIN => {
            let b = Bounds::parse(&t.value)?;
            // The index narrows (the R*Tree keeps 32-bit bounds rounded outwards), the columns decide.
            let mut sql = if sqlite {
                params.extend([b.west, b.east, b.south, b.north].map(Sql::Real));
                "SELECT item FROM places WHERE id IN (SELECT id FROM place_index \
                 WHERE max_lon >= ? AND min_lon <= ? AND max_lat >= ? AND min_lat <= ?)"
            } else {
                params.extend([b.west, b.south, b.east, b.north].map(Sql::Real));
                // The expression the GiST index is made of.
                "SELECT item FROM places WHERE box(point(min_lon, min_lat), point(max_lon, max_lat)) \
                 && box(point(?, ?), point(?, ?))"
            }
            .to_string();
            params.extend([b.west, b.east, b.south, b.north].map(Sql::Real));
            sql.push_str(" AND min_lon >= ? AND max_lon <= ? AND min_lat >= ? AND max_lat <= ?");
            if t.facet != field::ANY_PLACE {
                params.push(facet);
                sql.push_str(&format!(" AND {} = ?", column::PLACE_REASON));
            }
            sql
        }
        op::EXISTS => match t.facet.as_str() {
            field::ANY_TIME => "SELECT item FROM times".to_string(),
            field::ANY_PLACE => "SELECT item FROM places".to_string(),
            _ => {
                params.extend([facet.clone(), facet.clone(), facet]);
                format!(
                    "SELECT item FROM effective WHERE {f} = ? UNION SELECT item FROM times WHERE {} = ? \
                     UNION SELECT item FROM places WHERE {} = ?",
                    column::TIME_REASON,
                    column::PLACE_REASON
                )
            }
        },
        other => return Err(Error::Invalid(format!("'{other}' is not an operator"))),
    };
    Ok(sql)
}

/// A term on one of the item's own columns.
fn item_term(column: &str, t: &Term, params: &mut Vec<Sql>) -> Result<String> {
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

/// The query as one compound `SELECT`. Its `INTERSECT`s all come before its `EXCEPT`s, so PostgreSQL, where
/// `INTERSECT` binds tighter, reads it as SQLite does, left to right.
fn compile(dialect: Dialect, q: &Query) -> Result<Compiled> {
    let mut params = Vec::new();
    let mut sql = String::from("SELECT id FROM items");
    for t in &q.all {
        let sub = term(dialect, t, &mut params)?;
        sql.push_str(&format!(" INTERSECT SELECT * FROM ({sub}) AS t"));
    }
    if !q.any.is_empty() {
        let mut subs = Vec::new();
        for t in &q.any {
            subs.push(format!(
                "SELECT * FROM ({}) AS t",
                term(dialect, t, &mut params)?
            ));
        }
        sql.push_str(&format!(
            " INTERSECT SELECT * FROM ({}) AS t",
            subs.join(" UNION ")
        ));
    }
    for t in &q.not {
        let sub = term(dialect, t, &mut params)?;
        sql.push_str(&format!(" EXCEPT SELECT * FROM ({sub}) AS t"));
    }
    Ok(Compiled { sql, params })
}

fn put_item_in(tx: &mut RecordTx<'_>, t: &Tables, item: &Item) -> Result<()> {
    tx.put(&t.items, item)?;
    Ok(())
}

/// Removes `id` and what is said about it; its parts first.
fn remove_in(tx: &mut RecordTx<'_>, t: &Tables, id: &str) -> Result<()> {
    let parts = in_sql(tx, |sql| texts(sql, &parts_of(), params![id]))?;
    for part in &parts {
        remove_in(tx, t, part)?;
    }
    in_sql(tx, |sql| {
        if sql.dialect() == Dialect::Sqlite {
            sql.execute(
                "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = $1)",
                params![id],
            )?;
            sql.execute(
                "DELETE FROM texts WHERE rowid IN (SELECT id FROM text_rows WHERE item = $1)",
                params![id],
            )?;
            sql.execute("DELETE FROM text_rows WHERE item = $1", params![id])?;
        } else {
            sql.execute("DELETE FROM texts WHERE item = $1", params![id])?;
        }
        for table in ["records", "jobs"] {
            sql.execute(&format!("DELETE FROM {table} WHERE item = $1"), params![id])?;
        }
        Ok(())
    })?;
    let of_item = Filter::eq("item", id);
    tx.delete_where(&t.facet_values, &of_item)?;
    tx.delete_where(&t.times, &of_item)?;
    tx.delete_where(&t.relations, &of_item)?;
    tx.delete_where(&t.places, &of_item)?;
    tx.delete_where(&t.links, &of_item)?;
    tx.delete_where(&t.stale, &of_item)?;
    tx.delete_where(&t.members, &of_item)?;
    tx.delete_where(&t.user_state, &of_item)?;
    tx.delete(&t.items, &[Sql::from(id)])?;
    Ok(())
}

/// Replaces what `source` said about `item`, inside `tx`.
fn write_layer_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    source: &str,
    layer: &Enrichment,
) -> Result<()> {
    write_values_in(tx, t, item, source, layer)?;
    for entity in &layer.entities {
        tx.put(&t.entities, entity)?;
    }
    tx.delete_where(&t.relations, &of_layer(item, source))?;
    for relation in &layer.relations {
        tx.insert_assigned(
            &t.relations,
            &RelationRow {
                item: item.to_string(),
                source: source.to_string(),
                relation: relation.clone(),
            },
        )?;
    }
    tx.delete_where(
        &t.times,
        &Filter::eq("item", item).and(Filter::eq(column::TIME_SOURCE, source)),
    )?;
    for time in &layer.times {
        tx.insert_assigned(
            &t.times,
            &TimeRow {
                item: item.to_string(),
                time: areyto_api::time::TimeValue {
                    source: source.to_string(),
                    ..time.clone()
                },
            },
        )?;
    }
    let sqlite = tx.sql(|sql| Ok(sql.dialect() == Dialect::Sqlite))?;
    if sqlite {
        in_sql(tx, |sql| {
            sql.execute(
                "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = $1 AND source = $2)",
                params![item, source],
            )?;
            Ok(())
        })?;
    }
    tx.delete_where(&t.places, &of_layer(item, source))?;
    for place in &layer.places {
        let b = Bounds::of(&place.geometry)?;
        let id = tx
            .insert_assigned(
                &t.places,
                &PlaceRow {
                    item: item.to_string(),
                    source: source.to_string(),
                    min_lat: b.south,
                    max_lat: b.north,
                    min_lon: b.west,
                    max_lon: b.east,
                    place: place.clone(),
                },
            )?
            .key;
        if sqlite {
            in_sql(tx, |sql| {
                sql.execute(
                    "INSERT INTO place_index (id, min_lon, max_lon, min_lat, max_lat) VALUES ($1, $2, $3, $4, $5)",
                    params![id, b.west, b.east, b.south, b.north],
                )?;
                Ok(())
            })?;
        }
    }
    tx.delete_where(&t.stale, &of_layer(item, source))?;
    Ok(())
}

/// Replaces `source`'s facet values of `item`, and their texts, kept in SQL beside them.
fn write_values_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    source: &str,
    layer: &Enrichment,
) -> Result<()> {
    tx.delete_where(&t.facet_values, &values_of_layer(item, source))?;
    in_sql(tx, |sql| {
        if sql.dialect() == Dialect::Sqlite {
            // FTS5 finds a row only by its rowid: `text_rows` names each text's item and source.
            sql.execute(
                "DELETE FROM texts WHERE rowid IN (SELECT id FROM text_rows WHERE item = $1 AND source = $2)",
                params![item, source],
            )?;
            sql.execute(
                "DELETE FROM text_rows WHERE item = $1 AND source = $2",
                params![item, source],
            )?;
        } else {
            sql.execute(
                "DELETE FROM texts WHERE item = $1 AND source = $2",
                params![item, source],
            )?;
        }
        Ok(())
    })?;
    for value in &layer.facets {
        let (indexed_text, number) = indexed(&value.value)?;
        tx.insert_assigned(
            &t.facet_values,
            &ValueRow {
                item: item.to_string(),
                text: indexed_text.clone(),
                num: number,
                rejected: false,
                value: FacetValue {
                    source: source.to_string(),
                    ..value.clone()
                },
            },
        )?;
        if number.is_some() {
            continue;
        }
        in_sql(tx, |sql| {
            if sql.dialect() == Dialect::Sqlite {
                let row = sql
                    .query_opt(
                        "INSERT INTO text_rows (item, source) VALUES ($1, $2) RETURNING id",
                        params![item, source],
                    )?
                    .ok_or_else(|| Error::Invalid("a text was stored without an id".to_string()))?
                    .int(0)?;
                sql.execute(
                    "INSERT INTO texts (rowid, item, facet, source, body) VALUES ($1, $2, $3, $4, $5)",
                    params![row, item, value.facet.as_str(), source, indexed_text.as_str()],
                )?;
            } else {
                sql.execute(
                    "INSERT INTO texts (item, facet, source, body) VALUES ($1, $2, $3, $4)",
                    params![item, value.facet.as_str(), source, indexed_text.as_str()],
                )?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

impl Store for SqlStore {
    fn put_item(&mut self, item: &Item) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| put_item_in(tx, t, item))
    }

    fn item(&self, id: &str) -> Result<Option<Item>> {
        let t = &self.tables;
        self.records
            .read(|tx| Ok(tx.get(&t.items, &[Sql::from(id)])?.map(|stored| stored.row)))
    }

    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>> {
        let t = &self.tables;
        self.records.write(|tx| {
            let mut notices = Vec::new();
            for def in defs {
                let existing = tx
                    .get(&t.facet_defs, &[Sql::from(def.id.as_str())])?
                    .map(|stored| stored.row);
                let (filed, notice) = filed_as(type_id, def, existing.as_ref());
                if existing.is_some() && notice.is_none() {
                    continue;
                }
                notices.extend(notice);
                tx.put(
                    &t.facet_defs,
                    &FacetDef {
                        id: filed,
                        ..def.clone()
                    },
                )?;
            }
            Ok(notices)
        })
    }

    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.facet_defs, &[Sql::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()> {
        let t = &self.tables;
        self.records
            .write(|tx| write_layer_in(tx, t, item, source, layer))
    }

    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>> {
        let t = &self.tables;
        self.records.write(|tx| {
            let before: BTreeMap<String, Option<Selector>> = rows(tx.find(
                &t.items,
                &Filter::eq("parent", parent).and(Filter::eq(column::PART_LAYER, layer)),
                &Order::by_key(),
                usize::MAX,
            )?)
            .into_iter()
            .map(|item| (item.id, item.part_of.map(|o| o.selector)))
            .collect();
            let mut new = Vec::new();
            for (part, values) in parts {
                put_item_in(tx, t, part)?;
                write_layer_in(tx, t, &part.id, layer, values)?;
                let selector = part.part_of.as_ref().map(|o| o.selector.clone());
                if before.get(&part.id) != Some(&selector) {
                    new.push(part.id.clone());
                }
            }
            let kept: BTreeSet<&str> = parts.iter().map(|(p, _)| p.id.as_str()).collect();
            for gone in before.keys().filter(|id| !kept.contains(id.as_str())) {
                remove_in(tx, t, gone)?;
            }
            Ok(new)
        })
    }

    fn parts(&self, item: &str) -> Result<Vec<Item>> {
        let t = &self.tables;
        let mut parts: Vec<Item> = self.records.read(|tx| -> Result<Vec<Item>> {
            Ok(rows(tx.find(
                &t.items,
                &Filter::in_select("id", &parts_of(), [item]),
                &Order::by_key(),
                usize::MAX,
            )?))
        })?;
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
        let t = &self.tables;
        self.records.write(|tx| remove_in(tx, t, id))
    }

    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()> {
        let rejection = FacetValue {
            facet: facet.to_string(),
            value: Value::from(value),
            source: source.to_string(),
            ..FacetValue::default()
        };
        let row = ValueRow {
            item: item.to_string(),
            text: value.to_string(),
            num: None,
            rejected: true,
            value: rejection,
        };
        let t = &self.tables;
        self.records.write(|tx| {
            tx.delete_where(
                &t.facet_values,
                &Filter::eq("item", item)
                    .and(Filter::eq(column::FACET, facet))
                    .and(Filter::eq("text", value))
                    .and(Filter::eq(column::VALUE_SOURCE, source))
                    .and(Filter::eq("rejected", true)),
            )?;
            tx.insert_assigned(&t.facet_values, &row)?;
            Ok(())
        })
    }

    fn values(&self, item: &str) -> Result<Vec<FacetValue>> {
        let t = &self.tables;
        let standing = format!("SELECT {ROW_ID} FROM effective WHERE item = $1");
        self.records.read(|tx| {
            Ok(rows(
                tx.find(
                    &t.facet_values,
                    &Filter::eq("item", item).and(Filter::in_select(ROW_ID, &standing, [item])),
                    &Order::asc(column::FACET)
                        .then_asc("text")
                        .then_asc(column::VALUE_SOURCE),
                    usize::MAX,
                )?,
            )
            .into_iter()
            .map(|row| row.value)
            .collect())
        })
    }

    fn query(&self, query: &Query) -> Result<QueryResult> {
        let q = compile(self.dialect(), query)?;
        self.db()?.read(|tx| {
            let ids = run(
                tx,
                &format!("SELECT id FROM ({}) AS q ORDER BY id", q.sql),
                &q.params,
            )?
            .iter()
            .map(|row| Ok(row.text(0)?))
            .collect::<Result<Vec<String>>>()?;
            let counts = run(
                tx,
                &format!(
                    "SELECT {f}, text, COUNT(DISTINCT item) FROM effective WHERE item IN ({}) \
                     GROUP BY {f}, text ORDER BY {f}, text",
                    q.sql,
                    f = column::FACET
                ),
                &q.params,
            )?
            .iter()
            .map(|row| {
                Ok(FacetCount {
                    facet: row.text(0)?,
                    value: row.text(1)?,
                    count: row.int(2)?.unsigned_abs(),
                })
            })
            .collect::<Result<Vec<FacetCount>>>()?;
            let mut has = |table: &str| -> Result<bool> {
                let rows = run(
                    tx,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM {table} WHERE item IN ({}))",
                        q.sql
                    ),
                    &q.params,
                )?;
                Ok(rows.first().map(|row| row.int(0)).transpose()? == Some(1))
            };
            let (places, times, relations) = (has("places")?, has("times")?, has("relations")?);
            Ok(QueryResult {
                ids,
                counts,
                views: views::applicable(places, times, relations),
            })
        })
    }

    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>> {
        if zoom > self.settings.max_zoom {
            return Err(Error::Invalid(format!(
                "zoom {zoom} is past the store's max_zoom of {}",
                self.settings.max_zoom
            )));
        }
        let q = compile(self.dialect(), query)?;
        let (width, height) = cell(zoom);
        let last = i64::from((1u32 << zoom) - 1);
        let mut params = vec![
            Sql::Real(width),
            Sql::Int(last),
            Sql::Real(height),
            Sql::Int(last),
        ];
        params.extend(q.params);
        // The column and row of each place's cell; the last cell takes the east and north edges.
        let grid = if self.dialect() == Dialect::Sqlite {
            "MIN(CAST((lon + 180.0) / ? AS INTEGER), ?) AS x, MIN(CAST((lat + 90.0) / ? AS INTEGER), ?) AS y"
        } else {
            "LEAST(floor((lon + 180.0) / ?)::bigint, ?) AS x, LEAST(floor((lat + 90.0) / ?)::bigint, ?) AS y"
        };
        let sql = format!(
            "SELECT {grid}, COUNT(DISTINCT item), AVG(lat), AVG(lon) FROM (SELECT item, (min_lat + max_lat) / 2 AS lat, \
             (min_lon + max_lon) / 2 AS lon FROM places WHERE item IN ({})) AS p GROUP BY x, y ORDER BY x, y",
            q.sql
        );
        self.db()?.read(|tx| {
            run(tx, &sql, &params)?
                .iter()
                .map(|row| {
                    Ok(Cluster {
                        x: u32::try_from(row.int(0)?).unwrap_or_default(),
                        y: u32::try_from(row.int(1)?).unwrap_or_default(),
                        count: row.int(2)?.unsigned_abs(),
                        lat: row.real(3)?,
                        lon: row.real(4)?,
                    })
                })
                .collect()
        })
    }

    fn lines(&self, query: &Query) -> Result<Vec<Line>> {
        let q = compile(self.dialect(), query)?;
        let t = &self.tables;
        self.records.read(|tx| {
            let places: Vec<PlaceValue> = rows(
                tx.find(
                    &t.places,
                    &Filter::in_list(
                        column::PLACE_REASON,
                        [
                            place_reason::HOST,
                            place_reason::SOURCE,
                            place_reason::DESTINATION,
                        ],
                    )
                    .and(answered(&q)),
                    &Order::by_key(),
                    usize::MAX,
                )?,
            )
            .into_iter()
            .map(|row| row.place)
            .collect();
            let relations: Vec<(String, Relation)> = rows(tx.find(
                &t.relations,
                &Filter::eq(column::RELATION_KIND, relation::TALKED_TO).and(answered(&q)),
                &Order::asc("item").then_asc("source"),
                usize::MAX,
            )?)
            .into_iter()
            .map(|row| (row.item, row.relation))
            .collect();
            Ok(lines(&places, &relations))
        })
    }

    fn places(&self, item: &str) -> Result<Vec<PlaceValue>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.places,
                &Filter::eq("item", item),
                &Order::by_key(),
                usize::MAX,
            )?)
            .into_iter()
            .map(|row| row.place)
            .collect())
        })
    }

    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>> {
        let q = compile(self.dialect(), query)?;
        let mut filter = answered(&q);
        if let Some(reason) = reason {
            filter = filter.and(Filter::eq(column::TIME_REASON, reason));
        }
        let t = &self.tables;
        let spans: Vec<(String, i64, i64)> = self.records.read(|tx| -> Result<_> {
            Ok(
                rows(tx.find(&t.times, &filter, &Order::by_key(), usize::MAX)?)
                    .into_iter()
                    .map(|row| {
                        let start = row.time.start.seconds();
                        let stop = row.time.end.map_or(start, |end| end.seconds());
                        (row.item, start, stop)
                    })
                    .collect(),
            )
        })?;
        histogram(&spans, unit, self.settings.max_buckets)
    }

    fn graph(&self, query: &Query) -> Result<Graph> {
        let q = compile(self.dialect(), query)?;
        let t = &self.tables;
        self.records.read(|tx| {
            let edges: Vec<Relation> = rows(tx.find(
                &t.relations,
                &answered(&q),
                &Order::asc("item").then_asc("source"),
                usize::MAX,
            )?)
            .into_iter()
            .map(|row| row.relation)
            .collect();
            let ids: BTreeSet<&str> = edges
                .iter()
                .flat_map(|e| [e.from.as_str(), e.to.as_str()])
                .collect();
            let mut nodes = Vec::new();
            for id in ids {
                nodes.extend(
                    tx.get(&t.entities, &[Sql::from(id)])?
                        .map(|stored| stored.row),
                );
            }
            Ok(Graph { nodes, edges })
        })
    }

    fn put_collection(&mut self, collection: &Collection) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.collections, collection)?;
            Ok(())
        })
    }

    fn collection(&self, id: &str) -> Result<Option<Collection>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.collections, &[Sql::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            let collection = tx
                .get(&t.collections, &[Sql::from(id)])?
                .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?
                .row;
            if collection.query.is_some() {
                return Err(Error::Invalid(format!(
                    "'{id}' is a smart collection: its query chooses its members"
                )));
            }
            tx.delete_where(&t.members, &Filter::eq("collection", id))?;
            for (position, item) in items.iter().enumerate() {
                tx.insert(
                    &t.members,
                    &Member {
                        collection: id.to_string(),
                        position: i64::try_from(position).unwrap_or(i64::MAX),
                        item: item.clone(),
                    },
                )?;
            }
            Ok(())
        })
    }

    fn collection_items(&self, id: &str) -> Result<Vec<String>> {
        let collection = self
            .collection(id)?
            .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?;
        if let Some(query) = &collection.query {
            return Ok(self.query(query)?.ids);
        }
        let order = if collection.ordered {
            Order::asc("position")
        } else {
            Order::asc("item")
        };
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.members,
                &Filter::eq("collection", id),
                &order,
                usize::MAX,
            )?)
            .into_iter()
            .map(|member| member.item)
            .collect())
        })
    }

    fn entries(&self, source: &str) -> Result<Vec<EntryRow>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.entries,
                &Filter::eq("source", source),
                &Order::by_key(),
                usize::MAX,
            )?))
        })
    }

    fn put_entry(&mut self, entry: &EntryRow) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.entries, entry)?;
            Ok(())
        })
    }

    fn put_record(&mut self, item: &str, layer: &str, record: &Record) -> Result<()> {
        self.db()?.write(|tx| {
            tx.execute(
                &upsert("records", &["item", "layer"], &["item", "layer", "record"]),
                &[Sql::from(item), Sql::from(layer), encode(record)?],
            )?;
            Ok(())
        })
    }

    fn records(&self, item: &str) -> Result<Vec<(String, Record)>> {
        self.db()?.read(|tx| {
            tx.query(
                "SELECT layer, record FROM records WHERE item = $1 ORDER BY layer",
                params![item],
            )?
            .iter()
            .map(|row| Ok((row.text(0)?, decoded(row, 1)?)))
            .collect()
        })
    }

    fn put_link(&mut self, link: &MetaLink) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.links, link)?;
            Ok(())
        })
    }

    fn links(&self, item: &str) -> Result<Vec<MetaLink>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.links,
                &Filter::eq("item", item),
                &Order::by_key(),
                usize::MAX,
            )?))
        })
    }

    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            if stale {
                tx.put(
                    &t.stale,
                    &StaleRow {
                        item: item.to_string(),
                        source: source.to_string(),
                    },
                )?;
            } else {
                tx.delete(&t.stale, &[Sql::from(item), Sql::from(source)])?;
            }
            Ok(())
        })
    }

    fn stale(&self, item: &str) -> Result<Vec<String>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.stale,
                &Filter::eq("item", item),
                &Order::by_key(),
                usize::MAX,
            )?)
            .into_iter()
            .map(|row| row.source)
            .collect())
        })
    }

    fn put_job(&mut self, job: &Job) -> Result<i64> {
        self.db()?.write(|tx| {
            let id = if job.id == 0 {
                tx.query_opt(
                    "INSERT INTO jobs (item, task, state, priority, job) VALUES ($1, $2, $3, $4, $5) RETURNING id",
                    &[
                        Sql::from(job.item.as_str()),
                        Sql::from(job.task.as_str()),
                        Sql::from(job.state.as_str()),
                        Sql::from(job.priority),
                        Sql::Bytes(Vec::new()),
                    ],
                )?
                .ok_or_else(|| Error::Invalid("a job was stored without an id".to_string()))?
                .int(0)?
            } else {
                job.id
            };
            write_job(tx, &Job { id, ..job.clone() })?;
            if job.id != 0 && tx.dialect() == Dialect::Postgres {
                // An identity column's sequence never looks at the rows: moved past an id written by hand, so a new
                // job is not given it. SQLite gives the largest id plus one.
                tx.execute(
                    "SELECT setval(pg_get_serial_sequence('jobs', 'id'), $1) WHERE $1 > \
                     COALESCE(pg_sequence_last_value(pg_get_serial_sequence('jobs', 'id')::regclass), 0)",
                    params![id],
                )?;
            }
            Ok(id)
        })
    }

    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>> {
        self.db()?.read(|tx| {
            all(
                tx,
                "SELECT job FROM jobs WHERE CAST($1 AS TEXT) IS NULL OR state = CAST($1 AS TEXT) \
                 ORDER BY priority DESC, id",
                params![state],
            )
        })
    }

    fn job(&self, id: i64) -> Result<Option<Job>> {
        self.db()?
            .read(|tx| one(tx, "SELECT job FROM jobs WHERE id = $1", params![id]))
    }

    fn duplicates(&self) -> Result<Vec<Vec<String>>> {
        let rows = self.db()?.read_one(
            "SELECT hash, id FROM items WHERE hash IN \
             (SELECT hash FROM items WHERE hash IS NOT NULL GROUP BY hash HAVING COUNT(*) > 1) ORDER BY hash, id",
            &[],
        )?;
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for row in rows {
            let (hash, id) = (row.text(0)?, row.text(1)?);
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
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.playlists, playlist)?;
            Ok(())
        })
    }

    fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.playlists, &[Sql::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn put_user_state(&mut self, state: &UserState) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.user_state, state)?;
            Ok(())
        })
    }

    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.user_state, &[Sql::from(person), Sql::from(item)])?
                .map(|stored| stored.row))
        })
    }

    fn put_audit(&mut self, line: &AuditLine) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            // The next number after the largest kept. Another connection's line may take it first: its write holds
            // the table until it commits, so the number is read again past it.
            for _ in 0..AUDIT_TRIES {
                let id = last_audit(tx, t)?.saturating_add(1);
                match tx.insert_at(&t.audit, &[Sql::Int(id)], line) {
                    Ok(_) => return Ok(()),
                    Err(e) if is_conflict(&e) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            Err(Error::Invalid(format!(
                "no free number for an audit line after {AUDIT_TRIES} tries"
            )))
        })
    }

    fn audit(&self, item: Option<&str>) -> Result<Vec<AuditLine>> {
        let t = &self.tables;
        let filter = item.map_or_else(Filter::all, |item| Filter::eq("item", item));
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.audit,
                &filter,
                &Order::by_key(),
                usize::MAX,
            )?))
        })
    }

    fn put_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<()> {
        let t = &self.tables;
        let row = Setting {
            family: family.to_string(),
            id: id.to_string(),
            value: value.clone(),
        };
        self.records.write(|tx| {
            tx.put(&t.settings, &row)?;
            Ok(())
        })
    }

    fn setting(&self, family: &str, id: &str) -> Result<Option<Value>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.settings, &[Sql::from(family), Sql::from(id)])?
                .map(|stored| stored.row.value))
        })
    }

    fn settings(&self, family: &str) -> Result<Vec<(String, Value)>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.settings,
                &Filter::eq("family", family),
                &Order::by_key(),
                usize::MAX,
            )?)
            .into_iter()
            .map(|row| (row.id, row.value))
            .collect())
        })
    }

    fn add_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<bool> {
        let t = &self.tables;
        let row = Setting {
            family: family.to_string(),
            id: id.to_string(),
            value: value.clone(),
        };
        self.records.write(|tx| match tx.insert(&t.settings, &row) {
            Ok(_) => Ok(true),
            Err(e) if is_conflict(&e) => Ok(false),
            Err(e) => Err(e.into()),
        })
    }

    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool> {
        let t = &self.tables;
        self.records
            .write(|tx| Ok(tx.delete(&t.settings, &[Sql::from(family), Sql::from(id)])?))
    }

    fn put_node(&mut self, node: &Node) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            // Truncated to the millisecond, as `lease_until` and `until` are kept.
            let seen = (tx.now()? * 1000.0) as i64;
            tx.put(
                &t.nodes,
                &Node {
                    seen: Some(seen),
                    ..node.clone()
                },
            )?;
            Ok(())
        })
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.nodes,
                &Filter::all(),
                &Order::by_key(),
                usize::MAX,
            )?))
        })
    }

    fn claim(
        &mut self,
        node: &Node,
        lease: Duration,
        limit: usize,
        idle: bool,
    ) -> Result<Vec<Job>> {
        self.db()?.write(|tx| {
            let now = now_ms(tx)?;
            // On PostgreSQL another claimer's rows are passed over, not waited for; each row this one locks stays
            // its own until it commits, and every write below rechecks the state it read.
            let lock = skip_locked(tx.dialect());
            let lapsed: Vec<Job> = all(
                tx,
                &format!(
                    "SELECT job FROM jobs WHERE state = $1 AND (lease_until IS NULL OR lease_until < $2){lock}"
                ),
                params![state::RUNNING, now],
            )?;
            for mut job in lapsed {
                job.state = state::QUEUED.to_string();
                job.node = None;
                job.lease_until = None;
                update_job_if(tx, &job, state::RUNNING)?;
            }
            let queued: Vec<Job> = all(
                tx,
                &format!("SELECT job FROM jobs WHERE state = $1 ORDER BY priority DESC, id{lock}"),
                params![state::QUEUED],
            )?;
            let busy: BTreeSet<(String, String)> = tx
                .query(
                    "SELECT item, task FROM jobs WHERE state IN ($1, $2)",
                    params![state::QUEUED, state::RUNNING],
                )?
                .iter()
                .map(|row| Ok((row.text(0)?, row.text(1)?)))
                .collect::<Result<_>>()?;
            let mut claimed = Vec::new();
            for mut job in queued {
                if claimed.len() >= limit {
                    break;
                }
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
                if update_job_if(tx, &job, state::QUEUED)? {
                    claimed.push(job);
                }
            }
            Ok(claimed)
        })
    }

    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool> {
        self.db()?.write(|tx| {
            let Some(mut job) = held(tx, id, node)? else {
                return Ok(false);
            };
            job.lease_until = Some(now_ms(tx)?.saturating_add(millis(lease)));
            update_job_if(tx, &job, state::RUNNING)
        })
    }

    fn finish(&mut self, job: &Job, node: &str) -> Result<bool> {
        self.db()?.write(|tx| {
            if held(tx, job.id, node)?.is_none() {
                return Ok(false);
            }
            let ended = Job {
                node: Some(node.to_string()),
                lease_until: None,
                ..job.clone()
            };
            update_job_if(tx, &ended, state::RUNNING)
        })
    }

    fn hold_lease(&mut self, name: &str, holder: &str, ttl: Duration, take: bool) -> Result<bool> {
        let t = &self.tables;
        let key = [Sql::from(name)];
        self.records.write(|tx| {
            let now = now_ms_in(tx)?;
            if take {
                // A row to meet on even for a lease never held, so of two takers one writes first; it lapsed long
                // ago. Already there, it is left as it is.
                let free = LeaseRow {
                    name: name.to_string(),
                    holder: String::new(),
                    until: 0,
                };
                match tx.insert(&t.leases, &free) {
                    Err(e) if !is_conflict(&e) => return Err(Error::from(e)),
                    _ => {}
                }
            }
            let Some(current) = tx.get(&t.leases, &key)? else {
                return Ok(false);
            };
            let holds = current.row.holder == holder || (take && current.row.until < now);
            if !holds {
                return Ok(false);
            }
            let held = LeaseRow {
                name: name.to_string(),
                holder: holder.to_string(),
                until: now.saturating_add(millis(ttl)),
            };
            // Written only over the row as read: another connection that took or renewed the lease since holds it.
            match tx.update_if(&t.leases, &key, current.revision, &held) {
                Ok(_) => Ok(true),
                Err(e) if is_conflict(&e) => Ok(false),
                Err(e) => Err(Error::from(e)),
            }
        })
    }

    fn release_lease(&mut self, name: &str, holder: &str) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.delete_where(
                &t.leases,
                &Filter::eq("name", name).and(Filter::eq("holder", holder)),
            )?;
            Ok(())
        })
    }

    fn lease_holder(&self, name: &str) -> Result<Option<String>> {
        let t = &self.tables;
        self.records.read(|tx| {
            let now = (tx.now()? * 1000.0) as i64;
            Ok(tx
                .get(&t.leases, &[Sql::from(name)])?
                .map(|stored| stored.row)
                .filter(|lease| lease.until >= now)
                .map(|lease| lease.holder))
        })
    }
}
