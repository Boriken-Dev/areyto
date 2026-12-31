//! The store on coqui-db's records, in the database a [`Location`] names: typed columns for facet values, a text index
//! of their words, a bounds index of places.
//!
//! Items, entities, relations, places, links, people's state, stale marks, collections and their members, nodes,
//! playlists, settings, facet definitions, people's records, entries, the audit, leases, facet values, times, jobs and
//! events are kept as records, their models' fields as typed columns, and so are providers' records, each part
//! of a record in a table of its own, and providers' own tables, each a record schema of its own. A query compiles to one typed set operation of item ids (an
//! intersection for `all`, a union within `any`, a difference for `not`), which the counts, views, clusters,
//! histogram and graph read through as a subquery, in the same statement. The text and bounds indexes are the record
//! tables' own, kept by coqui-db with every write.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use areyto_api::facets::{FacetDef, FacetValue, Relation, Selector};
use areyto_api::guatiao::{Timestamp, Value, Walk};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{Notice, OwnRows, Record, RecordDecl};
use areyto_api::names::{self, place_reason, relation};
use areyto_api::place::PlaceValue;
use coqui_access_kit::db::{AccessTables, TableNames};
use coqui_db::records::{
    self, Area, Expr, Filter, Order, RecordSchema, RecordTx, Retire, Step, Stored, Words,
};
use coqui_db::{Database, ErrorKind, Location, Value as DbValue};

use crate::collections::Collection;
use crate::entities::Graph;
use crate::facets::{filed_as, indexed};
use crate::jobs::{Job, state};
use crate::model::{Item, Visibility};
use crate::nodes::{Needs, Node};
use crate::pair::{MetaLink, link_state};
use crate::places::{Bounds, Cluster, Line, cell, lines};
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::query::{self, Query, Term, field, op};
use crate::scan::{ReaderSeen, Readers};
use crate::state::{Place, Play, SITTING, UserState};
use crate::store::joined;
use crate::store::layers::{self, Owns, Placed};
use crate::store::own::{self, Change, OwnTable};
use crate::store::queue;
use crate::store::tables::{
    self, AUDIT_ID, EVENT_ID, Member, PLAY_ID, PlaceRow, ROW_ID, RelationRow, Setting, StaleRow,
    Tables, TimeRow, ValueRow, column, words_of,
};
use crate::store::{
    Declared, EVENTS_CHANNEL, EntryRow, EventRow, FacetCount, LayerWrite, Leases, Listener,
    QueryResult, RecordTable, Store,
};
use crate::store::{upgrade, visible};
use crate::times::{Bucket, histogram, span};
use crate::{Error, Result, Settings, views, wire};

/// How many times an audit line is numbered again when another connection took its number first.
const AUDIT_TRIES: usize = 16;

/// How many times a person's state is read again when another connection wrote it first.
const STATE_TRIES: usize = 16;

/// How many items one statement finds the entries of when they are to be read again: far below either database's
/// limit on a statement's parameters.
const RESCAN_BATCH: usize = 1_000;

/// The store, in the database its location names.
pub struct DbStore {
    // Dropped before `held`: a test's schema outlives the connections to it.
    records: records::Store,
    tables: Tables,
    /// The providers' own tables attached, by record schema name.
    owns: Owns,
    settings: Settings,
    /// How long opening took, when it brought the catalog up from an older version.
    upgraded: Option<Duration>,
    held: Vec<Box<dyn Any + Send>>,
}

impl core::fmt::Debug for DbStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DbStore")
            .field("location", &self.records.database().map(Database::location))
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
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

/// `e` from opening the catalog's records, said as a refusal of the catalog when they are older than the oldest this
/// build opens, or lack what their version holds; `e` names the version they are at.
fn older_records(e: coqui_db::Error, records: &RecordSchema) -> Error {
    if matches!(e.kind(), ErrorKind::SchemaLacking | ErrorKind::Unsupported) {
        Error::Invalid(format!(
            "the catalog's records are not as this build keeps them, at version {} ({e}): a catalog at version 4 to 13 \
             is brought up by opening it once with an areyto build of main at commit 103d36ae, then with this build",
            records.version()
        ))
    } else {
        Error::Database(e)
    }
}

/// The records of `stored`, in order.
fn rows<T>(stored: Vec<Stored<T>>) -> Vec<T> {
    stored.into_iter().map(|s| s.row).collect()
}

/// Whether `error` is records' answer for a key already held, or a row changed since read.
fn is_conflict(error: &coqui_db::Error) -> bool {
    error.kind() == ErrorKind::Conflict
}

