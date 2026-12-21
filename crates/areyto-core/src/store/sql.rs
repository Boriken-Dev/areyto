//! The store in SQL, on SQLite or PostgreSQL through one [`Database`]: typed columns for facet values, full-text
//! search for text, a spatial index for places.
//!
//! Items, entities, relations, places, links, people's state, stale marks, collections and their members, nodes,
//! playlists, settings, facet definitions, people's records, entries, the audit, leases, facet values, times and jobs
//! are kept through coqui-db's records, their models' fields as typed columns, and so are providers' records, each part
//! of a record in a table of its own, and providers' own tables, each a record schema of its own. Events are kept in
//! SQL, each whole in Guatiao's wire encoding. A query compiles to one typed set operation of item ids (an
//! intersection for `all`, a union within `any`, a difference for `not`), which the counts, views, clusters,
//! histogram and graph read through as a subquery, in the same statement. Text search and the spatial index are read
//! in each dialect's SQL, inside that query.

use alloc::collections::{BTreeMap, BTreeSet};
use core::any::Any;
use core::time::Duration;
use std::path::Path;

use areyto_api::facets::{FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::{FromValue, Timestamp, Value, Walk};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, OwnRows, Record, RecordDecl};
use areyto_api::names::{self, place_reason, relation};
use areyto_api::place::PlaceValue;
use coqui_db::records::{self, Expr, Filter, Order, RecordTx, Retire, Step, Stored};
use coqui_db::{
    Database, Dialect, ErrorKind, Location, Row, Schema, Text, Transaction, Value as Sql,
};

use crate::collections::Collection;
use crate::entities::Graph;
use crate::facets::{filed_as, indexed};
use crate::jobs::{Job, priority, state};
use crate::model::Item;
use crate::nodes::Node;
use crate::pair::{MetaLink, link_state};
use crate::places::{Bounds, Cluster, Line, cell, lines};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::{Query, Term, field, op};
use crate::state::UserState;
use crate::store::joined;
use crate::store::layers::{self, Owns, Placed};
use crate::store::own::{self, Change, OwnTable};
use crate::store::tables::{
    self, AUDIT_ID, AccessRevision, AccessRow, JOB_ID, LeaseRow, Member, PlaceRow, ROW_ID,
    RelationRow, Setting, StaleRow, Tables, TimeRow, ValueRow, column, rejected,
};
use crate::store::{
    AccessChange, AccessRecord, AccessRecords, Declared, EVENTS_CHANNEL, EntryRow, EventRow,
    FacetCount, LayerWrite, Listener, QueryResult, RecordTable, Store, postgres, sqlite,
};
use crate::times::{Bucket, histogram, span};
use crate::{Error, Result, Settings, views, wire};

/// How long a SQLite write waits for another connection's to finish.
pub(crate) const BUSY: Duration = Duration::from_secs(10);

/// The table that records the SQL schema's version.
pub(crate) const VERSION_TABLE: &str = "catalog_version";

/// How many times an audit line is numbered again when another connection took its number first.
const AUDIT_TRIES: usize = 16;

/// How many items one statement finds the entries of when they are to be read again: far below either database's
/// limit on a statement's parameters.
const RESCAN_BATCH: usize = 1_000;

