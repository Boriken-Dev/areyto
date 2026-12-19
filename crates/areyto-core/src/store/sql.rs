//! The store in SQL, on SQLite or PostgreSQL through one [`Database`]: typed columns for facet values, full-text
//! search for text, a spatial index for places.
//!
//! Each model is kept whole beside its indexed columns, as Guatiao's wire encoding, so what is read back is what
//! was written. A query compiles to one compound `SELECT` of item ids (`INTERSECT` for `all`, `UNION` within `any`,
//! `EXCEPT` for `not`), which the counts, views, clusters, histogram and graph reuse as a subquery. A statement is
//! written once where both databases read it alike; text search, places, clusters and row locks differ by dialect.

use alloc::collections::{BTreeMap, BTreeSet};
use core::any::Any;
use core::time::Duration;
use std::path::Path;

use areyto_api::facets::{Entity, FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::{FromValue, ToValue, Value, Walk};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, Record};
use areyto_api::names::{place_reason, relation};
use areyto_api::place::PlaceValue;
use coqui_db::{Database, Dialect, Location, Row, Schema, Text, Transaction, Value as Sql};

use crate::collections::Collection;
use crate::entities::Graph;
use crate::facets::{filed_as, indexed, under_pattern};
use crate::jobs::{Job, priority, state};
use crate::model::Item;
use crate::nodes::Node;
use crate::pair::MetaLink;
use crate::places::{Bounds, Cluster, Line, cell, lines};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::{Query, Term, field, op};
use crate::state::UserState;
use crate::store::{
    AccessChange, AccessRecord, AccessRecords, EVENTS_CHANNEL, EntryRow, EventRow, FacetCount,
    Listener, QueryResult, Store, postgres, sqlite,
};
use crate::times::{Bucket, histogram, span};
use crate::{Error, Result, Settings, views, wire};

/// How long a SQLite write waits for another connection's to finish.
pub(crate) const BUSY: Duration = Duration::from_secs(10);

/// The table that records the schema's version.
const VERSION_TABLE: &str = "catalog_version";

/// The store, in one SQLite file, in memory, or on a PostgreSQL server.
pub struct SqlStore {
    // Dropped before `held`: a test's schema outlives the connections to it.
    db: Database,
    settings: Settings,
    held: Vec<Box<dyn Any + Send>>,
}

impl core::fmt::Debug for SqlStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SqlStore")
            .field("location", self.db.location())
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