/// Changes `person`'s state of `item` (an empty one when they had none) by `change`, written only over the row as read,
/// so what another connection wrote since is read and changed in its turn. Answers the state as kept, and whether it
/// was hidden before.
fn change_state(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    person: &str,
    item: &str,
    change: impl Fn(&mut UserState),
) -> Result<(UserState, bool)> {
    let key = [DbValue::from(person), DbValue::from(item)];
    for _ in 0..STATE_TRIES {
        let kept = tx.get(&t.user_state, &key)?;
        let (mut state, revision) = match kept {
            Some(kept) => (kept.row, Some(kept.revision)),
            None => (
                UserState {
                    person: person.to_string(),
                    item: item.to_string(),
                    ..UserState::default()
                },
                None,
            ),
        };
        let hid = state.hidden;
        change(&mut state);
        let written = match revision {
            Some(revision) => tx.update_if(&t.user_state, &key, revision, &state),
            None => tx.insert(&t.user_state, &state),
        };
        match written {
            Ok(_) => return Ok((state, hid)),
            Err(e) if is_conflict(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Invalid(format!(
        "the person's state of {item} changed under each of {STATE_TRIES} writes"
    )))
}

/// The largest audit line number kept; 0 when none is.
fn last_audit(tx: &mut RecordTx<'_>, t: &Tables) -> Result<i64> {
    let last = tx.find(&t.audit, &Filter::all(), &Order::desc(AUDIT_ID), 1)?;
    Ok(match last.first().and_then(|stored| stored.key.first()) {
        Some(DbValue::Int(id)) => *id,
        _ => 0,
    })
}

/// The database's clock in milliseconds since the Unix epoch, read in a records transaction: claims and leases are
/// judged on one clock however many hosts share the catalog.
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

impl DbStore {
    /// The store in the database `location` names: a file (created if missing) or memory ([`Location::file`],
    /// [`Location::memory`]), or any other the location can name.
    ///
    /// Waits as long on a lock as coqui-db's defaults say (30 s for a busy file, 15 s for a lock).
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the database cannot be reached or its tables cannot be made or are newer than this
    /// build's; [`Error::Invalid`] for a catalog older than the oldest this build opens (records version 14), left
    /// as it was.
    pub fn open(location: Location, settings: Settings) -> Result<DbStore> {
        DbStore::at(location, None, settings)
    }

    /// As [`DbStore::open`], logging in with `password` when the location names none (a password kept in a file of
    /// its own rather than in the location).
    ///
    /// # Errors
    ///
    /// As [`DbStore::open`].
    pub fn open_with_password(
        location: Location,
        password: Option<&str>,
        settings: Settings,
    ) -> Result<DbStore> {
        DbStore::at(location, password, settings)
    }

    /// A store in memory, gone with its last connection.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when the database cannot start.
    pub fn in_memory(settings: Settings) -> Result<DbStore> {
        DbStore::at(Location::memory(), None, settings)
    }

    fn at(location: Location, password: Option<&str>, settings: Settings) -> Result<DbStore> {
        let tables = Tables::new();
        let ran = Arc::new(AtomicBool::new(false));
        let schema = tables.schema(&ran)?;
        let began = std::time::Instant::now();
        let mut builder = Database::builder(location);
        if let Some(password) = password {
            builder = builder.password(password);
        }
        let records = records::Store::with_database(builder.open()?, &schema)
            .map_err(|e| older_records(e, &schema))?;
        let mut store = DbStore {
            records,
            tables,
            owns: Owns::new(),
            settings,
            upgraded: None,
            held: Vec::new(),
        };
        let moved = upgrade::move_readers(&store.records, &store.tables)?;
        store.upgraded = (moved || ran.load(Ordering::Relaxed)).then(|| began.elapsed());
        store.open_owns()?;
        Ok(store)
    }

    /// How long opening took, when this opening brought the catalog up from an older version.
    pub fn upgraded(&self) -> Option<Duration> {
        self.upgraded
    }

    /// One write of the catalog with its leases ([`crate::nodes::LEADER`] names the node that runs once-only work).
    /// `work` may run again when another writer got in first.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] for what `work` or the write answers.
    pub fn leases<T>(
        &self,
        mut work: impl FnMut(&Leases, &mut RecordTx<'_>) -> coqui_db::Result<T>,
    ) -> Result<T> {
        let leases = &self.tables.leases;
        Ok(self.records.write(|tx| work(leases, tx))?)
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
                        tx.delete(&t.record_tables, &[DbValue::from(name.as_str())])?;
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
                let mut next = new;
                next.row.version = next_version;
                next.row.generation = row.generation + 1;
                let step = Step::copy(&old.table, &table, Ok);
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

    /// The items `layer` has said something about, in order, judged from more than the record layers it wrote, which a
    /// table new to the layer never had: those it holds a record of; those a job of its task finished for, the one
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

    /// Clears the stamp of every entry whose item is one of `items`, so the next scan reads each again.
    fn rescan(&self, items: &[String]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let t = &self.tables;
        self.records.write(|tx| {
            // A list is one parameter per item: a type's items can pass a database's limit on a statement's parameters.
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

    /// Keeps `event` for whoever reads the catalog's events, heard by `audience` (as the caller encodes it), and
    /// answers its id. Ids grow with each event and are never given twice, a pruned event's included. Where the
    /// database listens ([`DbStore::listens`]), the id is announced on [`EVENTS_CHANNEL`] in the same transaction, so a
    /// listener hears it once, after the row can be read.
    ///
    /// # Errors
    ///
    /// [`Error::Value`] when the event has no Guatiao value, [`Error::Database`] when it cannot be written.
    pub fn put_event<T: Walk + ?Sized>(&mut self, audience: &str, event: &T) -> Result<i64> {
        let event: Value = wire::decode(&wire::encode(event)?)?;
        let t = &self.tables;
        let listens = self.records.listens();
        self.records.write(|tx| {
            let row = EventRow {
                id: 0,
                audience: audience.to_string(),
                event: event.clone(),
                at: now_ms_in(tx)?,
            };
            let id = tx.insert_assigned(&t.events, &row)?.key;
            if listens {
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
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.events, &[DbValue::from(id)])?
                .map(|stored| stored.row))
        })
    }

    /// Up to `limit` events with ids above `after`, oldest first.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be read.
    pub fn events_after(&self, after: i64, limit: usize) -> Result<Vec<EventRow>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(tx.find(
                &t.events,
                &Filter::gt(EVENT_ID, after),
                &Order::by_key(),
                limit,
            )?))
        })
    }

    /// The largest event id kept; 0 when none is.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when it cannot be read.
    pub fn last_event(&self) -> Result<i64> {
        let t = &self.tables;
        self.records.read(|tx| {
            let last = tx.find(&t.events, &Filter::all(), &Order::desc(EVENT_ID), 1)?;
            Ok(last.first().map_or(0, |stored| stored.row.id))
        })
    }

    /// Forgets the events kept longer ago than `kept`, by the database's clock; how many.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] when they cannot be removed.
    pub fn prune_events(&mut self, kept: Duration) -> Result<u64> {
        let t = &self.tables;
        self.records.write(|tx| {
            let before = now_ms_in(tx)?.saturating_sub(millis(kept));
            Ok(tx.delete_where(&t.events, &Filter::lt("at", before))?)
        })
    }

    /// Checks every table, column and index of the catalog against what this build declares, which an open of a catalog
    /// already at its version does not. It changes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] naming what is missing or otherwise than declared.
    pub fn check(&self) -> Result<()> {
        Ok(self.records.check()?)
    }

    /// Whether the database announces to its listeners ([`DbStore::listen`]): several processes may then share the
    /// catalog, each hearing of the others' events.
    pub fn listens(&self) -> bool {
        self.records.listens()
    }

    /// Listens on `channels` on a connection of its own, where the database [listens](DbStore::listens):
    /// [`EVENTS_CHANNEL`] hears each event's id as it commits. Notifications sent while the connection was down are
    /// lost; the listener then answers [`Heard::Reconnected`](crate::store::Heard::Reconnected) or `Lagged`, and the
    /// reader reads again.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] where the database does not listen (`Unsupported`: one process holds it) or when the server
    /// cannot be reached.
    pub fn listen(&self, channels: &[&str]) -> Result<Listener> {
        Ok(self.records.listen(channels)?)
    }

    /// Keeps `guard` until the store is dropped, after its connections close: what a test's own schema
    /// needs.
    #[doc(hidden)]
    #[must_use]
    pub fn holding(mut self, guard: impl Any + Send) -> DbStore {
        self.held.push(Box::new(guard));
        self
    }

    /// This connection given over to the people's records: coqui-access-kit's tables in the catalog's own schema, on
    /// its pool alone, so nothing the store does elsewhere (a scan, a drawing) holds them up.
    pub fn into_people(self) -> People {
        People {
            tables: AccessTables::new(Arc::new(self.records), TableNames::default()),
            _held: std::sync::Mutex::new(self.held),
        }
    }
}

/// A catalog's people's records, on a connection of their own ([`DbStore::into_people`]). Clones of
/// [`tables`](People::tables) keep the connection; keep this value for as long as they are used.
pub struct People {
    // Dropped before `_held`, as the store's connections are.
    tables: AccessTables,
    // Never touched again: the mutex only makes the value shareable between threads.
    _held: std::sync::Mutex<Vec<Box<dyn Any + Send>>>,
}

impl core::fmt::Debug for People {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("People")
            .field("tables", &self.tables)
            .finish_non_exhaustive()
    }
}

impl People {
    /// The tables: each kind's records through [`AccessTables::table`], an account's all through
    /// [`AccessTables::remove_account`].
    pub fn tables(&self) -> &AccessTables {
        &self.tables
    }
}

/// Every item's id.
fn all_items(t: &Tables) -> records::Query {
    records::Query::table(&t.items)
}

/// The item ids one term matches, for `person`.
fn term_ids(t: &Tables, owns: &Owns, person: Option<&str>, term: &Term) -> Result<records::Query> {
    if let Some(filter) = item_filter(t, person, term)? {
        return Ok(all_items(t).filter(filter));
    }
    if let Some(query) = joined::term(owns, term, all_items(t))? {
        return Ok(query);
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
        op::TEXT => text_term(t, term),
        op::DURING => during(t, term)?,
        op::WITHIN => within(t, term)?,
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

/// The items with a text value that stands holding `term`'s words in a row, in order, of its facet unless it is any
/// text: the term is folded and split into words as the values were ([`tables::words`]).
fn text_term(t: &Tables, term: &Term) -> records::Query {
    let values = records::Query::table(&t.facet_values).columns(&["item"]);
    // A term without a letter or a digit has no word to look for, and coqui-db refuses such a search.
    let Ok(words) = Words::phrase(&tables::fold(&term.value)) else {
        return values.filter(Filter::in_list(ROW_ID, Vec::<DbValue>::new()));
    };
    let mut filter = Filter::matches(column::WORDS, words).and(t.effective());
    if term.facet != field::ANY_TEXT {
        filter = filter.and(Filter::eq(column::FACET, term.facet.as_str()));
    }
    values.filter(filter)
}

/// The items with a time that overlaps `term`'s span, of its reason unless it is any time. An instant is compared
/// whole (seconds, nanoseconds) with the span's bounds, which are whole seconds; a time with no end ends at its start.
fn during(t: &Tables, term: &Term) -> Result<records::Query> {
    let (from, to) = span(&term.value)?;
    let times = records::Query::table(&t.times).columns(&["item"]);
    let Ok(from) = Timestamp::from_unix(from, 0) else {
        // A span from past the year 9999 holds no time a catalog keeps.
        return Ok(times.filter(Filter::in_list(ROW_ID, Vec::<DbValue>::new())));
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

/// The items with a place wholly inside `term`'s box, edges included, of its reason unless it is any place: the
/// places' bounds index narrows, their columns decide.
fn within(t: &Tables, term: &Term) -> Result<records::Query> {
    let b = Bounds::parse(&term.value)?;
    let places = records::Query::table(&t.places).columns(&["item"]);
    let sides = [b.west, b.east, b.south, b.north];
    // No place lies inside a side that is not a number; an infinite side lies beyond every finite one, and coqui-db
    // takes finite sides only.
    if sides.iter().any(|side| side.is_nan()) {
        return Ok(places.filter(Filter::in_list(ROW_ID, Vec::<DbValue>::new())));
    }
    let [min_x, max_x, min_y, max_y] = sides.map(|side| side.clamp(f64::MIN, f64::MAX));
    let mut filter = Filter::within(Area {
        min_x,
        max_x,
        min_y,
        max_y,
    });
    if term.facet != field::ANY_PLACE {
        filter = filter.and(Filter::eq(column::PLACE_REASON, term.facet.as_str()));
    }
    Ok(places.filter(filter))
}

/// The item's own column `term` compares, when its facet names one.
fn item_column(term: &Term) -> Option<&'static str> {
    match term.facet.as_str() {
        field::TYPE => Some("content_type"),
        field::KIND => Some("item_kind"),
        field::TEMPORALITY => Some(column::TEMPORALITY),
        field::STRUCTURE => Some(column::STRUCTURE),
        field::PART => Some(column::PART_LAYER),
        field::PARENT => Some("parent"),
        field::LIBRARY => Some("library"),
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

/// The items whose state `person` keeps answers one word of a [`field::STATE`] term ([`query::state`]).
fn state_word(t: &Tables, person: &str, word: &str) -> Result<Filter> {
    let kept = match word.trim() {
        query::state::GOING => Filter::gt("position_ms", 0i64).or(Filter::gt("unit", 0i64)),
        query::state::PLAYED => Filter::gt("played", 0i64),
        query::state::FAVOURITE => Filter::eq("favourite", true),
        query::state::RATED => Filter::not_null("rating"),
        other => {
            return Err(Error::Invalid(format!(
                "'{other}' is no word of '{}': {}",
                field::STATE,
                query::state::ALL.join(", ")
            )));
        }
    };
    Ok(Filter::in_query(
        "id",
        records::Query::table(&t.user_state)
            .columns(&["item"])
            .filter(Filter::eq("person", person).and(kept)),
    ))
}

/// A term on [`field::PLAYED_WITHIN`], as a filter of the items: those the query's person's log has a sitting with,
/// heard of in the last `<N>d` days, `=` or `!=`. A query with no person answers no item for it.
fn played_within(t: &Tables, person: Option<&str>, term: &Term) -> Result<Filter> {
    let days: i64 = term
        .value
        .trim()
        .strip_suffix('d')
        .and_then(|days| days.parse::<u32>().ok())
        .map(i64::from)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "'{}' takes a number of days (30d), not '{}'",
                field::PLAYED_WITHIN,
                term.value
            ))
        })?;
    let since = days_before(crate::visibility::now()?, days)?;
    let played = match person {
        Some(person) => Filter::in_query(
            "id",
            records::Query::table(&t.plays)
                .columns(&["item"])
                .filter(Filter::eq("person", person).and(Filter::ge("heard", since))),
        ),
        None => Filter::in_list("id", Vec::<DbValue>::new()),
    };
    match term.op.as_str() {
        op::EQ => Ok(played),
        op::NE => Ok(played.not()),
        other => Err(Error::Invalid(format!(
            "'{other}' does not apply to '{}'",
            field::PLAYED_WITHIN
        ))),
    }
}

/// The instant `days` days before `now`, no earlier than the Unix epoch.
fn days_before(now: Timestamp, days: i64) -> Result<Timestamp> {
    let seconds = now.seconds().saturating_sub(days.saturating_mul(86_400));
    Timestamp::from_unix(seconds.max(0), 0)
        .map_err(|e| Error::Invalid(format!("{days} days ago is no instant: {e:?}")))
}

/// Writes `place`, heard of at `at` on `target`, to the person's sitting with the item, or begins another when none
/// goes on: the last one was heard of more than [`SITTING`] ago, or played somewhere else.
fn log_play_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    person: &str,
    item: &str,
    place: Place,
    at: Timestamp,
    target: Option<&str>,
) -> Result<()> {
    let theirs = Filter::eq("person", person).and(Filter::eq("item", item));
    let newest = Order::desc("heard").then_desc(PLAY_ID);
    let going = tx
        .find(&t.plays, &theirs, &newest, 1)?
        .into_iter()
        .next()
        .filter(|last| {
            last.row.target.as_deref() == target
                && epoch_ms(at).saturating_sub(epoch_ms(last.row.heard)) <= millis(SITTING)
        });
    let (mut play, kept) = match going {
        Some(last) => (last.row, Some((last.key, last.revision))),
        None => (
            Play {
                person: person.to_string(),
                item: item.to_string(),
                id: 0,
                began: at,
                heard: at,
                position_ms: None,
                unit: None,
                finished: false,
                target: target.map(str::to_string),
            },
            None,
        ),
    };
    play.heard = at;
    match place {
        Place::At { position_ms, unit } => {
            play.position_ms = position_ms;
            play.unit = unit;
        }
        Place::Finished => play.finished = true,
    }
    match kept {
        Some((key, revision)) => {
            tx.update_if(&t.plays, &key, revision, &play)?;
        }
        None => {
            tx.insert_assigned(&t.plays, &play)?;
        }
    }
    Ok(())
}

/// A term on [`field::STATE`], as a filter of the items: what the query's person has done with them, `=`, `!=` or
/// `in` a list of words. A query with no person answers no item for it.
fn state_term(t: &Tables, person: Option<&str>, term: &Term) -> Result<Filter> {
    let words: Vec<&str> = match term.op.as_str() {
        op::EQ | op::NE => vec![term.value.as_str()],
        op::IN => term.value.split(',').collect(),
        other => {
            return Err(Error::Invalid(format!(
                "'{other}' does not apply to '{}'",
                field::STATE
            )));
        }
    };
    let mut filter: Option<Filter> = None;
    for word in words {
        let one = match person {
            Some(person) => state_word(t, person, word)?,
            None => {
                // The word is still checked, so a wrong one is refused whoever asks.
                let _ = state_word(t, "", word)?;
                Filter::in_list("id", Vec::<DbValue>::new())
            }
        };
        filter = Some(match filter {
            Some(earlier) => earlier.or(one),
            None => one,
        });
    }
    let filter = filter.unwrap_or_else(|| Filter::in_list("id", Vec::<DbValue>::new()));
    Ok(if term.op == op::NE {
        filter.not()
    } else {
        filter
    })
}

/// A term on one of the item's own columns or its visibility, as a filter of the items; `None` for any other term.
fn item_filter(t: &Tables, person: Option<&str>, term: &Term) -> Result<Option<Filter>> {
    if term.facet == field::VISIBILITY {
        return visible::term(t, person, term).map(Some);
    }
    if term.facet == field::STATE {
        return state_term(t, person, term).map(Some);
    }
    if term.facet == field::PLAYED_WITHIN {
        return played_within(t, person, term).map(Some);
    }
    item_column(term)
        .map(|column| item_term(column, term))
        .transpose()
}

/// Every caller's query goes through here ([`DbStore::compiled`]): unless a term names the visibility, only what is
/// in view of the query's person is answered. `anything_out` says whether anything is out of their view at all: when
/// nothing is, the rule is left out, and a page of everything costs what it did before items had a visibility.
fn compile(t: &Tables, owns: &Owns, q: &Query, anything_out: bool) -> Result<records::Query> {
    let mut items = all_items(t);
    if anything_out && !q.names_visibility() {
        items = items.filter(visible::in_view(t, q.person.as_deref()));
    }
    terms(t, owns, q, items)
}

/// The ids `q`'s terms answer from `items`, as one set operation: the items, intersected with each `all`
/// term's and with the union of the `any` terms', less each `not` term's. An `all` or `not` term on an item's own
/// column filters the items instead: each set operation reads its side again and sorts what it merges, and a
/// database may sort the derived table an intersection becomes when a difference follows it.
fn terms(t: &Tables, owns: &Owns, q: &Query, items: records::Query) -> Result<records::Query> {
    let person = q.person.as_deref();
    let mut ids = items;
    let mut intersected = Vec::new();
    for term in &q.all {
        match item_filter(t, person, term)? {
            Some(filter) => ids = ids.filter(filter),
            None => intersected.push(term_ids(t, owns, person, term)?),
        }
    }
    let mut any: Option<records::Query> = None;
    for term in &q.any {
        let next = term_ids(t, owns, person, term)?;
        any = Some(match any {
            None => next,
            Some(earlier) => earlier.union(next),
        });
    }
    let mut excepted = Vec::new();
    for term in &q.not {
        match item_filter(t, person, term)? {
            // An item whose column is empty is not one the term answers, so it stays.
            Some(filter) => ids = ids.filter(filter.not()),
            None => excepted.push(term_ids(t, owns, person, term)?),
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
    visible::put_item_in(tx, t, item)
}

/// Removes `id` and what is said about it, its rows in every provider's table this store has attached included; its
/// parts first.
fn remove_in(tx: &mut RecordTx<'_>, t: &Tables, owns: &Owns, id: &str) -> Result<()> {
    let parts: Vec<(String,)> = tx.select(&all_items(t).filter(parts_of(id)))?;
    for (part,) in &parts {
        remove_in(tx, t, owns, part)?;
    }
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
    tx.delete_where(&t.plays, &of_item)?;
    tx.delete_where(&t.jobs, &of_item)?;
    tx.delete(&t.items, &[DbValue::from(id)])?;
    visible::removed_in(tx, t, id)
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

/// Removes the facet values `own`'s rows held, of every item.
fn drop_own_values_in(tx: &mut RecordTx<'_>, t: &Tables, own: &OwnTable) -> Result<()> {
    tx.delete_where(
        &t.facet_values,
        &Filter::eq(column::VALUE_SOURCE, own.row.layer.as_str())
            .and(Filter::eq("own", own.row.record.as_str()))
            .and(Filter::eq("rejected", false)),
    )?;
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
    tx.delete_where(&t.places, &of_layer(item, source))?;
    for place in &layer.places {
        let b = Bounds::of(&place.geometry)?;
        tx.insert_assigned(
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
        )?;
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

/// Replaces `source`'s facet values of `item` with `values`, a text value's words with it.
fn write_values_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    source: &str,
    values: &[Placed],
) -> Result<()> {
    tx.delete_where(&t.facet_values, &values_of_layer(item, source))?;
    for placed in values {
        let value = &placed.value;
        let (text, num) = indexed(&value.value)?;
        let mut row = ValueRow {
            item: item.to_string(),
            text,
            num,
            rejected: false,
            value: FacetValue {
                source: source.to_string(),
                ..value.clone()
            },
            position: placed.position,
            own: placed.own.clone(),
            words: None,
        };
        row.words = words_of(&row);
        tx.insert_assigned(&t.facet_values, &row)?;
    }
    Ok(())
}

impl DbStore {
    /// The items `query` matches, by id, and the views they fill; their facet counts when `counted`.
    fn answer(&self, query: &Query, counted: bool) -> Result<QueryResult> {
        let t = &self.tables;
        let ids = self.compiled(query)?;
        let answered = || Filter::in_query("item", ids.clone());
        self.records.read(|tx| {
            let found: Vec<(String,)> = tx.select(&ids.clone().order(Order::asc("id")))?;
            let col = Expr::column;
            let counts: Vec<(String, String, i64)> = if counted {
                tx.select(
                    &records::Query::table(&t.facet_values)
                        .filter(t.effective().and(answered()))
                        .select([
                            col(column::FACET),
                            col("text"),
                            Expr::count_distinct(col("item")),
                        ])
                        .group_by(&[column::FACET, "text"])
                        .order(Order::asc(column::FACET).then_asc("text")),
                )?
            } else {
                Vec::new()
            };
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

    /// `q` as one set operation of item ids ([`compile`]), having asked whether anything is out of its person's view.
    fn compiled(&self, q: &Query) -> Result<records::Query> {
        let t = &self.tables;
        let anything_out = self
            .records
            .read(|tx| Ok::<_, Error>(tx.exists(&visible::out_of_view(t, q.person.as_deref()))?))?;
        compile(t, &self.owns, q, anything_out)
    }
}

impl Store for DbStore {
    fn put_item(&mut self, item: &Item) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| put_item_in(tx, t, item))
    }

    fn items(&self, ids: &[String]) -> Result<Vec<Item>> {
        let t = &self.tables;
        let mut found: BTreeMap<String, Item> = self.records.read(|tx| {
            Ok::<_, Error>(
                rows(tx.find(
                    &t.items,
                    &Filter::in_list("id", ids.iter().map(String::as_str)),
                    &Order::by_key(),
                    usize::MAX,
                )?)
                .into_iter()
                .map(|item| (item.id.clone(), item))
                .collect(),
            )
        })?;
        Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
    }

    fn values_of(&self, ids: &[String]) -> Result<BTreeMap<String, Vec<FacetValue>>> {
        let t = &self.tables;
        let found = self.records.read(|tx| {
            Ok::<_, Error>(rows(
                tx.find(
                    &t.facet_values,
                    &Filter::in_list("item", ids.iter().map(String::as_str)).and(t.effective()),
                    &Order::asc("item")
                        .then_asc(column::FACET)
                        .then_asc("text")
                        .then_asc(column::VALUE_SOURCE),
                    usize::MAX,
                )?,
            ))
        })?;
        let mut by_item: BTreeMap<String, Vec<FacetValue>> = BTreeMap::new();
        for row in found {
            by_item.entry(row.item).or_default().push(row.value);
        }
        Ok(by_item)
    }

    fn user_states(&self, person: &str, ids: &[String]) -> Result<BTreeMap<String, UserState>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(
                tx.find(
                    &t.user_state,
                    &Filter::eq("person", person)
                        .and(Filter::in_list("item", ids.iter().map(String::as_str))),
                    &Order::by_key(),
                    usize::MAX,
                )?,
            )
            .into_iter()
            .map(|state| (state.item.clone(), state))
            .collect())
        })
    }

    fn query_sorted(&self, query: &Query, sort: &str, counts: bool) -> Result<QueryResult> {
        let mut result = self.answer(query, counts)?;
        match sort {
            query::sort::ID => {}
            query::sort::PLAYED => {
                let Some(person) = query.person.as_deref() else {
                    return Ok(result);
                };
                let t = &self.tables;
                let ids = self.compiled(query)?;
                let played: Vec<(String,)> = self.records.read(|tx| {
                    tx.select(
                        &records::Query::table(&t.user_state)
                            .columns(&["item"])
                            .filter(
                                Filter::eq("person", person)
                                    .and(Filter::not_null("last_played"))
                                    .and(Filter::in_query("item", ids)),
                            )
                            .order(Order::desc("last_played").then_asc("item")),
                    )
                })?;
                let first: BTreeSet<&str> = played.iter().map(|(id,)| id.as_str()).collect();
                let rest = result
                    .ids
                    .iter()
                    .filter(|id| !first.contains(id.as_str()))
                    .cloned();
                let ordered: Vec<String> =
                    played.iter().map(|(id,)| id.clone()).chain(rest).collect();
                result.ids = ordered;
            }
            other => {
                return Err(Error::Invalid(format!(
                    "'{other}' is no order: {}",
                    query::sort::ALL.join(", ")
                )));
            }
        }
        Ok(result)
    }

    fn item(&self, id: &str) -> Result<Option<Item>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.items, &[DbValue::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn set_visibility(&mut self, items: &[String], visibility: &Visibility) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            for item in items {
                let mut row = tx
                    .get(&t.items, &[DbValue::from(item.as_str())])?
                    .ok_or_else(|| Error::NotFound(format!("item '{item}'")))?
                    .row;
                row.visibility = visibility.clone();
                tx.put(&t.items, &row)?;
                visible::refresh_in(tx, t, item)?;
            }
            Ok(())
        })
    }

    fn temporary_ended(&self, now: Timestamp) -> Result<Vec<Item>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(rows(
                tx.find(
                    &t.items,
                    &Filter::eq(column::VISIBILITY, names::visibility::TEMPORARY)
                        .and(Filter::le(column::VISIBILITY_UNTIL, now)),
                    &Order::by_key(),
                    usize::MAX,
                )?,
            ))
        })
    }

    fn seen(&self, within: &Query, ids: &[String]) -> Result<Vec<String>> {
        let t = &self.tables;
        let answered = self.compiled(within)?;
        let mut kept = BTreeSet::new();
        self.records.read(|tx| -> Result<()> {
            for chunk in ids.chunks(RESCAN_BATCH) {
                let found: Vec<(String,)> = tx.select(
                    &all_items(t).columns(&["id"]).filter(
                        Filter::in_list("id", chunk.iter().map(String::as_str))
                            .and(Filter::in_query("id", answered.clone())),
                    ),
                )?;
                kept.extend(found.into_iter().map(|(id,)| id));
            }
            Ok(())
        })?;
        Ok(ids
            .iter()
            .filter(|id| kept.contains(*id))
            .cloned()
            .collect())
    }

    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>> {
        let t = &self.tables;
        self.records.write(|tx| {
            let mut notices = Vec::new();
            for def in defs {
                let existing = tx
                    .get(&t.facet_defs, &[DbValue::from(def.id.as_str())])?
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
                .get(&t.facet_defs, &[DbValue::from(id)])?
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

    fn members(&self, item: &str) -> Result<Vec<Item>> {
        let t = &self.tables;
        let mut members: Vec<Item> = self.records.read(|tx| -> Result<Vec<Item>> {
            Ok(rows(tx.find(
                &t.items,
                &Filter::eq("parent", item),
                &Order::by_key(),
                usize::MAX,
            )?))
        })?;
        part_order(&mut members);
        Ok(members)
    }

    fn empty_groups(&self, library: &str) -> Result<Vec<String>> {
        let t = &self.tables;
        let made = records::Query::table(&t.items)
            .columns(&["id"])
            .filter(
                Filter::eq("library", library)
                    .and(Filter::prefix("id", &format!("{library}:group:"))),
            )
            .order(Order::asc("id"));
        let holding = records::Query::table(&t.items)
            .columns(&["parent"])
            .filter(Filter::not_null("parent"))
            .group_by(&["parent"]);
        // Compared here: the database is not asked for a "not in" over a column that may be empty.
        let (made, holding): (Vec<(String,)>, Vec<(String,)>) = self
            .records
            .read(|tx| Ok::<_, Error>((tx.select(&made)?, tx.select(&holding)?)))?;
        let holding: BTreeSet<String> = holding.into_iter().map(|(id,)| id).collect();
        Ok(made
            .into_iter()
            .map(|(id,)| id)
            .filter(|id| !holding.contains(id))
            .collect())
    }

    fn remove_item(&mut self, id: &str) -> Result<()> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records.write(|tx| remove_in(tx, t, owns, id))
    }

    fn remove_items(&mut self, ids: &[String]) -> Result<()> {
        let (t, owns) = (&self.tables, &self.owns);
        self.records.write(|tx| {
            for id in ids {
                remove_in(tx, t, owns, id)?;
            }
            Ok(())
        })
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
            words: None,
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
        self.answer(query, true)
    }

    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>> {
        let deepest = self.settings.max_zoom.min(crate::Settings::DEEPEST);
        if zoom > deepest {
            return Err(Error::Invalid(format!(
                "zoom {zoom} is past the store's max_zoom of {deepest}"
            )));
        }
        let t = &self.tables;
        let ids = self.compiled(query)?;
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
        let ids = self.compiled(query)?;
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
        let mut filter = Filter::in_query("item", self.compiled(query)?);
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
        let answered = Filter::in_query("item", self.compiled(query)?);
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
                    tx.get(&t.entities, &[DbValue::from(id)])?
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
                .get(&t.collections, &[DbValue::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            let collection = tx
                .get(&t.collections, &[DbValue::from(id)])?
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

    fn collection_items(&self, id: &str, within: &Query) -> Result<Vec<String>> {
        let collection = self
            .collection(id)?
            .ok_or_else(|| Error::NotFound(format!("collection '{id}'")))?;
        if let Some(query) = &collection.query {
            let ids = self.compiled(&query.and(within)?)?;
            let found: Vec<(String,)> = self
                .records
                .read(|tx| tx.select(&ids.order(Order::asc("id"))))?;
            return Ok(found.into_iter().map(|(id,)| id).collect());
        }
        let order = if collection.ordered {
            Order::asc("position")
        } else {
            Order::asc("item")
        };
        let t = &self.tables;
        let members: Vec<String> = self.records.read(|tx| -> Result<Vec<String>> {
            Ok(rows(tx.find(
                &t.members,
                &Filter::eq("collection", id),
                &order,
                usize::MAX,
            )?)
            .into_iter()
            .map(|member| member.item)
            .collect())
        })?;
        self.seen(within, &members)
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

    fn entry(&self, source: &str, key: &str) -> Result<Option<EntryRow>> {
        let t = &self.tables;
        self.records.read(|tx| {
            let found = tx.find(
                &t.entries,
                &Filter::eq("source", source).and(Filter::eq("key", key)),
                &Order::by_key(),
                1,
            )?;
            Ok(rows(found).into_iter().next())
        })
    }

    fn entries_in(&self, source: &str, folder: &str) -> Result<Vec<EntryRow>> {
        let t = &self.tables;
        let start = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let mut filter = Filter::eq("source", source).and(Filter::is_null("gone"));
        if !start.is_empty() {
            filter = filter.and(Filter::prefix("key", &start));
        }
        let found: Vec<EntryRow> = self.records.read(|tx| -> Result<_> {
            Ok(rows(tx.find(
                &t.entries,
                &filter,
                &Order::by_key(),
                usize::MAX,
            )?))
        })?;
        Ok(found
            .into_iter()
            .filter(|e| !e.key[start.len()..].contains('/'))
            .collect())
    }

    fn put_entry(&mut self, entry: &EntryRow) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.put(&t.entries, entry)?;
            Ok(())
        })
    }

    fn remove_entries(&mut self, source: &str) -> Result<usize> {
        let t = &self.tables;
        let removed = self.records.write(|tx| {
            let of_source = Filter::eq("source", source);
            tx.delete_where(&t.readers, &of_source)?;
            Ok::<_, Error>(tx.delete_where(&t.entries, &of_source)?)
        })?;
        Ok(usize::try_from(removed).unwrap_or(usize::MAX))
    }

    fn readers(&self, source: &str) -> Result<Readers> {
        let t = &self.tables;
        self.records.read(|tx| {
            let kept = tx.find(
                &t.readers,
                &Filter::eq("source", source),
                &Order::by_key(),
                usize::MAX,
            )?;
            Ok(Readers {
                layers: rows(kept)
                    .into_iter()
                    .map(|row| ReaderSeen {
                        layer: row.layer,
                        version: row.version,
                    })
                    .collect(),
            })
        })
    }

    fn raise_readers(&mut self, source: &str, readers: &Readers) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            tx.hold(&[&t.readers])?;
            upgrade::raise_readers_in(tx, t, source, readers)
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
                tx.delete(&t.stale, &[DbValue::from(item), DbValue::from(source)])?;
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
        self.records.write(|tx| queue::put_in(tx, t, job))
    }

    fn put_jobs(&mut self, jobs: &[Job]) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| queue::put_all(tx, t, jobs))
    }

    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>> {
        let t = &self.tables;
        let filter = state.map_or_else(Filter::all, |state| Filter::eq("state", state));
        self.records.read(|tx| {
            tx.find(&t.jobs, &filter, &queue::by_priority(), usize::MAX)?
                .into_iter()
                .map(|stored| stored.row.job())
                .collect()
        })
    }

    fn first_jobs(&self, state: &str, most: usize) -> Result<Vec<Job>> {
        let t = &self.tables;
        self.records.read(|tx| {
            tx.find(
                &t.jobs,
                &Filter::eq("state", state),
                &queue::by_priority(),
                most,
            )?
            .into_iter()
            .map(|stored| stored.row.job())
            .collect()
        })
    }

    fn job(&self, id: i64) -> Result<Option<Job>> {
        let t = &self.tables;
        self.records.read(|tx| {
            tx.get(&t.jobs, &[DbValue::from(id)])?
                .map(|stored| stored.row.job())
                .transpose()
        })
    }

    fn job_count(&self, state: &str) -> Result<u64> {
        let t = &self.tables;
        let filter = Filter::eq("state", state);
        self.records.read(|tx| Ok(tx.count(&t.jobs, &filter)?))
    }

    fn job_needs(&self, state: &str, idle: bool) -> Result<Vec<Needs>> {
        let t = &self.tables;
        self.records.read(|tx| queue::needs_in(tx, t, state, idle))
    }

    fn jobs_needing(&self, state: &str, needs: &Needs, idle: bool) -> Result<Vec<Job>> {
        let t = &self.tables;
        self.records
            .read(|tx| queue::needing_in(tx, t, state, needs, idle))
    }

    fn duplicates(&self, within: &Query) -> Result<Vec<Vec<String>>> {
        let t = &self.tables;
        let answered = {
            let ids = self.compiled(within)?;
            move || Filter::in_query("id", ids.clone())
        };
        // The hashes more than one item answered has.
        let repeated = records::Query::table(&t.items)
            .columns(&["hash"])
            .filter(Filter::not_null("hash").and(answered()))
            .group_by(&["hash"])
            .having(Expr::count().gt(Expr::value(1)));
        let rows: Vec<(String, String)> = self.records.read(|tx| {
            tx.select(
                &records::Query::table(&t.items)
                    .columns(&["hash", "id"])
                    .filter(Filter::in_query("hash", repeated).and(answered()))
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
                .get(&t.playlists, &[DbValue::from(id)])?
                .map(|stored| stored.row))
        })
    }

    fn put_user_state(&mut self, state: &UserState) -> Result<()> {
        let t = &self.tables;
        self.records.write(|tx| {
            let hid = tx
                .get(
                    &t.user_state,
                    &[
                        DbValue::from(state.person.as_str()),
                        DbValue::from(state.item.as_str()),
                    ],
                )?
                .is_some_and(|kept| kept.row.hidden);
            tx.put(&t.user_state, state)?;
            if hid != state.hidden {
                visible::refresh_in(tx, t, &state.item)?;
            }
            Ok(())
        })
    }

    fn set_hidden(&mut self, person: &str, item: &str, hidden: bool) -> Result<UserState> {
        let t = &self.tables;
        self.records.write(|tx| {
            let (state, was) = change_state(tx, t, person, item, |s| s.hidden = hidden)?;
            if was != hidden {
                visible::refresh_in(tx, t, item)?;
            }
            Ok(state)
        })
    }

    fn set_place(
        &mut self,
        person: &str,
        item: &str,
        place: Place,
        at: Timestamp,
        target: Option<&str>,
    ) -> Result<UserState> {
        let t = &self.tables;
        let logged = self.settings.keep_plays_days > 0;
        self.records.write(|tx| {
            let (state, _) = change_state(tx, t, person, item, |s| {
                match place {
                    Place::At { position_ms, unit } => {
                        s.position_ms = position_ms;
                        s.unit = unit;
                    }
                    Place::Finished => {
                        s.position_ms = None;
                        s.unit = None;
                        s.played = s.played.saturating_add(1);
                    }
                }
                s.last_played = Some(at);
            })?;
            if logged {
                log_play_in(tx, t, person, item, place, at, target)?;
            }
            Ok(state)
        })
    }

    fn plays(&self, person: &str, offset: usize, limit: usize) -> Result<(usize, Vec<Play>)> {
        let t = &self.tables;
        let theirs = Filter::eq("person", person);
        let newest = Order::desc("heard").then_desc(PLAY_ID);
        self.records.read(|tx| {
            let total = tx.count(&t.plays, &theirs)?;
            let found = tx.find(&t.plays, &theirs, &newest, offset.saturating_add(limit))?;
            Ok((
                usize::try_from(total).unwrap_or(usize::MAX),
                rows(found).into_iter().skip(offset).collect(),
            ))
        })
    }

    fn remove_play(&mut self, person: &str, id: i64) -> Result<bool> {
        let t = &self.tables;
        let one = Filter::eq("person", person).and(Filter::eq(PLAY_ID, id));
        self.records
            .write(|tx| Ok(tx.delete_where(&t.plays, &one)? > 0))
    }

    fn remove_plays(&mut self, person: &str) -> Result<()> {
        let t = &self.tables;
        let theirs = Filter::eq("person", person);
        self.records.write(|tx| {
            tx.delete_where(&t.plays, &theirs)?;
            Ok(())
        })
    }

    fn prune_plays(&mut self, now: Timestamp) -> Result<u64> {
        let t = &self.tables;
        let days = self.settings.keep_plays_days;
        if days == 0 {
            return self
                .records
                .write(|tx| Ok::<_, Error>(tx.delete_all(&t.plays)?));
        }
        let old = Filter::lt("heard", days_before(now, i64::from(days))?);
        self.records
            .write(|tx| Ok::<_, Error>(tx.delete_where(&t.plays, &old)?))
    }

    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>> {
        let t = &self.tables;
        self.records.read(|tx| {
            Ok(tx
                .get(&t.user_state, &[DbValue::from(person), DbValue::from(item)])?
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
                match tx.insert_at(&t.audit, &[DbValue::Int(id)], line) {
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
                .get(&t.settings, &[DbValue::from(family), DbValue::from(id)])?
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
            .write(|tx| Ok(tx.delete(&t.settings, &[DbValue::from(family), DbValue::from(id)])?))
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
        self.records
            .write(|tx| queue::claim_in(tx, t, node, lease, limit, idle))
    }

    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool> {
        let t = &self.tables;
        self.records
            .write(|tx| queue::renew_in(tx, t, id, node, lease))
    }

    fn finish(&mut self, job: &Job, node: &str) -> Result<bool> {
        let t = &self.tables;
        self.records.write(|tx| queue::finish_in(tx, t, job, node))
    }
}

#[cfg(test)]
mod tests {
    use coqui_db::testing::{Alone, Scratch};

    use areyto_api::guatiao::ToValue as _;

    use super::*;
    use crate::store::tables::JobRow;

    /// The variable naming the server the tests run on instead of a file.
    const SERVER: &str = "AREYTO_TEST_POSTGRES_URL";

    /// A catalog of records version 14 with rows in every table, as the build of main at commit 103d36ae wrote it to a
    /// SQLite file: its statements, then its rows.
    const CATALOG_14: &str = include_str!("../../tests/data/catalog_14.sql");

    /// The catalog's tables the test of it reads as no model: the people's, which their own crate reads, the counters, a
    /// provider's own and SQLite's.
    const OTHER_TABLES: [&str; 5] = [
        "access_records",
        "access_revisions",
        "coqui_db_revisions",
        "r_metadata_sidecar_shot",
        "sqlite_sequence",
    ];

    /// Every row of every table but the text and bounds indexes' own and the digest of the schemas, as SQL writes it.
    fn raw_rows(db: &Database) -> BTreeMap<String, Vec<String>> {
        let texts = |sql: &str| -> Vec<String> {
            let rows = db.read_one(sql, &[]).expect("an answer");
            rows.iter().map(|r| r.text(0).expect("a text")).collect()
        };
        texts(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'coqui_db_text%' \
             AND name NOT LIKE 'coqui_db_bounds%' AND name <> 'coqui_db_schema'",
        )
        .into_iter()
        .map(|table| {
            let columns = texts(&format!(
                "SELECT 'quote(\"' || name || '\")' FROM pragma_table_info('{table}')"
            ));
            let rows = texts(&format!(
                "SELECT {} FROM \"{table}\" ORDER BY 1",
                columns.join(" || ', ' || ")
            ));
            (table, rows)
        })
        .collect()
    }

    /// This build brings it up keeping every row but the leases, which are let go, reads each as its model, and finds
    /// by the indexes what the other build put in them.
    #[test]
    fn a_catalog_of_version_14_is_brought_up_with_every_row() {
        // A file whatever server the run names: the catalog is written in SQLite's words.
        let scratch = Scratch::new("AREYTO_TEST_ALWAYS_A_FILE", Alone::File("catalog.db"))
            .expect("a database of the test's own");
        let raw = Database::builder(scratch.location())
            .open()
            .expect("a database");
        raw.write(|tx| tx.batch(CATALOG_14)).expect("the catalog");
        // What a scan of that build kept: the versions a source was read with, in a setting.
        let readers = |versions: &[(&str, u32)]| Readers {
            layers: versions
                .iter()
                .map(|(layer, version)| ReaderSeen {
                    layer: layer.to_string(),
                    version: *version,
                })
                .collect(),
        };
        let kept: String = wire::encode(&readers(&[("metadata:sidecar", 3), ("type:mock", 2)]))
            .expect("encoded")
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        raw.write(|tx| {
            tx.batch(&format!(
                "INSERT INTO \"settings\" VALUES ('{}', 'media', X'{kept}', 1);",
                upgrade::READERS_SETTING
            ))
        })
        .expect("the setting");
        let before = raw_rows(&raw);
        let empty: Vec<&String> = before
            .iter()
            .filter(|(_, rows)| rows.is_empty())
            .map(|(table, _)| table)
            .collect();
        assert!(empty.is_empty(), "no rows to lose in {empty:?}");

        let mut store = DbStore::open(scratch.location(), Settings::default()).expect("opened");
        assert!(store.upgraded().is_some());
        let after = raw_rows(&raw);
        // The counters move with the tables rewritten, the leases are all free, and the readers' setting is a table's
        // rows now.
        let rewritten = ["coqui_db_revisions", "leases", "settings"];
        for (table, rows) in &before {
            if rewritten.contains(&table.as_str()) {
                continue;
            }
            // The two columns the step adds to the artwork are empty in every row there was.
            let added = if table == "artwork" {
                ", NULL, NULL"
            } else {
                ""
            };
            let rows: Vec<String> = rows.iter().map(|row| format!("{row}{added}")).collect();
            assert_eq!(after[table], rows, "{table}");
        }
        let others: Vec<&String> = before["settings"]
            .iter()
            .filter(|row| !row.starts_with("'scan_readers'"))
            .collect();
        assert_eq!(after["settings"].iter().collect::<Vec<_>>(), others);
        assert_eq!(
            store.readers("media").expect("read"),
            readers(&[("metadata:sidecar", 3), ("type:mock", 2)])
        );
        let leases = store
            .records
            .read(|tx| {
                Ok::<_, Error>(tx.find(
                    store.tables.leases.table(),
                    &Filter::all(),
                    &Order::by_key(),
                    usize::MAX,
                )?)
            })
            .expect("the leases");
        assert_eq!(leases.len(), before["leases"].len());
        assert!(
            leases
                .iter()
                .all(|l| l.row.holder.is_empty() && l.row.term == 0),
            "{:?}",
            rows(leases)
        );
        let again = DbStore::open(scratch.location(), Settings::default()).expect("opened again");
        assert_eq!(again.upgraded(), None);

        let t = &store.tables;
        macro_rules! read_as_models {
            ($tx:ident, $($table:expr),*) => {
                [$((
                    $table.name().to_string(),
                    $tx.find($table, &Filter::all(), &Order::by_key(), usize::MAX)?.len(),
                )),*]
            };
        }
        let read = store
            .records
            .read(|tx| {
                Ok::<_, Error>(read_as_models!(
                    tx,
                    &t.nodes,
                    &t.playlists,
                    &t.settings,
                    &t.facet_defs,
                    &t.entries,
                    &t.readers,
                    &t.audit,
                    &t.collections,
                    &t.items,
                    &t.entities,
                    &t.relations,
                    &t.places,
                    &t.links,
                    &t.user_state,
                    &t.plays,
                    &t.veils,
                    &t.stale,
                    &t.members,
                    t.leases.table(),
                    &t.facet_values,
                    &t.times,
                    &t.record_layers,
                    &t.layer_fields,
                    &t.external_ids,
                    &t.people,
                    &t.layer_positions,
                    &t.artwork,
                    &t.layer_children,
                    &t.record_tables,
                    &t.events,
                    &t.jobs
                ))
            })
            .expect("every row reads as its model");
        for (table, rows) in &read {
            assert_eq!(*rows, after[table].len(), "{table}");
        }
        assert!(after["plays"].is_empty());
        let read: BTreeSet<&str> = read.iter().map(|(table, _)| table.as_str()).collect();
        let others: Vec<&str> = after
            .keys()
            .map(String::as_str)
            .filter(|table| !read.contains(table))
            .collect();
        assert_eq!(
            others, OTHER_TABLES,
            "each table is read above or named here"
        );

        let found = |term: Term| {
            let query = Query {
                all: vec![term],
                ..Query::default()
            };
            store.query(&query).expect("a query").ids
        };
        assert!(found(Term::new(field::ANY_TEXT, op::TEXT, "東京")).contains(&"a".to_string()));
        let own = store.record("c", "metadata:sidecar").expect("read");
        assert_eq!(own.map(|record| record.own.len()), Some(1));
        assert_eq!(
            store.item("c").expect("read").and_then(|c| c.out_of_view),
            Some("hidden".to_string())
        );
        let mut seen: Vec<String> = store
            .jobs(None)
            .expect("the jobs")
            .into_iter()
            .map(|job| job.state)
            .collect();
        seen.sort();
        seen.dedup();
        assert_eq!(
            seen,
            [
                state::BLOCKED,
                state::DONE,
                state::FAILED,
                state::QUEUED,
                state::RUNNING,
                state::STALE,
                state::WAITING
            ]
        );

        // An opening cut off after the step leaves the setting for the next, which only raises what the table holds.
        let left = readers(&[("metadata:sidecar", 1), ("type:mock", 4), ("type:new", 1)]);
        store
            .put_setting(
                upgrade::READERS_SETTING,
                "media",
                &left.to_value().expect("a value"),
            )
            .expect("the setting");
        let resumed = DbStore::open(scratch.location(), Settings::default()).expect("resumed");
        assert!(resumed.upgraded().is_some());
        assert_eq!(
            resumed.readers("media").expect("read"),
            readers(&[("metadata:sidecar", 3), ("type:mock", 4), ("type:new", 1)])
        );
        assert_eq!(
            resumed
                .setting(upgrade::READERS_SETTING, "media")
                .expect("read"),
            None
        );
        store
            .put_setting(upgrade::READERS_SETTING, "gone", &Value::from("no record"))
            .expect("the setting");
        let unreadable = DbStore::open(scratch.location(), Settings::default()).expect("opened");
        assert!(unreadable.readers("gone").expect("read").layers.is_empty());
    }

    /// With 5,000 queued jobs of lanes a node may not take ahead of its own, its claim reads the queue's index, not
    /// the table.
    #[test]
    fn a_claim_past_lanes_its_node_may_not_take_reads_the_index() {
        let scratch =
            Scratch::new(SERVER, Alone::File("catalog.db")).expect("a database of the test's own");
        let mut store = DbStore::open(scratch.location(), Settings::default()).expect("a store");
        let t = Tables::new();
        let job = |n: usize, source: &str, priority: i32| Job {
            item: format!("i{n}"),
            task: "hash".to_string(),
            state: state::QUEUED.to_string(),
            priority,
            needs: Needs {
                source: Some(source.to_string()),
                ..Needs::default()
            },
            ..Job::default()
        };
        let far: Vec<JobRow> = (0..5_000)
            .map(|n| JobRow::of(&job(n, &format!("far-{}", n % 5), 20)).expect("a row"))
            .collect();
        store
            .records
            .write(|tx| {
                tx.hold(&[&t.jobs])?;
                for row in &far {
                    tx.insert_assigned(&t.jobs, row)?;
                }
                Ok::<_, Error>(())
            })
            .expect("the jobs ahead");
        for n in 0..10 {
            store.put_job(&job(5_000 + n, "near", 10)).expect("a job");
        }
        let node = Node {
            id: "n".to_string(),
            sources: vec!["near".to_string()],
            ..Node::default()
        };
        let plan = store
            .records
            .write(|tx| {
                tx.hold(&[&t.jobs])?;
                let claims = queue::claim_of(tx, &t, &node, false)?.expect("a lane it may take");
                Ok::<_, Error>(claims.explain(tx, &node.id, Duration::from_secs(60), 4, &[])?)
            })
            .expect("the plan");
        let text = plan.join("\n");
        // Every walk of the index is by its lane: SQLite's `SEARCH ... (state=? AND lane=? ...)`, one a state;
        // PostgreSQL's `Index Cond: ((state = ...) AND (lane = ...))`, one node run once a state.
        let walks: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("USING INDEX coqui_ix_") || l.contains("Index Cond: ((state"))
            .collect();
        assert!(!walks.is_empty(), "{text}");
        assert!(
            walks
                .iter()
                .all(|l| l.contains("lane=?") || l.contains("(lane = ")),
            "{text}"
        );
        assert!(
            !text.contains("Seq Scan on jobs")
                && !text.lines().any(|l| l.trim_end().ends_with("SCAN jobs")),
            "{text}"
        );
        let claimed = store
            .claim(&node, Duration::from_secs(60), 4, false)
            .expect("a claim");
        assert_eq!(claimed.len(), 4);
        assert!(
            claimed
                .iter()
                .all(|j| j.needs.source.as_deref() == Some("near"))
        );
    }
}