/// The store, in one SQLite file, in memory, or on a PostgreSQL server.
pub struct SqlStore {
    // Dropped before `held`: a test's schema outlives the connections to it.
    records: records::Store,
    tables: Tables,
    /// The providers' own tables attached, by record schema name.
    owns: Owns,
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

fn decode<T: FromValue>(bytes: &[u8]) -> Result<T> {
    Ok(T::from_value(&decode_value(bytes)?)?)
}

fn decode_value(bytes: &[u8]) -> Result<Value> {
    wire::decode(bytes)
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

/// `at` in whole milliseconds since the Unix epoch, as `lease_until`, `until` and a node's `seen` are kept.
fn epoch_ms(at: Timestamp) -> i64 {
    at.seconds()
        .saturating_mul(1000)
        .saturating_add(i64::from(at.nanoseconds() / 1_000_000))
}

/// The database's clock in milliseconds since the Unix epoch: claims and leases are judged on one clock however many
/// hosts share the catalog.
fn now_ms(tx: &mut Transaction<'_>) -> Result<i64> {
    // Truncated to the millisecond, as `lease_until` and `until` are kept.
    Ok((tx.now()? * 1000.0) as i64)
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
    Ok(Schema::builder(VERSION_TABLE, 7)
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
        // members, leases, facet values, times and jobs as records, copied into columns the same way; a catalog older
        // than one of them gains it empty here, and facet values and times gain the number they are copied under.
        .step(
            6,
            Text::new().sqlite(sqlite::MOVED).postgres(postgres::MOVED),
        )
        // Version 7 keeps providers' records in columns: opening decodes each row of `records`, the records kept whole,
        // into their tables once and drops it. The version keeps a build that reads `records` from opening the catalog.
        .step(7, Text::new().shared(""))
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
pub(crate) fn in_sql<T>(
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
    Ok(epoch_ms(tx.now()?))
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

/// The items that are parts of `parent`.
fn parts_of(parent: &str) -> Filter {
    Filter::eq("parent", parent).and(Filter::not_null(column::PART_LAYER))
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

/// The queue's order: higher priority first, then the order jobs were added in.
fn by_priority() -> Order {
    Order::desc("priority").then_asc(JOB_ID)
}

/// Writes `job` over its row as `stored` read it; whether it was written. A row another writer changed since is left
/// to it.
fn update_job_if(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    stored: &Stored<Job>,
    job: &Job,
) -> Result<bool> {
    match tx.update_if(&t.jobs, &[Sql::from(job.id)], stored.revision, job) {
        Ok(_) => Ok(true),
        Err(e) if is_conflict(&e) => Ok(false),
        Err(e) => Err(Error::from(e)),
    }
}

/// The job `id` as read, when `node` holds it running.
fn held(tx: &mut RecordTx<'_>, t: &Tables, id: i64, node: &str) -> Result<Option<Stored<Job>>> {
    Ok(tx.get(&t.jobs, &[Sql::from(id)])?.filter(|stored| {
        stored.row.state == state::RUNNING && stored.row.node.as_deref() == Some(node)
    }))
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
        let mut store = SqlStore {
            records,
            tables,
            owns: Owns::new(),
            dialect,
            settings,
            held: Vec::new(),
        };
        store.convert_records()?;
        store.open_owns()?;
        Ok(store)
    }

    /// Decodes each row of `records`, where a catalog older than version 7 kept providers' records whole, into the
    /// record tables, the layer's facet values written again at their places, then drops `records`: all in one
    /// transaction, so a row that does not decode leaves the catalog as it was.
    fn convert_records(&self) -> Result<()> {
        let found = self.db()?.read(|tx| {
            let sql = if tx.dialect() == Dialect::Sqlite {
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'records'"
            } else {
                "SELECT 1 FROM information_schema.tables WHERE table_schema = current_schema() AND table_name = 'records'"
            };
            Ok::<_, Error>(tx.query_opt(sql, &[])?.is_some())
        })?;
        if !found {
            return Ok(());
        }
        let t = &self.tables;
        self.records.write(|tx| {
            let kept = in_sql(tx, |sql| {
                sql.query(
                    "SELECT item, layer, record FROM records ORDER BY item, layer",
                    &[],
                )?
                .iter()
                .map(|row| Ok((row.text(0)?, row.text(1)?, row.bytes(2)?)))
                .collect::<Result<Vec<(String, String, Vec<u8>)>>>()
            })?;
            for (item, layer, bytes) in &kept {
                let record: Record = decode(bytes).map_err(|e| {
                    Error::Value(format!(
                        "the record of item '{item}' in layer '{layer}' does not decode, so the catalog is left as \
                         it was: {e}"
                    ))
                })?;
                let placed = layers::put_record_in(tx, t, item, layer, &record)?;
                write_values_in(tx, t, item, layer, &placed)?;
            }
            in_sql(tx, |sql| {
                sql.batch("DROP TABLE records")?;
                Ok(())
            })
        })
    }

    /// Attaches every provider's table the registry keeps, so its rows are read and cleared with their items whether
    /// or not its provider is loaded; a dropped one is retired, its table gone. A table another node changes meanwhile
    /// is read again.
    fn open_owns(&mut self) -> Result<()> {
        let mut tries = 0;
        'again: loop {
            tries += 1;
            for row in self.registry()? {
                let name = row.name.clone();
                if row.dropped {
                    self.records.retire(&name, Retire::EvenWithRows)?;
                    let t = &self.tables;
                    self.records.write(|tx| {
                        tx.delete(&t.record_tables, &[Sql::from(name.as_str())])?;
                        Ok::<_, Error>(())
                    })?;
                    continue;
                }
                let own = OwnTable::of(row)?;
                match self.records.attach(&own.schema(Vec::new())?) {
                    Ok(()) => {
                        self.owns.insert(name, own);
                    }
                    Err(e) if e.kind() == ErrorKind::SchemaNewer && tries < 4 => continue 'again,
                    Err(e) => return Err(e.into()),
                }
            }
            return Ok(());
        }
    }

    /// The registry of providers' tables.
    fn registry(&self) -> Result<Vec<RecordTable>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.record_tables,
                &Filter::all(),
                &Order::by_key(),
                usize::MAX,
            )?))
        })
    }

    /// Brings one declaration of `layer` to its table, as [`Store::declare_records`] says.
    fn declare_one(
        &mut self,
        layer: &str,
        decl: &RecordDecl,
        declared: &mut Declared,
    ) -> Result<()> {
        let name = own::schema_name(layer, &decl.name);
        let registry = self.registry()?;
        let refused = |e: Error| {
            Notice::warning(
                layer,
                format!("'{layer}' record '{}' is not kept: {e}", decl.name),
            )
        };
        let Some(row) = registry.iter().find(|r| r.name == name).cloned() else {
            let taken = |table: &str| registry.iter().any(|r| r.table == table);
            let table = own::table_name(layer, &decl.name, &taken);
            let own = match own::declared(layer, decl, &table, 1, 1) {
                Ok(own) => own,
                Err(e) => {
                    declared.notices.push(refused(e));
                    return Ok(());
                }
            };
            self.records.attach(&own.schema(Vec::new())?)?;
            self.put_registry(&own.row)?;
            self.owns.insert(name, own);
            // The items the layer already said something about have no rows in it yet.
            let items = self.layer_items(layer)?;
            return self.recompute(layer, items, declared);
        };
        let old = OwnTable::of(row.clone())?;
        let new = match own::declared(layer, decl, &row.table, row.version, row.generation) {
            Ok(own) => own,
            Err(e) => {
                declared.notices.push(refused(e));
                return Ok(());
            }
        };
        self.records.attach(&old.schema(Vec::new())?)?;
        if i64::from(decl.version) < row.declared {
            let mut kept = old;
            kept.read_only = own::unfit(&kept, &new);
            if let Some(why) = &kept.read_only {
                declared.notices.push(Notice::warning(
                    layer,
                    format!(
                        "'{layer}' record '{}' is read-only here: the catalog's table is version {} of it, this \
                         provider's is {}, and {why}",
                        decl.name, row.declared, decl.version
                    ),
                ));
            }
            self.owns.insert(name, kept);
            return Ok(());
        }
        let next_version = row.version + 1;
        let table = row.table.clone();
        let mut stale = Vec::new();
        let next = match own::change(&old, &new) {
            Change::Same => {
                let mut same = old;
                same.row.declared = i64::from(decl.version);
                same.row.title.clone_from(&decl.title);
                same.row.dropped = false;
                if same.row != row {
                    self.put_registry(&same.row)?;
                }
                self.owns.insert(name, same);
                return Ok(());
            }
            Change::Added { columns, indexes } => {
                // A row kept from before has its new columns empty, though the provider would fill them: an index
                // alone changes no answer.
                if !columns.is_empty() {
                    stale = self.items_in(&old)?;
                }
                let mut next = new;
                next.row.version = next_version;
                let mut steps: Vec<(i64, Step)> = columns
                    .iter()
                    .map(|c| (next_version, Step::add_column(&table, c)))
                    .collect();
                for index in &indexes {
                    let index: Vec<&str> = index.iter().map(String::as_str).collect();
                    steps.push((next_version, Step::add_index(&table, &index)));
                }
                self.records.attach(&next.schema(steps)?)?;
                next
            }
            Change::Other => {
                let items = self.empty_own(&old)?;
                let dropping = self.indexes_of(&table)?;
                let dropping: Vec<&str> = dropping.iter().map(String::as_str).collect();
                let mut next = new;
                next.row.version = next_version;
                next.row.generation = row.generation + 1;
                let step = Step::copy(&old.table, &table, Ok).dropping(&dropping);
                self.records
                    .attach(&next.schema(vec![(next_version, step)])?)?;
                stale = items;
                next
            }
        };
        self.put_registry(&next.row)?;
        self.owns.insert(name, next);
        self.recompute(layer, stale, declared)
    }

    /// Has what `layer` said about `items` said again: for a `type:` or `metadata:` layer their entries are read
    /// again by the next scan; every layer's items are added to `declared.rebuilt`, for its enricher's jobs.
    fn recompute(&self, layer: &str, items: Vec<String>, declared: &mut Declared) -> Result<()> {
        if layer.starts_with(&format!("{}:", names::source::TYPE))
            || layer.starts_with(&format!("{}:", names::source::METADATA))
        {
            self.rescan(&items)?;
        }
        declared.rebuilt.extend(items);
        Ok(())
    }

    /// The items `layer` has said something about, in order, judged from what every catalog version keeps, not only
    /// the record layers this one writes: those it holds a record of; those a job of its task finished for, the one
    /// mark an enricher's run leaves on the item it ran on; for a `type:` layer every item of that content type; for a
    /// `metadata:` layer every item linked to that provider, the link being the pairing a read follows.
    fn layer_items(&self, layer: &str) -> Result<Vec<String>> {
        let t = &self.tables;
        self.records.read(|tx| {
            let mut items: BTreeSet<String> = rows(tx.find(
                &t.record_layers,
                &Filter::eq("layer", layer),
                &Order::by_key(),
                usize::MAX,
            )?)
            .into_iter()
            .map(|r| r.item)
            .collect();
            let done = Filter::eq("task", layer).and(Filter::eq("state", state::DONE));
            items.extend(
                rows(tx.find(&t.jobs, &done, &Order::by_key(), usize::MAX)?)
                    .into_iter()
                    .map(|j| j.item),
            );
            match layer.split_once(':') {
                Some((names::source::TYPE, id)) => items.extend(
                    rows(tx.find(
                        &t.items,
                        &Filter::eq("content_type", id),
                        &Order::by_key(),
                        usize::MAX,
                    )?)
                    .into_iter()
                    .map(|i| i.id),
                ),
                Some((names::source::METADATA, id)) => items.extend(
                    rows(tx.find(
                        &t.links,
                        &Filter::eq("provider", id).and(Filter::eq("state", link_state::LINKED)),
                        &Order::by_key(),
                        usize::MAX,
                    )?)
                    .into_iter()
                    .map(|l| l.item),
                ),
                _ => {}
            }
            Ok(items.into_iter().collect())
        })
    }

    /// The items with rows in the providers' table `own`, in order.
    fn items_in(&self, own: &OwnTable) -> Result<Vec<String>> {
        self.records.read(|tx| items_of_own(tx, own))
    }

    fn put_registry(&self, row: &RecordTable) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.record_tables, row)?;
            Ok(())
        })
    }

    /// Removes every row of `own`, and the facet values its rows held; answers the items that had rows.
    fn empty_own(&self, own: &OwnTable) -> Result<Vec<String>> {
        let t = &self.tables;
        self.records.write(|tx| {
            let items = items_of_own(tx, own)?;
            drop_own_values_in(tx, t, own)?;
            tx.delete_all(&own.table)?;
            Ok(items)
        })
    }

    /// The indexes the database keeps of `table` besides its key's, by their names: what a copy making it again drops.
    fn indexes_of(&self, table: &str) -> Result<Vec<String>> {
        self.db()?.read(|tx| {
            let sql = if tx.dialect() == Dialect::Sqlite {
                "SELECT name FROM pragma_index_list($1) WHERE origin = 'c'"
            } else {
                "SELECT x.relname::text FROM pg_catalog.pg_index i \
                 JOIN pg_catalog.pg_class x ON x.oid = i.indexrelid JOIN pg_catalog.pg_class t ON t.oid = i.indrelid \
                 JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace \
                 WHERE t.relname::text = $1 AND n.nspname = current_schema() AND NOT i.indisprimary"
            };
            texts(tx, sql, params![table])
        })
    }

    /// Clears the stamp of every entry whose item is one of `items`, so the next scan reads each again.
    fn rescan(&self, items: &[String]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let t = &self.tables;
        self.records.write(|tx| {
            // A list is one parameter per item: a type's items can pass SQLite's 32 766 and PostgreSQL's 65 535.
            for some in items.chunks(RESCAN_BATCH) {
                let found = rows(tx.find(
                    &t.entries,
                    &Filter::in_list("item", some.iter().map(String::as_str)),
                    &Order::by_key(),
                    usize::MAX,
                )?);
                for entry in found {
                    tx.put(
                        &t.entries,
                        &EntryRow {
                            stamp: String::new(),
                            ..entry
                        },
                    )?;
                }
            }
            Ok(())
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

/// Every item's id.
fn all_items(t: &Tables) -> records::Query {
    records::Query::table(&t.items)
}

/// The item ids one term matches.
fn term_ids(dialect: Dialect, t: &Tables, owns: &Owns, term: &Term) -> Result<records::Query> {
    if let Some(query) = joined::term(owns, term, all_items(t))? {
        return Ok(query);
    }
    if let Some(column) = item_column(term) {
        return Ok(all_items(t).filter(item_term(column, term)?));
    }
    let facet = term.facet.as_str();
    let value = term.value.as_str();
    let values = records::Query::table(&t.facet_values)
        .columns(&["item"])
        .filter(t.effective().and(Filter::eq(column::FACET, facet)));
    Ok(match term.op.as_str() {
        op::EQ => values.filter(Filter::eq("text", value)),
        op::NE => all_items(t).except(values.filter(Filter::eq("text", value))),
        op::LT | op::LE | op::GT | op::GE => {
            let number: f64 = value
                .trim()
                .parse()
                .map_err(|_| Error::Invalid(format!("'{value}' is not a number")))?;
            values.filter(match term.op.as_str() {
                op::LT => Filter::lt("num", number),
                op::LE => Filter::le("num", number),
                op::GT => Filter::gt("num", number),
                _ => Filter::ge("num", number),
            })
        }
        op::IN => values.filter(Filter::in_list("text", value.split(',').map(str::trim))),
        op::UNDER => values
            .filter(Filter::eq("text", value).or(Filter::prefix("text", &format!("{value}/")))),
        op::TEXT => text_term(dialect, t, term),
        op::DURING => during(t, term)?,
        op::WITHIN => within(dialect, t, term)?,
        op::EXISTS => {
            let times = records::Query::table(&t.times).columns(&["item"]);
            let places = records::Query::table(&t.places).columns(&["item"]);
            match facet {
                field::ANY_TIME => times,
                field::ANY_PLACE => places,
                _ => values
                    .union(times.filter(Filter::eq(column::TIME_REASON, facet)))
                    .union(places.filter(Filter::eq(column::PLACE_REASON, facet))),
            }
        }
        other => return Err(Error::Invalid(format!("'{other}' is not an operator"))),
    })
}

/// The items whose text values hold `term`'s words as one phrase, on either database: FTS5 escapes a quote by
/// doubling it, while `websearch_to_tsquery` has no escape and a quote only ends the phrase.
#[expect(
    deprecated,
    reason = "full-text search reads FTS5 on SQLite and a tsvector on PostgreSQL, which no typed filter reads"
)]
fn text_term(dialect: Dialect, t: &Tables, term: &Term) -> records::Query {
    let (mut sql, mut params) = if dialect == Dialect::Sqlite {
        (
            "SELECT item FROM texts WHERE texts MATCH $1".to_string(),
            vec![Sql::Text(format!(
                "\"{}\"",
                term.value.replace('"', "\"\"")
            ))],
        )
    } else {
        (
            "SELECT item FROM texts WHERE words @@ websearch_to_tsquery('simple', $1)".to_string(),
            vec![Sql::Text(format!("\"{}\"", term.value.replace('"', " ")))],
        )
    };
    // A text row is written and removed with its layer's value, so it stands unless the value was rejected. Asked of
    // the values that stand instead, the planner reads every value sharing the facet and text per match.
    sql.push_str(&format!(
        " AND NOT EXISTS (SELECT 1 FROM facet_values r WHERE {} \
         AND r.item = texts.item AND r.{f} = texts.facet AND r.text = texts.body)",
        rejected(dialect, "r", true),
        f = column::FACET
    ));
    if term.facet != field::ANY_TEXT {
        params.push(Sql::from(term.facet.as_str()));
        sql.push_str(" AND texts.facet = $2");
    }
    all_items(t).filter(Filter::in_select("id", &sql, params))
}

/// The items with a time that overlaps `term`'s span, of its reason unless it is any time. An instant is compared
/// whole (seconds, nanoseconds) with the span's bounds, which are whole seconds; a time with no end ends at its start.
fn during(t: &Tables, term: &Term) -> Result<records::Query> {
    let (from, to) = span(&term.value)?;
    let times = records::Query::table(&t.times).columns(&["item"]);
    let Ok(from) = Timestamp::from_unix(from, 0) else {
        // A span from past the year 9999 holds no time a catalog keeps.
        return Ok(times.filter(Filter::in_list(ROW_ID, Vec::<Sql>::new())));
    };
    let mut filter = Expr::column(column::TIME_END)
        .coalesce(Expr::column(column::TIME_START))
        .ge(Expr::value(from));
    // A span to past the year 9999 ends after every time a catalog keeps.
    if let Ok(to) = Timestamp::from_unix(to, 0) {
        filter = Filter::lt(column::TIME_START, to).and(filter);
    }
    if term.facet != field::ANY_TIME {
        filter = filter.and(Filter::eq(column::TIME_REASON, term.facet.as_str()));
    }
    Ok(times.filter(filter))
}

/// The items with a place wholly inside `term`'s box, of its reason unless it is any place. The spatial index narrows
/// (SQLite's R*Tree keeps 32-bit bounds rounded outwards), the columns decide.
fn within(dialect: Dialect, t: &Tables, term: &Term) -> Result<records::Query> {
    let b = Bounds::parse(&term.value)?;
    let mut filter = overlapping(dialect, &b)
        .and(Filter::ge("min_lon", b.west))
        .and(Filter::le("max_lon", b.east))
        .and(Filter::ge("min_lat", b.south))
        .and(Filter::le("max_lat", b.north));
    if term.facet != field::ANY_PLACE {
        filter = filter.and(Filter::eq(column::PLACE_REASON, term.facet.as_str()));
    }
    Ok(records::Query::table(&t.places)
        .columns(&["item"])
        .filter(filter))
}

/// The places whose box overlaps `b`, as the spatial index finds them: SQLite's R*Tree, PostgreSQL's GiST index of
/// the box made of the columns.
#[expect(
    deprecated,
    reason = "the spatial index is SQLite's R*Tree or a PostgreSQL GiST expression, which no typed filter reads"
)]
fn overlapping(dialect: Dialect, b: &Bounds) -> Filter {
    if dialect == Dialect::Sqlite {
        Filter::in_select(
            ROW_ID,
            "SELECT id FROM place_index WHERE max_lon >= $1 AND min_lon <= $2 AND max_lat >= $3 AND min_lat <= $4",
            [b.west, b.east, b.south, b.north],
        )
    } else {
        Filter::in_select(
            ROW_ID,
            "SELECT id FROM places WHERE box(point(min_lon, min_lat), point(max_lon, max_lat)) \
             && box(point($1, $2), point($3, $4))",
            [b.west, b.south, b.east, b.north],
        )
    }
}