/// The column that keeps relations in the order written: SQLite's `rowid`, PostgreSQL's identity.
fn written_order(dialect: Dialect) -> &'static str {
    if dialect == Dialect::Sqlite {
        "rowid"
    } else {
        "id"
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

/// The store's schema on both databases.
fn schema() -> Result<Schema> {
    Ok(Schema::builder(VERSION_TABLE, 4)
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
        .build()?)
}

/// A revision as kept: a `BIGINT` that only grows from 0.
fn revision(kept: i64) -> u64 {
    u64::try_from(kept).unwrap_or(0)
}

/// The revision of `kind` as `tx` sees it; 0 when it was never written.
fn access_revision_in(tx: &mut Transaction<'_>, kind: &str, lock: &str) -> Result<u64> {
    let sql = format!("SELECT revision FROM access_revisions WHERE kind = $1{lock}");
    Ok(tx
        .query_opt(&sql, params![kind])?
        .map(|row| row.int(0))
        .transpose()?
        .map_or(0, revision))
}

/// Every record of `kind` as `tx` sees it, by key.
fn access_records_in(tx: &mut Transaction<'_>, kind: &str) -> Result<Vec<AccessRecord>> {
    tx.query(
        "SELECT key, record FROM access_records WHERE kind = $1 ORDER BY key",
        params![kind],
    )?
    .iter()
    .map(|row| {
        Ok(AccessRecord {
            key: row.text(0)?,
            record: decode_value(&row.bytes(1)?)?,
        })
    })
    .collect()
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
        Ok(SqlStore {
            db,
            settings,
            held: Vec::new(),
        })
    }

    /// The database the store is in.
    pub fn dialect(&self) -> Dialect {
        self.db.dialect()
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
        self.db.read(|tx| texts(tx, "PRAGMA compile_options", &[]))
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
        self.db.write(|tx| {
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
        self.db.read(|tx| {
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
        self.db.read(|tx| {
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
        self.db.read(|tx| {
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
        self.db.write(|tx| {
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
        Ok(self.db.listen(channels)?)
    }

    /// Every record of `kind`, by key, with the kind's revision, read at one moment.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be read; [`Error::Value`] for a record that does not decode.
    pub fn access_records(&self, kind: &str) -> Result<AccessRecords> {
        self.db.read(|tx| {
            Ok(AccessRecords {
                kind: kind.to_string(),
                revision: access_revision_in(tx, kind, "")?,
                records: access_records_in(tx, kind)?,
            })
        })
    }

    /// The revision of `kind` alone, in one small read: what to ask before reading its records again.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read.
    pub fn access_revision(&self, kind: &str) -> Result<u64> {
        let rows = self.db.read_one(
            "SELECT revision FROM access_revisions WHERE kind = $1",
            params![kind],
        )?;
        Ok(rows
            .first()
            .map(|row| row.int(0))
            .transpose()?
            .map_or(0, revision))
    }

    /// The record of `kind` under `key`, if there is one.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read; [`Error::Value`] when it does not decode.
    pub fn access_record(&self, kind: &str, key: &str) -> Result<Option<Value>> {
        self.db.read(|tx| {
            tx.query_opt(
                "SELECT record FROM access_records WHERE kind = $1 AND key = $2",
                params![kind, key],
            )?
            .map(|row| decode_value(&row.bytes(0)?))
            .transpose()
        })
    }

    /// Reads `kinds` and changes them in one write transaction: `decide` is given each kind's records and revision,
    /// in the order of `kinds`, and answers the changes to make and what to return. While it decides, no other
    /// connection changes those kinds (their revision rows are locked, `FOR UPDATE` on PostgreSQL; SQLite's
    /// IMMEDIATE transaction holds the whole database), so a record added only when absent is added once however
    /// many connections try. Each kind a change alters moves its revision by one; a put of the record already there
    /// or a removal of none alters nothing. An `Err` from `decide` writes nothing.
    ///
    /// # Errors
    ///
    /// `decide`'s error; else [`Error::Database`] when the kinds cannot be read or written, [`Error::Value`] for a
    /// record that does not encode or decode, and [`Error::Invalid`] for a change to a kind not in `kinds`.
    pub fn update_access<R, E: From<Error>>(
        &mut self,
        kinds: &[&str],
        decide: impl FnOnce(&[AccessRecords]) -> core::result::Result<(Vec<AccessChange>, R), E>,
    ) -> core::result::Result<R, E> {
        // Locked in one order whoever asks, so two updates of the same kinds never wait on each other.
        let locked: BTreeSet<&str> = kinds.iter().copied().collect();
        let done = self.db.write(|tx| {
            let lock = row_lock(tx.dialect());
            for kind in &locked {
                tx.execute(
                    "INSERT INTO access_revisions (kind, revision) VALUES ($1, 0) ON CONFLICT (kind) DO NOTHING",
                    params![*kind],
                )?;
            }
            for kind in &locked {
                access_revision_in(tx, kind, lock)?;
            }
            let mut read = Vec::with_capacity(kinds.len());
            for kind in kinds {
                read.push(AccessRecords {
                    kind: (*kind).to_string(),
                    revision: access_revision_in(tx, kind, "")?,
                    records: access_records_in(tx, kind)?,
                });
            }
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
                let count = match change {
                    AccessChange::Put { record, .. } => {
                        let bytes = wire::encode(&record)?;
                        let had = tx.query_opt(
                            "SELECT record FROM access_records WHERE kind = $1 AND key = $2",
                            params![kind.as_str(), key.as_str()],
                        )?;
                        if had.map(|row| row.bytes(0)).transpose()?.as_deref() == Some(&bytes[..]) {
                            0
                        } else {
                            tx.execute(
                                &upsert(
                                    "access_records",
                                    &["kind", "key"],
                                    &["kind", "key", "record"],
                                ),
                                &[
                                    Sql::from(kind.as_str()),
                                    Sql::from(key.as_str()),
                                    Sql::Bytes(bytes),
                                ],
                            )?
                        }
                    }
                    AccessChange::Remove { .. } => tx.execute(
                        "DELETE FROM access_records WHERE kind = $1 AND key = $2",
                        params![kind.as_str(), key.as_str()],
                    )?,
                };
                if count > 0 {
                    altered.insert(kind);
                }
            }
            for kind in &altered {
                tx.execute(
                    "UPDATE access_revisions SET revision = revision + 1 WHERE kind = $1",
                    params![kind.as_str()],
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
        field::TEMPORALITY => Some("temporality"),
        field::STRUCTURE => Some("structure"),
        field::PART => Some("part_layer"),
        _ => None,
    };
    if let Some(column) = column {
        return item_term(column, t, params);
    }
    let sqlite = dialect == Dialect::Sqlite;
    let facet = text(&t.facet);
    let sql = match t.op.as_str() {
        op::EQ => {
            params.extend([facet, text(&t.value)]);
            "SELECT item FROM effective WHERE facet = ? AND text = ?".to_string()
        }
        op::NE => {
            params.extend([facet, text(&t.value)]);
            "SELECT id FROM items EXCEPT SELECT item FROM effective WHERE facet = ? AND text = ?"
                .to_string()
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
            r"SELECT item FROM effective WHERE facet = ? AND (text = ? OR text LIKE ? ESCAPE '\')"
                .to_string()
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
            sql.push_str(
                " AND NOT EXISTS (SELECT 1 FROM facet_values r WHERE r.rejected = 1 \
                 AND r.item = texts.item AND r.facet = texts.facet AND r.text = texts.body)",
            );
            if t.facet != field::ANY_TEXT {
                params.push(facet);
                sql.push_str(" AND texts.facet = ?");
            }
            sql
        }
        op::DURING => {
            let (from, to) = span(&t.value)?;
            params.extend([Sql::Int(to), Sql::Int(from)]);
            let mut sql =
                "SELECT item FROM times WHERE start < ? AND COALESCE(stop, start) >= ?".to_string();
            if t.facet != field::ANY_TIME {
                params.push(facet);
                sql.push_str(" AND reason = ?");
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
                "SELECT item FROM places WHERE bounds && box(point(?, ?), point(?, ?))"
            }
            .to_string();
            params.extend([b.west, b.east, b.south, b.north].map(Sql::Real));
            sql.push_str(" AND min_lon >= ? AND max_lon <= ? AND min_lat >= ? AND max_lat <= ?");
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

fn put_item_in(tx: &mut Transaction<'_>, item: &Item) -> Result<()> {
    tx.execute(
        &upsert(
            "items",
            &["id"],
            &[
                "id",
                "content_type",
                "item_kind",
                "temporality",
                "structure",
                "title",
                "library",
                "parent",
                "hash",
                "part_layer",
                "item",
            ],
        ),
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
            encode(item)?,
        ],
    )?;
    Ok(())
}

/// Removes `id` and what is said about it; its parts first.
fn remove_in(tx: &mut Transaction<'_>, id: &str) -> Result<()> {
    let parts = texts(
        tx,
        "SELECT id FROM items WHERE parent = $1 AND part_layer IS NOT NULL",
        params![id],
    )?;
    for part in &parts {
        remove_in(tx, part)?;
    }
    if tx.dialect() == Dialect::Sqlite {
        tx.execute(
            "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = $1)",
            params![id],
        )?;
        tx.execute(
            "DELETE FROM texts WHERE rowid IN (SELECT id FROM text_rows WHERE item = $1)",
            params![id],
        )?;
        tx.execute("DELETE FROM text_rows WHERE item = $1", params![id])?;
    } else {
        tx.execute("DELETE FROM texts WHERE item = $1", params![id])?;
    }
    for table in [
        "facet_values",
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
        tx.execute(&format!("DELETE FROM {table} WHERE item = $1"), params![id])?;
    }
    tx.execute("DELETE FROM items WHERE id = $1", params![id])?;
    Ok(())
}

/// Replaces what `source` said about `item`, inside `tx`.
fn write_layer_in(
    tx: &mut Transaction<'_>,
    item: &str,
    source: &str,
    layer: &Enrichment,
) -> Result<()> {
    let sqlite = tx.dialect() == Dialect::Sqlite;
    tx.execute(
        "DELETE FROM facet_values WHERE item = $1 AND source = $2 AND rejected = 0",
        params![item, source],
    )?;
    if sqlite {
        // FTS5 finds a row only by its rowid: `text_rows` names each text's item and source.
        tx.execute(
            "DELETE FROM texts WHERE rowid IN (SELECT id FROM text_rows WHERE item = $1 AND source = $2)",
            params![item, source],
        )?;
        tx.execute(
            "DELETE FROM text_rows WHERE item = $1 AND source = $2",
            params![item, source],
        )?;
    } else {
        tx.execute(
            "DELETE FROM texts WHERE item = $1 AND source = $2",
            params![item, source],
        )?;
    }
    for value in &layer.facets {
        let (indexed_text, number) = indexed(&value.value)?;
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
                Sql::from(indexed_text.as_str()),
                Sql::from(number),
                encode(&stored)?,
            ],
        )?;
        if number.is_none() && sqlite {
            let row = tx
                .query_opt(
                    "INSERT INTO text_rows (item, source) VALUES ($1, $2) RETURNING id",
                    params![item, source],
                )?
                .ok_or_else(|| Error::Invalid("a text was stored without an id".to_string()))?
                .int(0)?;
            tx.execute(
                "INSERT INTO texts (rowid, item, facet, source, body) VALUES ($1, $2, $3, $4, $5)",
                params![
                    row,
                    item,
                    value.facet.as_str(),
                    source,
                    indexed_text.as_str()
                ],
            )?;
        } else if number.is_none() {
            tx.execute(
                "INSERT INTO texts (item, facet, source, body) VALUES ($1, $2, $3, $4)",
                params![item, value.facet.as_str(), source, indexed_text.as_str()],
            )?;
        }
    }
    for entity in &layer.entities {
        tx.execute(
            &upsert("entities", &["id"], &["id", "kind", "label", "entity"]),
            &[
                Sql::from(entity.id.as_str()),
                Sql::from(entity.kind.as_str()),
                Sql::from(entity.label.as_str()),
                encode(entity)?,
            ],
        )?;
    }
    tx.execute(
        "DELETE FROM relations WHERE item = $1 AND source = $2",
        params![item, source],
    )?;
    for relation in &layer.relations {
        tx.execute(
            "INSERT INTO relations (item, source, from_id, to_id, kind, relation) VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                Sql::from(item),
                Sql::from(source),
                Sql::from(relation.from.as_str()),
                Sql::from(relation.to.as_str()),
                Sql::from(relation.kind.as_str()),
                encode(relation)?,
            ],
        )?;
    }
    tx.execute(
        "DELETE FROM times WHERE item = $1 AND source = $2",
        params![item, source],
    )?;
    for time in &layer.times {
        let stored = areyto_api::time::TimeValue {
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
                encode(&stored)?,
            ],
        )?;
    }
    if sqlite {
        tx.execute(
            "DELETE FROM place_index WHERE id IN (SELECT id FROM places WHERE item = $1 AND source = $2)",
            params![item, source],
        )?;
    }
    tx.execute(
        "DELETE FROM places WHERE item = $1 AND source = $2",
        params![item, source],
    )?;
    for place in &layer.places {
        let b = Bounds::of(&place.geometry)?;
        let id = tx
            .query_opt(
                "INSERT INTO places (item, source, reason, min_lat, max_lat, min_lon, max_lon, value) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
                &[
                    Sql::from(item),
                    Sql::from(source),
                    Sql::from(place.reason.as_str()),
                    Sql::from(b.south),
                    Sql::from(b.north),
                    Sql::from(b.west),
                    Sql::from(b.east),
                    encode(place)?,
                ],
            )?
            .ok_or_else(|| Error::Invalid("a place was stored without an id".to_string()))?
            .int(0)?;
        if sqlite {
            tx.execute(
                "INSERT INTO place_index (id, min_lon, max_lon, min_lat, max_lat) VALUES ($1, $2, $3, $4, $5)",
                params![id, b.west, b.east, b.south, b.north],
            )?;
        }
    }
    tx.execute(
        "DELETE FROM stale WHERE item = $1 AND source = $2",
        params![item, source],
    )?;
    Ok(())
}

impl Store for SqlStore {
    fn put_item(&mut self, item: &Item) -> Result<()> {
        self.db.write(|tx| put_item_in(tx, item))
    }

    fn item(&self, id: &str) -> Result<Option<Item>> {
        self.db
            .read(|tx| one(tx, "SELECT item FROM items WHERE id = $1", params![id]))
    }

    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>> {
        self.db.write(|tx| {
            let mut notices = Vec::new();
            for def in defs {
                let existing: Option<FacetDef> = one(
                    tx,
                    "SELECT def FROM facet_defs WHERE id = $1",
                    params![def.id.as_str()],
                )?;
                let (filed, notice) = filed_as(type_id, def, existing.as_ref());
                if existing.is_some() && notice.is_none() {
                    continue;
                }
                notices.extend(notice);
                let stored = FacetDef {
                    id: filed.clone(),
                    ..def.clone()
                };
                tx.execute(
                    &upsert(
                        "facet_defs",
                        &["id"],
                        &["id", "type_id", "value_kind", "def"],
                    ),
                    &[
                        Sql::from(filed.as_str()),
                        Sql::from(type_id),
                        Sql::from(def.value.as_str()),
                        encode(&stored)?,
                    ],
                )?;
            }
            Ok(notices)
        })
    }

    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>> {
        self.db
            .read(|tx| one(tx, "SELECT def FROM facet_defs WHERE id = $1", params![id]))
    }

    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()> {
        self.db.write(|tx| write_layer_in(tx, item, source, layer))
    }

    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>> {
        self.db.write(|tx| {
            let before: BTreeMap<String, Option<Selector>> = tx
                .query(
                    "SELECT id, item FROM items WHERE parent = $1 AND part_layer = $2",
                    params![parent, layer],
                )?
                .iter()
                .map(|row| {
                    let item: Item = decoded(row, 1)?;
                    Ok((row.text(0)?, item.part_of.map(|o| o.selector)))
                })
                .collect::<Result<_>>()?;
            let mut new = Vec::new();
            for (part, values) in parts {
                put_item_in(tx, part)?;
                write_layer_in(tx, &part.id, layer, values)?;
                let selector = part.part_of.as_ref().map(|o| o.selector.clone());
                if before.get(&part.id) != Some(&selector) {
                    new.push(part.id.clone());
                }
            }
            let kept: BTreeSet<&str> = parts.iter().map(|(p, _)| p.id.as_str()).collect();
            for gone in before.keys().filter(|id| !kept.contains(id.as_str())) {
                remove_in(tx, gone)?;
            }
            Ok(new)
        })
    }

    fn parts(&self, item: &str) -> Result<Vec<Item>> {
        let mut parts: Vec<Item> = self.db.read(|tx| {
            all(
                tx,
                "SELECT item FROM items WHERE parent = $1 AND part_layer IS NOT NULL",
                params![item],
            )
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
        self.db.write(|tx| remove_in(tx, id))
    }

    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()> {
        let rejection = FacetValue {
            facet: facet.to_string(),
            value: Value::from(value),
            source: source.to_string(),
            ..FacetValue::default()
        };
        self.db.write(|tx| {
            tx.execute(
                "DELETE FROM facet_values \
                 WHERE item = $1 AND facet = $2 AND text = $3 AND source = $4 AND rejected = 1",
                params![item, facet, value, source],
            )?;
            tx.execute(
                "INSERT INTO facet_values (item, facet, source, text, num, rejected, value) \
                 VALUES ($1, $2, $3, $4, NULL, 1, $5)",
                &[
                    Sql::from(item),
                    Sql::from(facet),
                    Sql::from(source),
                    Sql::from(value),
                    encode(&rejection)?,
                ],
            )?;
            Ok(())
        })
    }

    fn values(&self, item: &str) -> Result<Vec<FacetValue>> {
        self.db.read(|tx| {
            all(
                tx,
                "SELECT value FROM effective WHERE item = $1 ORDER BY facet, text, source",
                params![item],
            )
        })
    }

    fn query(&self, query: &Query) -> Result<QueryResult> {
        let q = compile(self.dialect(), query)?;
        self.db.read(|tx| {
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
                    "SELECT facet, text, COUNT(DISTINCT item) FROM effective WHERE item IN ({}) \
                     GROUP BY facet, text ORDER BY facet, text",
                    q.sql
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
        self.db.read(|tx| {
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
        let dialect = self.dialect();
        let q = compile(dialect, query)?;
        let mut place_params = vec![
            text(place_reason::HOST),
            text(place_reason::SOURCE),
            text(place_reason::DESTINATION),
        ];
        place_params.extend(q.params.iter().cloned());
        let mut relation_params = vec![text(relation::TALKED_TO)];
        relation_params.extend(q.params.iter().cloned());
        self.db.read(|tx| {
            let places: Vec<PlaceValue> = run(
                tx,
                &format!(
                    "SELECT value FROM places WHERE reason IN (?, ?, ?) AND item IN ({}) ORDER BY id",
                    q.sql
                ),
                &place_params,
            )?
            .iter()
            .map(|row| decoded(row, 0))
            .collect::<Result<_>>()?;
            let relations: Vec<(String, Relation)> = run(
                tx,
                &format!(
                    "SELECT item, relation FROM relations WHERE kind = ? AND item IN ({}) ORDER BY item, source, {}",
                    q.sql,
                    written_order(dialect)
                ),
                &relation_params,
            )?
            .iter()
            .map(|row| Ok((row.text(0)?, decoded(row, 1)?)))
            .collect::<Result<_>>()?;
            Ok(lines(&places, &relations))
        })
    }

    fn places(&self, item: &str) -> Result<Vec<PlaceValue>> {
        self.db.read(|tx| {
            all(
                tx,
                "SELECT value FROM places WHERE item = $1 ORDER BY id",
                params![item],
            )
        })
    }

    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>> {
        let mut q = compile(self.dialect(), query)?;
        let mut sql = format!(
            "SELECT item, start, COALESCE(stop, start) FROM times WHERE item IN ({})",
            q.sql
        );
        if let Some(reason) = reason {
            sql.push_str(" AND reason = ?");
            q.params.push(text(reason));
        }
        let spans: Vec<(String, i64, i64)> = self.db.read(|tx| {
            run(tx, &sql, &q.params)?
                .iter()
                .map(|row| Ok((row.text(0)?, row.int(1)?, row.int(2)?)))
                .collect::<Result<_>>()
        })?;
        histogram(&spans, unit, self.settings.max_buckets)
    }

    fn graph(&self, query: &Query) -> Result<Graph> {
        let dialect = self.dialect();
        let q = compile(dialect, query)?;
        self.db.read(|tx| {
            let edges: Vec<Relation> = run(
                tx,
                &format!(
                    "SELECT relation FROM relations WHERE item IN ({}) ORDER BY item, source, {}",
                    q.sql,
                    written_order(dialect)
                ),
                &q.params,
            )?
            .iter()
            .map(|row| decoded(row, 0))
            .collect::<Result<_>>()?;
            let ids: BTreeSet<&str> = edges
                .iter()
                .flat_map(|e| [e.from.as_str(), e.to.as_str()])
                .collect();
            let mut nodes = Vec::new();
            for id in ids {
                let entity: Option<Entity> =
                    one(tx, "SELECT entity FROM entities WHERE id = $1", params![id])?;
                nodes.extend(entity);
            }
            Ok(Graph { nodes, edges })
        })
    }

    fn put_collection(&mut self, collection: &Collection) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                &upsert("collections", &["id"], &["id", "collection"]),
                &[Sql::from(collection.id.as_str()), encode(collection)?],
            )?;
            Ok(())
        })
    }

    fn collection(&self, id: &str) -> Result<Option<Collection>> {
        self.db.read(|tx| {
            one(
                tx,
                "SELECT collection FROM collections WHERE id = $1",
                params![id],
            )
        })
    }

    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()> {
        self.db.write(|tx| {
            let collection: Collection = one(
                tx,
                "SELECT collection FROM collections WHERE id = $1",
                params![id],
            )?
            .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?;
            if collection.query.is_some() {
                return Err(Error::Invalid(format!(
                    "'{id}' is a smart collection: its query chooses its members"
                )));
            }
            tx.execute("DELETE FROM members WHERE collection = $1", params![id])?;
            for (position, item) in items.iter().enumerate() {
                tx.execute(
                    "INSERT INTO members (collection, position, item) VALUES ($1, $2, $3)",
                    params![id, position, item.as_str()],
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
            "position"
        } else {
            "item"
        };
        self.db.read(|tx| {
            texts(
                tx,
                &format!("SELECT item FROM members WHERE collection = $1 ORDER BY {order}"),
                params![id],
            )
        })
    }

    fn entries(&self, source: &str) -> Result<Vec<EntryRow>> {
        self.db.read(|tx| {
            tx.query(
                "SELECT key, stamp, item, gone FROM entries WHERE source = $1 ORDER BY key",
                params![source],
            )?
            .iter()
            .map(|row| {
                Ok(EntryRow {
                    source: source.to_string(),
                    key: row.text(0)?,
                    stamp: row.text(1)?,
                    item: row.opt_text(2)?,
                    gone: row.opt_int(3)?,
                })
            })
            .collect()
        })
    }

    fn put_entry(&mut self, entry: &EntryRow) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                &upsert(
                    "entries",
                    &["source", "key"],
                    &["source", "key", "stamp", "item", "gone"],
                ),
                params![
                    entry.source.as_str(),
                    entry.key.as_str(),
                    entry.stamp.as_str(),
                    entry.item.as_deref(),
                    entry.gone
                ],
            )?;
            Ok(())
        })
    }

    fn put_record(&mut self, item: &str, layer: &str, record: &Record) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                &upsert("records", &["item", "layer"], &["item", "layer", "record"]),
                &[Sql::from(item), Sql::from(layer), encode(record)?],
            )?;
            Ok(())
        })
    }

    fn records(&self, item: &str) -> Result<Vec<(String, Record)>> {
        self.db.read(|tx| {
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
        self.db.write(|tx| {
            tx.execute(
                &upsert(
                    "links",
                    &["item", "provider"],
                    &["item", "provider", "link"],
                ),
                &[
                    Sql::from(link.item.as_str()),
                    Sql::from(link.provider.as_str()),
                    encode(link)?,
                ],
            )?;
            Ok(())
        })
    }

    fn links(&self, item: &str) -> Result<Vec<MetaLink>> {
        self.db.read(|tx| {
            all(
                tx,
                "SELECT link FROM links WHERE item = $1 ORDER BY provider",
                params![item],
            )
        })
    }

    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()> {
        let sql = if stale {
            "INSERT INTO stale (item, source) VALUES ($1, $2) ON CONFLICT (item, source) DO NOTHING"
        } else {
            "DELETE FROM stale WHERE item = $1 AND source = $2"
        };
        self.db.write(|tx| {
            tx.execute(sql, params![item, source])?;
            Ok(())
        })
    }

    fn stale(&self, item: &str) -> Result<Vec<String>> {
        self.db.read(|tx| {
            texts(
                tx,
                "SELECT source FROM stale WHERE item = $1 ORDER BY source",
                params![item],
            )
        })
    }

    fn put_job(&mut self, job: &Job) -> Result<i64> {
        self.db.write(|tx| {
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
        self.db.read(|tx| {
            all(
                tx,
                "SELECT job FROM jobs WHERE CAST($1 AS TEXT) IS NULL OR state = CAST($1 AS TEXT) \
                 ORDER BY priority DESC, id",
                params![state],
            )
        })
    }

    fn job(&self, id: i64) -> Result<Option<Job>> {
        self.db
            .read(|tx| one(tx, "SELECT job FROM jobs WHERE id = $1", params![id]))
    }

    fn duplicates(&self) -> Result<Vec<Vec<String>>> {
        let rows = self.db.read_one(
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
        self.db.write(|tx| {
            tx.execute(
                &upsert("playlists", &["id"], &["id", "playlist"]),
                &[Sql::from(playlist.id.as_str()), encode(playlist)?],
            )?;
            Ok(())
        })
    }

    fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        self.db.read(|tx| {
            one(
                tx,
                "SELECT playlist FROM playlists WHERE id = $1",
                params![id],
            )
        })
    }

    fn put_user_state(&mut self, state: &UserState) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                &upsert(
                    "user_state",
                    &["person", "item"],
                    &["person", "item", "state"],
                ),
                &[
                    Sql::from(state.person.as_str()),
                    Sql::from(state.item.as_str()),
                    encode(state)?,
                ],
            )?;
            Ok(())
        })
    }

    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>> {
        self.db.read(|tx| {
            one(
                tx,
                "SELECT state FROM user_state WHERE person = $1 AND item = $2",
                params![person, item],
            )
        })
    }

    fn put_audit(&mut self, line: &AuditLine) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO audit (item, line) VALUES ($1, $2)",
                &[Sql::from(line.item.as_str()), encode(line)?],
            )?;
            Ok(())
        })
    }

    fn audit(&self, item: Option<&str>) -> Result<Vec<AuditLine>> {
        self.db.read(|tx| {
            all(
                tx,
                "SELECT line FROM audit WHERE CAST($1 AS TEXT) IS NULL OR item = CAST($1 AS TEXT) ORDER BY id",
                params![item],
            )
        })
    }

    fn put_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<()> {
        let bytes = wire::encode(value)?;
        self.db.write(|tx| {
            tx.execute(
                &upsert("settings", &["family", "id"], &["family", "id", "value"]),
                &[Sql::from(family), Sql::from(id), Sql::Bytes(bytes)],
            )?;
            Ok(())
        })
    }

    fn setting(&self, family: &str, id: &str) -> Result<Option<Value>> {
        self.db.read(|tx| {
            tx.query_opt(
                "SELECT value FROM settings WHERE family = $1 AND id = $2",
                params![family, id],
            )?
            .map(|row| decode_value(&row.bytes(0)?))
            .transpose()
        })
    }

    fn settings(&self, family: &str) -> Result<Vec<(String, Value)>> {
        self.db.read(|tx| {
            tx.query(
                "SELECT id, value FROM settings WHERE family = $1 ORDER BY id",
                params![family],
            )?
            .iter()
            .map(|row| Ok((row.text(0)?, decode_value(&row.bytes(1)?)?)))
            .collect()
        })
    }

    fn add_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<bool> {
        let bytes = wire::encode(value)?;
        self.db.write(|tx| {
            let added = tx.execute(
                "INSERT INTO settings (family, id, value) VALUES ($1, $2, $3) ON CONFLICT (family, id) DO NOTHING",
                &[Sql::from(family), Sql::from(id), Sql::Bytes(bytes)],
            )?;
            Ok(added > 0)
        })
    }

    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool> {
        self.db.write(|tx| {
            let gone = tx.execute(
                "DELETE FROM settings WHERE family = $1 AND id = $2",
                params![family, id],
            )?;
            Ok(gone > 0)
        })
    }

    fn put_node(&mut self, node: &Node) -> Result<()> {
        self.db.write(|tx| {
            let node = Node {
                seen: Some(now_ms(tx)?),
                ..node.clone()
            };
            tx.execute(
                &upsert("nodes", &["id"], &["id", "node"]),
                &[Sql::from(node.id.as_str()), encode(&node)?],
            )?;
            Ok(())
        })
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        self.db
            .read(|tx| all(tx, "SELECT node FROM nodes ORDER BY id", &[]))
    }

    fn claim(
        &mut self,
        node: &Node,
        lease: Duration,
        limit: usize,
        idle: bool,
    ) -> Result<Vec<Job>> {
        self.db.write(|tx| {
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
        self.db.write(|tx| {
            let Some(mut job) = held(tx, id, node)? else {
                return Ok(false);
            };
            job.lease_until = Some(now_ms(tx)?.saturating_add(millis(lease)));
            update_job_if(tx, &job, state::RUNNING)
        })
    }

    fn finish(&mut self, job: &Job, node: &str) -> Result<bool> {
        self.db.write(|tx| {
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
        self.db.write(|tx| {
            let now = now_ms(tx)?;
            if take {
                // A row to lock even for a lease never held, so two takers queue on it; it lapsed long ago.
                tx.execute(
                    "INSERT INTO leases (name, holder, until) VALUES ($1, '', 0) ON CONFLICT (name) DO NOTHING",
                    params![name],
                )?;
            }
            let sql = format!(
                "SELECT holder, until FROM leases WHERE name = $1{}",
                row_lock(tx.dialect())
            );
            let current = tx
                .query_opt(&sql, params![name])?
                .map(|row| Ok::<_, Error>((row.text(0)?, row.int(1)?)))
                .transpose()?;
            let holds = match current {
                Some((by, _)) if by == holder => true,
                Some((_, until)) => take && until < now,
                None => false,
            };
            if holds {
                tx.execute(
                    "UPDATE leases SET holder = $2, until = $3 WHERE name = $1",
                    params![name, holder, now.saturating_add(millis(ttl))],
                )?;
            }
            Ok(holds)
        })
    }

    fn release_lease(&mut self, name: &str, holder: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "DELETE FROM leases WHERE name = $1 AND holder = $2",
                params![name, holder],
            )?;
            Ok(())
        })
    }

    fn lease_holder(&self, name: &str) -> Result<Option<String>> {
        self.db.read(|tx| {
            let now = now_ms(tx)?;
            tx.query_opt(
                "SELECT holder FROM leases WHERE name = $1 AND until >= $2",
                params![name, now],
            )?
            .map(|row| Ok(row.text(0)?))
            .transpose()
        })
    }
}