/// The item's own column `term` compares, when its facet names one.
fn item_column(term: &Term) -> Option<&'static str> {
    match term.facet.as_str() {
        field::TYPE => Some("content_type"),
        field::KIND => Some("item_kind"),
        field::TEMPORALITY => Some(column::TEMPORALITY),
        field::STRUCTURE => Some(column::STRUCTURE),
        field::PART => Some(column::PART_LAYER),
        _ => None,
    }
}

/// A term on one of the item's own columns, as a filter of the items.
fn item_term(column: &str, term: &Term) -> Result<Filter> {
    let value = term.value.as_str();
    let filter = match term.op.as_str() {
        op::EQ => Filter::eq(column, value),
        op::NE => Filter::ne(column, value),
        op::IN => Filter::in_list(column, value.split(',').map(str::trim)),
        op::EXISTS => Filter::not_null(column),
        other => {
            return Err(Error::Invalid(format!(
                "'{other}' does not apply to '{}'",
                term.facet
            )));
        }
    };
    Ok(filter)
}

/// The query as one set operation of item ids: the items, intersected with each `all` term's and with the union of
/// the `any` terms', less each `not` term's. An `all` or `not` term on an item's own column filters the items
/// instead: each set operation reads its side again and sorts what it merges, and SQLite also sorts the derived
/// table an intersection becomes when a difference follows it.
fn compile(dialect: Dialect, t: &Tables, owns: &Owns, q: &Query) -> Result<records::Query> {
    let mut ids = all_items(t);
    let mut intersected = Vec::new();
    for term in &q.all {
        match item_column(term) {
            Some(column) => ids = ids.filter(item_term(column, term)?),
            None => intersected.push(term_ids(dialect, t, owns, term)?),
        }
    }
    let mut any: Option<records::Query> = None;
    for term in &q.any {
        let next = term_ids(dialect, t, owns, term)?;
        any = Some(match any {
            None => next,
            Some(earlier) => earlier.union(next),
        });
    }
    let mut excepted = Vec::new();
    for term in &q.not {
        match item_column(term) {
            // An item whose column is empty is not one the term answers, so it stays.
            Some(column) => ids = ids.filter(item_term(column, term)?.not()),
            None => excepted.push(term_ids(dialect, t, owns, term)?),
        }
    }
    for term in intersected {
        ids = ids.intersect(term);
    }
    if let Some(any) = any {
        ids = ids.intersect(any);
    }
    for term in excepted {
        ids = ids.except(term);
    }
    Ok(ids)
}

fn put_item_in(tx: &mut RecordTx<'_>, t: &Tables, item: &Item) -> Result<()> {
    tx.put(&t.items, item)?;
    Ok(())
}

/// Removes `id` and what is said about it, its rows in every provider's table this store has attached included; its
/// parts first.
fn remove_in(tx: &mut RecordTx<'_>, t: &Tables, owns: &Owns, id: &str) -> Result<()> {
    let parts: Vec<(String,)> = tx.select(&all_items(t).filter(parts_of(id)))?;
    for (part,) in &parts {
        remove_in(tx, t, owns, part)?;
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
        Ok(())
    })?;
    layers::clear_item_in(tx, t, owns, id)?;
    let of_item = Filter::eq("item", id);
    tx.delete_where(&t.facet_values, &of_item)?;
    tx.delete_where(&t.times, &of_item)?;
    tx.delete_where(&t.relations, &of_item)?;
    tx.delete_where(&t.places, &of_item)?;
    tx.delete_where(&t.links, &of_item)?;
    tx.delete_where(&t.stale, &of_item)?;
    tx.delete_where(&t.members, &of_item)?;
    tx.delete_where(&t.user_state, &of_item)?;
    tx.delete_where(&t.jobs, &of_item)?;
    tx.delete(&t.items, &[Sql::from(id)])?;
    Ok(())
}

/// The items with rows in the providers' table `own`, in order.
fn items_of_own(tx: &mut RecordTx<'_>, own: &OwnTable) -> Result<Vec<String>> {
    let items: Vec<(String,)> = tx.select(
        &records::Query::table(&own.table)
            .columns(&[own::ITEM])
            .distinct()
            .order(Order::asc(own::ITEM)),
    )?;
    Ok(items.into_iter().map(|(item,)| item).collect())
}

/// Removes the facet values `own`'s rows held, of every item, with their texts.
fn drop_own_values_in(tx: &mut RecordTx<'_>, t: &Tables, own: &OwnTable) -> Result<()> {
    let layer = own.row.layer.as_str();
    tx.delete_where(
        &t.facet_values,
        &Filter::eq(column::VALUE_SOURCE, layer)
            .and(Filter::eq("own", own.row.record.as_str()))
            .and(Filter::eq("rejected", false)),
    )?;
    for facet in &own.facets {
        let facet = facet.facet.as_str();
        in_sql(tx, |sql| {
            if sql.dialect() == Dialect::Sqlite {
                sql.execute(
                    "DELETE FROM text_rows WHERE id IN (SELECT rowid FROM texts WHERE source = $1 AND facet = $2)",
                    params![layer, facet],
                )?;
            }
            sql.execute(
                "DELETE FROM texts WHERE source = $1 AND facet = $2",
                params![layer, facet],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

/// Replaces everything `source` said about `item`, inside `tx`, as [`Store::write_record`] says.
fn write_layer_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    owns: &Owns,
    item: &str,
    source: &str,
    write: &LayerWrite,
) -> Result<(Vec<String>, Vec<Notice>)> {
    let layer = &write.layer;
    let mut values: Vec<Placed> = layer.facets.iter().map(Placed::stated).collect();
    let own_rows: Vec<&OwnRows> = layer
        .own
        .iter()
        .chain(write.record.iter().flat_map(|r| r.own.iter()))
        .collect();
    match &write.record {
        Some(record) => values.extend(layers::put_record_in(tx, t, item, source, record)?),
        None => layers::clear_record_in(tx, t, item, source)?,
    }
    let (own_values, mut notices, wrote) = layers::put_own_in(tx, owns, item, source, &own_rows)?;
    values.extend(own_values);
    if write.record.is_none() && wrote {
        layers::mark_in(tx, t, item, source)?;
    }
    write_values_in(tx, t, item, source, &values)?;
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
    let new = match &write.parts {
        Some(parts) => {
            let (new, more) = put_parts_in(tx, t, owns, item, source, parts)?;
            notices.extend(more);
            new
        }
        None => Vec::new(),
    };
    Ok((new, notices))
}

/// Replaces the parts `layer` reported of `parent`, inside `tx`, as [`Store::put_parts`] says.
fn put_parts_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    owns: &Owns,
    parent: &str,
    layer: &str,
    parts: &[(Item, Enrichment)],
) -> Result<(Vec<String>, Vec<Notice>)> {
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
    let mut notices = Vec::new();
    for (part, values) in parts {
        put_item_in(tx, t, part)?;
        let write = LayerWrite {
            layer: values.clone(),
            ..LayerWrite::default()
        };
        let (_, more) = write_layer_in(tx, t, owns, &part.id, layer, &write)?;
        notices.extend(more);
        let selector = part.part_of.as_ref().map(|o| o.selector.clone());
        if before.get(&part.id) != Some(&selector) {
            new.push(part.id.clone());
        }
    }
    let kept: BTreeSet<&str> = parts.iter().map(|(p, _)| p.id.as_str()).collect();
    for gone in before.keys().filter(|id| !kept.contains(id.as_str())) {
        remove_in(tx, t, owns, gone)?;
    }
    Ok((new, notices))
}

/// `parts` in the store's order: by their first position, then where their selector starts, then by key.
pub(crate) fn part_order(parts: &mut [Item]) {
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
}

/// Replaces `source`'s facet values of `item` with `values`, and their texts, kept in SQL beside them.
fn write_values_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    source: &str,
    values: &[Placed],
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
    for placed in values {
        let value = &placed.value;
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
                position: placed.position,
                own: placed.own.clone(),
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
        let write = LayerWrite {
            layer: layer.clone(),
            ..LayerWrite::default()
        };
        self.write_record(item, source, &write).map(|_| ())
    }

    fn write_record(
        &mut self,
        item: &str,
        layer: &str,
        write: &LayerWrite,
    ) -> Result<(Vec<String>, Vec<Notice>)> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records
            .write(|tx| write_layer_in(tx, t, owns, item, layer, write))
    }

    fn declare_records(&mut self, layer: &str, decls: &[RecordDecl]) -> Result<Declared> {
        let mut declared = Declared::default();
        for decl in decls {
            self.declare_one(layer, decl, &mut declared)?;
        }
        Ok(declared)
    }

    fn record_tables(&self) -> Result<Vec<RecordTable>> {
        self.registry()
    }

    fn drop_records(&mut self, layer: &str, record: &str) -> Result<bool> {
        let name = own::schema_name(layer, record);
        let Some(mut row) = self.registry()?.into_iter().find(|r| r.name == name) else {
            return Ok(false);
        };
        let t = &self.tables;
        let attached = self.owns.get(&name);
        self.records.write(|tx| {
            if let Some(own) = attached {
                drop_own_values_in(tx, t, own)?;
                tx.delete_all(&own.table)?;
            }
            row.dropped = true;
            tx.put(&t.record_tables, &row)?;
            Ok::<_, Error>(())
        })?;
        self.owns.remove(&name);
        Ok(true)
    }

    fn put_parts(
        &mut self,
        parent: &str,
        layer: &str,
        parts: &[(Item, Enrichment)],
    ) -> Result<Vec<String>> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records
            .write(|tx| put_parts_in(tx, t, owns, parent, layer, parts).map(|(new, _)| new))
    }

    fn parts(&self, item: &str) -> Result<Vec<Item>> {
        let t = &self.tables;
        let mut parts: Vec<Item> = self.records.read(|tx| -> Result<Vec<Item>> {
            Ok(rows(tx.find(
                &t.items,
                &parts_of(item),
                &Order::by_key(),
                usize::MAX,
            )?))
        })?;
        part_order(&mut parts);
        Ok(parts)
    }

    fn remove_item(&mut self, id: &str) -> Result<()> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records.write(|tx| remove_in(tx, t, owns, id))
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
            position: None,
            own: None,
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
        self.records.read(|tx| {
            Ok(rows(
                tx.find(
                    &t.facet_values,
                    &Filter::eq("item", item).and(t.effective()),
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
        let t = &self.tables;
        let ids = compile(self.dialect(), t, &self.owns, query)?;
        let answered = || Filter::in_query("item", ids.clone());
        self.records.read(|tx| {
            let found: Vec<(String,)> = tx.select(&ids.clone().order(Order::asc("id")))?;
            let col = Expr::column;
            let counts: Vec<(String, String, i64)> = tx.select(
                &records::Query::table(&t.facet_values)
                    .filter(t.effective().and(answered()))
                    .select([
                        col(column::FACET),
                        col("text"),
                        Expr::count_distinct(col("item")),
                    ])
                    .group_by(&[column::FACET, "text"])
                    .order(Order::asc(column::FACET).then_asc("text")),
            )?;
            let places = tx.exists(&records::Query::table(&t.places).filter(answered()))?;
            let times = tx.exists(&records::Query::table(&t.times).filter(answered()))?;
            let relations = tx.exists(&records::Query::table(&t.relations).filter(answered()))?;
            Ok(QueryResult {
                ids: found.into_iter().map(|(id,)| id).collect(),
                counts: counts
                    .into_iter()
                    .map(|(facet, value, count)| FacetCount {
                        facet,
                        value,
                        count: count.unsigned_abs(),
                    })
                    .collect(),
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
        let t = &self.tables;
        let ids = compile(self.dialect(), t, &self.owns, query)?;
        let (width, height) = cell(zoom);
        let last = i64::from((1u32 << zoom) - 1);
        let col = Expr::column;
        let middle = |low: &str, high: &str| col(low).add(col(high)).div(Expr::value(2.0));
        let (lat, lon) = (middle("min_lat", "max_lat"), middle("min_lon", "max_lon"));
        // The column and row of each place's cell; the last cell takes the east and north edges.
        let x = lon
            .clone()
            .add(Expr::value(180.0))
            .div(Expr::value(width))
            .floor()
            .least(Expr::value(last))
            .named("x");
        let y = lat
            .clone()
            .add(Expr::value(90.0))
            .div(Expr::value(height))
            .floor()
            .least(Expr::value(last))
            .named("y");
        let cells: Vec<(i64, i64, i64, f64, f64)> = self.records.read(|tx| {
            tx.select(
                &records::Query::table(&t.places)
                    .filter(Filter::in_query("item", ids))
                    .select([
                        x,
                        y,
                        Expr::count_distinct(col("item")),
                        Expr::avg(lat),
                        Expr::avg(lon),
                    ])
                    .group_by(&["x", "y"])
                    .order(Order::asc("x").then_asc("y")),
            )
        })?;
        Ok(cells
            .into_iter()
            .map(|(x, y, count, lat, lon)| Cluster {
                x: u32::try_from(x).unwrap_or_default(),
                y: u32::try_from(y).unwrap_or_default(),
                count: count.unsigned_abs(),
                lat,
                lon,
            })
            .collect())
    }

    fn lines(&self, query: &Query) -> Result<Vec<Line>> {
        let t = &self.tables;
        let ids = compile(self.dialect(), t, &self.owns, query)?;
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
                    .and(Filter::in_query("item", ids.clone())),
                    &Order::by_key(),
                    usize::MAX,
                )?,
            )
            .into_iter()
            .map(|row| row.place)
            .collect();
            let relations: Vec<(String, Relation)> = rows(
                tx.find(
                    &t.relations,
                    &Filter::eq(column::RELATION_KIND, relation::TALKED_TO)
                        .and(Filter::in_query("item", ids.clone())),
                    &Order::asc("item").then_asc("source"),
                    usize::MAX,
                )?,
            )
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
        let t = &self.tables;
        let mut filter = Filter::in_query("item", compile(self.dialect(), t, &self.owns, query)?);
        if let Some(reason) = reason {
            filter = filter.and(Filter::eq(column::TIME_REASON, reason));
        }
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
        let t = &self.tables;
        let answered = Filter::in_query("item", compile(self.dialect(), t, &self.owns, query)?);
        self.records.read(|tx| {
            let edges: Vec<Relation> = rows(tx.find(
                &t.relations,
                &answered,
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

    fn record(&self, item: &str, layer: &str) -> Result<Option<Record>> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records
            .read(|tx| layers::record_in(tx, t, owns, item, layer))
    }

    fn records(&self, item: &str) -> Result<Vec<(String, Record)>> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records.read(|tx| {
            let mut found = Vec::new();
            for layer in layers::layers_in(tx, t, item)? {
                if let Some(record) = layers::record_in(tx, t, owns, item, &layer)? {
                    found.push((layer, record));
                }
            }
            Ok(found)
        })
    }

    fn layer_fields(&self, item: &str) -> Result<Vec<(String, String, Value)>> {
        Ok(self
            .records(item)?
            .into_iter()
            .flat_map(|(layer, record)| {
                record
                    .fields
                    .iter()
                    .map(|entry| {
                        (
                            layer.clone(),
                            entry.key().to_string(),
                            entry.value().clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect())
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
        let t = &self.tables;
        // A job under an id of its own keeps it, and the ids the database gives later are past it.
        self.records.write(|tx| {
            if job.id == 0 {
                Ok(tx.insert_assigned(&t.jobs, job)?.key)
            } else {
                tx.put(&t.jobs, job)?;
                Ok(job.id)
            }
        })
    }

    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>> {
        let t = &self.tables;
        let filter = state.map_or_else(Filter::all, |state| Filter::eq("state", state));
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.jobs,
                &filter,
                &by_priority(),
                usize::MAX,
            )?))
        })
    }

    fn job(&self, id: i64) -> Result<Option<Job>> {
        let t = &self.tables;
        self.records
            .read(|tx| Ok(tx.get(&t.jobs, &[Sql::from(id)])?.map(|stored| stored.row)))
    }

    fn duplicates(&self) -> Result<Vec<Vec<String>>> {
        let t = &self.tables;
        // The hashes more than one item has.
        let repeated = records::Query::table(&t.items)
            .columns(&["hash"])
            .filter(Filter::not_null("hash"))
            .group_by(&["hash"])
            .having(Expr::count().gt(Expr::value(1)));
        let rows: Vec<(String, String)> = self.records.read(|tx| {
            tx.select(
                &records::Query::table(&t.items)
                    .columns(&["hash", "id"])
                    .filter(Filter::in_query("hash", repeated))
                    .order(Order::asc("hash").then_asc("id")),
            )
        })?;
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for (hash, id) in rows {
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
            let seen = now_ms_in(tx)?;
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
        let t = &self.tables;
        self.records.write(|tx| {
            let now = now_ms_in(tx)?;
            // Every write is made over the row as read: a job another claimer took since is passed over. Writers of
            // the jobs queue on the table from their first write, so none crosses another on a row.
            let lapsed = tx.find(
                &t.jobs,
                &Filter::eq("state", state::RUNNING)
                    .and(Filter::is_null("lease_until").or(Filter::lt("lease_until", now))),
                &Order::by_key(),
                usize::MAX,
            )?;
            for stored in &lapsed {
                let queued = Job {
                    state: state::QUEUED.to_string(),
                    node: None,
                    lease_until: None,
                    ..stored.row.clone()
                };
                update_job_if(tx, t, stored, &queued)?;
            }
            let queued = tx.find(
                &t.jobs,
                &Filter::eq("state", state::QUEUED),
                &by_priority(),
                usize::MAX,
            )?;
            let busy: BTreeSet<(String, String)> = tx
                .select::<(String, String)>(
                    &records::Query::table(&t.jobs)
                        .columns(&["item", "task"])
                        .filter(Filter::in_list("state", [state::QUEUED, state::RUNNING]))
                        .distinct(),
                )?
                .into_iter()
                .collect();
            let mut claimed = Vec::new();
            for stored in &queued {
                if claimed.len() >= limit {
                    break;
                }
                let job = &stored.row;
                let waits = job
                    .requires
                    .iter()
                    .any(|task| busy.contains(&(job.item.clone(), task.clone())));
                if (job.priority <= priority::IDLE && !idle) || waits || !node.meets(&job.needs) {
                    continue;
                }
                let running = Job {
                    state: state::RUNNING.to_string(),
                    node: Some(node.id.clone()),
                    lease_until: Some(now.saturating_add(millis(lease))),
                    attempts: job.attempts + 1,
                    ..job.clone()
                };
                if update_job_if(tx, t, stored, &running)? {
                    claimed.push(running);
                }
            }
            Ok(claimed)
        })
    }

    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool> {
        let t = &self.tables;
        self.records.write(|tx| {
            let Some(stored) = held(tx, t, id, node)? else {
                return Ok(false);
            };
            let renewed = Job {
                lease_until: Some(now_ms_in(tx)?.saturating_add(millis(lease))),
                ..stored.row.clone()
            };
            update_job_if(tx, t, &stored, &renewed)
        })
    }

    fn finish(&mut self, job: &Job, node: &str) -> Result<bool> {
        let t = &self.tables;
        self.records.write(|tx| {
            let Some(stored) = held(tx, t, job.id, node)? else {
                return Ok(false);
            };
            let ended = Job {
                node: Some(node.to_string()),
                lease_until: None,
                ..job.clone()
            };
            update_job_if(tx, t, &stored, &ended)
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
            let now = now_ms_in(tx)?;
            Ok(tx
                .get(&t.leases, &[Sql::from(name)])?
                .map(|stored| stored.row)
                .filter(|lease| lease.until >= now)
                .map(|lease| lease.holder))
        })
    }
}
