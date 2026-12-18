//! What depends on the backend: a SQLite catalog made before the schema was versioned opens and reads, a catalog file
//! is in WAL, connections opening one new catalog at once all succeed, claims and leases keep the database's clock,
//! and on PostgreSQL (`AREYTO_TEST_POSTGRES_URL`) connections claiming and taking the leader lease at once never share
//! a job or the lease.

mod common;

extern crate alloc;

use alloc::collections::BTreeSet;
use core::time::Duration;
use std::io::Write as _;
use std::sync::Barrier;

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::ToValue;
use areyto_api::guatiao::value::wire;
use areyto_api::names;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::{Node, now_ms};
use areyto_core::query::{Query, Term, field, op};
use areyto_core::store::Dialect;
use areyto_core::{Settings, SqlStore, Store, lease};
use common::*;
use coqui_db::testing::TestSchema;
use coqui_db::{Database, Location, Value as Sql};

const LEASE: Duration = Duration::from_secs(60);

/// The tables a catalog file had before its schema was versioned.
const UNVERSIONED: &str = r"
CREATE TABLE items (
    id TEXT PRIMARY KEY, content_type TEXT NOT NULL, item_kind TEXT NOT NULL,
    temporality TEXT NOT NULL, structure TEXT NOT NULL, title TEXT, library TEXT, parent TEXT, hash TEXT,
    part_layer TEXT, item BLOB NOT NULL);
CREATE INDEX items_hash ON items (hash);
CREATE INDEX items_parent ON items (parent);
CREATE TABLE entries (
    source TEXT NOT NULL, key TEXT NOT NULL, stamp TEXT NOT NULL, item TEXT, gone INTEGER, PRIMARY KEY (source, key));
CREATE TABLE records (item TEXT NOT NULL, layer TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (item, layer));
CREATE TABLE links (item TEXT NOT NULL, provider TEXT NOT NULL, link BLOB NOT NULL, PRIMARY KEY (item, provider));
CREATE TABLE stale (item TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (item, source));
CREATE TABLE jobs (
    id INTEGER PRIMARY KEY, item TEXT NOT NULL, task TEXT NOT NULL, state TEXT NOT NULL, priority INTEGER NOT NULL,
    job BLOB NOT NULL, node TEXT, lease_until INTEGER);
CREATE INDEX jobs_state ON jobs (state, priority);
CREATE INDEX jobs_lease ON jobs (state, lease_until);
CREATE TABLE nodes (id TEXT PRIMARY KEY, node BLOB NOT NULL);
CREATE TABLE leases (name TEXT PRIMARY KEY, holder TEXT NOT NULL, until INTEGER NOT NULL);
CREATE TABLE playlists (id TEXT PRIMARY KEY, playlist BLOB NOT NULL);
CREATE TABLE user_state (person TEXT NOT NULL, item TEXT NOT NULL, state BLOB NOT NULL, PRIMARY KEY (person, item));
CREATE TABLE audit (id INTEGER PRIMARY KEY, item TEXT NOT NULL, line BLOB NOT NULL);
CREATE INDEX audit_item ON audit (item);
CREATE TABLE settings (family TEXT NOT NULL, id TEXT NOT NULL, value BLOB NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE facet_defs (id TEXT PRIMARY KEY, type_id TEXT NOT NULL, value_kind TEXT NOT NULL, def BLOB NOT NULL);
CREATE TABLE facet_values (
    item TEXT NOT NULL, facet TEXT NOT NULL, source TEXT NOT NULL, text TEXT NOT NULL, num REAL,
    rejected INTEGER NOT NULL DEFAULT 0, value BLOB NOT NULL);
CREATE INDEX facet_values_item ON facet_values (item, source);
CREATE INDEX facet_values_text ON facet_values (facet, text);
CREATE INDEX facet_values_num ON facet_values (facet, num);
CREATE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.facet = v.facet AND r.text = v.text);
CREATE VIRTUAL TABLE texts USING fts5 (item UNINDEXED, facet UNINDEXED, source UNINDEXED, body);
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
CREATE TABLE collections (id TEXT PRIMARY KEY, collection BLOB NOT NULL);
CREATE TABLE members (
    collection TEXT NOT NULL, position INTEGER NOT NULL, item TEXT NOT NULL, PRIMARY KEY (collection, position));
";

fn bytes<T: ToValue>(model: &T) -> Sql {
    Sql::Bytes(wire::to_bytes(&model.to_value().expect("a value")).expect("encoded"))
}

fn sqlite_at(path: &std::path::Path) -> Database {
    let location =
        Location::parse(&format!("sqlite://{}", path.display())).expect("a SQLite location");
    Database::builder(location).open().expect("a database")
}

/// A SQLite file of a test's own, whatever backend the run uses.
struct File(std::path::PathBuf);

impl File {
    fn new(name: &str) -> File {
        let file = File(
            std::env::temp_dir().join(format!("areyto-backends-{name}-{}.db", std::process::id())),
        );
        file.remove();
        file
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.0.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.remove();
    }
}

fn node(id: &str) -> Node {
    Node {
        id: id.to_string(),
        ..Node::default()
    }
}

fn queued(item: &str) -> Job {
    Job {
        item: item.to_string(),
        task: "hash".to_string(),
        state: state::QUEUED.to_string(),
        priority: priority::INGEST,
        ..Job::default()
    }
}

fn ids(store: &SqlStore, term: Term) -> Vec<String> {
    store
        .query(&Query {
            all: vec![term],
            ..Query::default()
        })
        .expect("a query")
        .ids
}

/// The PostgreSQL server, or `None` with the reason printed.
fn server(test: &str) -> Option<String> {
    let url = postgres_url();
    if url.is_none() {
        // Written past the test harness's capture, which hides a passing test's output.
        let _ = writeln!(
            std::io::stderr(),
            "{test}: skipped: {POSTGRES_URL} names no PostgreSQL server (one whose user may create schemas)"
        );
    }
    url
}

#[test]
fn a_sqlite_catalog_from_before_the_schema_version_opens_and_reads() {
    let file = File::new("unversioned");
    let old = item("old");
    let label = FacetValue {
        source: ENRICHER.to_string(),
        ..text("label", "red fox")
    };
    let place = point(18.4, -66.1);
    let job = Job {
        id: 1,
        ..queued("old")
    };
    {
        let db = sqlite_at(&file.0);
        db.write(|tx| {
            tx.batch(UNVERSIONED)?;
            tx.execute(
                "INSERT INTO items VALUES ($1, $2, $3, $4, $5, NULL, NULL, NULL, NULL, NULL, $6)",
                &[
                    Sql::from("old"),
                    Sql::from(old.content_type.as_str()),
                    Sql::from(old.item_kind.as_str()),
                    Sql::from(old.shape.temporality.as_str()),
                    Sql::from(old.shape.structure.as_str()),
                    bytes(&old),
                ],
            )?;
            tx.execute(
                "INSERT INTO facet_values VALUES ('old', 'label', $1, 'red fox', NULL, 0, $2)",
                &[Sql::from(ENRICHER), bytes(&label)],
            )?;
            tx.execute(
                "INSERT INTO texts VALUES ('old', 'label', $1, 'red fox')",
                &[Sql::from(ENRICHER)],
            )?;
            tx.execute(
                "INSERT INTO places VALUES (1, 'old', $1, $2, 18.4, 18.4, -66.1, -66.1, $3)",
                &[
                    Sql::from(ENRICHER),
                    Sql::from(names::place_reason::TAKEN_AT),
                    bytes(&place),
                ],
            )?;
            tx.execute(
                "INSERT INTO place_index VALUES (1, -66.1, -66.1, 18.4, 18.4)",
                &[],
            )?;
            tx.execute(
                "INSERT INTO jobs VALUES (1, 'old', 'hash', 'queued', $1, $2, NULL, NULL)",
                &[Sql::from(priority::INGEST), bytes(&job)],
            )?;
            tx.execute("INSERT INTO leases VALUES ('leader', 'gone', 0)", &[])?;
            Ok::<_, coqui_db::Error>(())
        })
        .expect("the old catalog");
    }
    let mut s = SqlStore::open(&file.0, Settings::default()).expect("opened");
    assert_eq!(
        s.item("old").expect("read").map(|i| i.id),
        Some("old".to_string())
    );
    assert_eq!(s.values("old").expect("values"), [label]);
    assert_eq!(ids(&s, Term::new("label", op::EQ, "red fox")), ["old"]);
    assert_eq!(
        ids(&s, Term::new(field::ANY_TEXT, op::TEXT, "fox")),
        ["old"]
    );
    assert_eq!(
        ids(&s, Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19")),
        ["old"]
    );
    assert_eq!(s.places("old").expect("places"), [place]);
    let claimed = s.claim(&node("n"), LEASE, 10, false).expect("a claim");
    assert_eq!(claimed.iter().map(|j| j.id).collect::<Vec<_>>(), [1]);
    assert_eq!(s.put_job(&queued("old")).expect("a new job"), 2);
    assert!(lease::acquire(&mut s, lease::LEADER, "me", LEASE).expect("the lapsed lease"));
    s.write_layer("old", ENRICHER, &facets(vec![text("label", "grey wolf")]))
        .expect("a new layer");
    assert_eq!(
        ids(&s, Term::new(field::ANY_TEXT, op::TEXT, "wolf")),
        ["old"]
    );
    assert!(ids(&s, Term::new(field::ANY_TEXT, op::TEXT, "fox")).is_empty());
    drop(s);
    let s = SqlStore::open(&file.0, Settings::default()).expect("opened again");
    assert_eq!(s.jobs(None).expect("jobs").len(), 2);
}

#[test]
fn a_sqlite_catalog_from_before_claims_gains_their_columns() {
    let file = File::new("before-claims");
    {
        let db = sqlite_at(&file.0);
        db.write(|tx| {
            tx.batch(
                "CREATE TABLE jobs (id INTEGER PRIMARY KEY, item TEXT NOT NULL, task TEXT NOT NULL, \
                 state TEXT NOT NULL, priority INTEGER NOT NULL, job BLOB NOT NULL);",
            )?;
            tx.execute(
                "INSERT INTO jobs VALUES (7, 'i', 'hash', 'running', 10, $1)",
                &[bytes(&Job {
                    id: 7,
                    state: state::RUNNING.to_string(),
                    ..queued("i")
                })],
            )?;
            Ok::<_, coqui_db::Error>(())
        })
        .expect("the old catalog");
    }
    let mut s = SqlStore::open(&file.0, Settings::default()).expect("opened");
    let claimed = s.claim(&node("n"), LEASE, 10, false).expect("a claim");
    assert_eq!(
        claimed.len(),
        1,
        "a running job with no claim is queued again"
    );
    assert_eq!(claimed[0].id, 7);
}

#[test]
fn a_catalog_file_is_in_wal() {
    let file = File::new("wal");
    let mut s = SqlStore::open(&file.0, Settings::default()).expect("opened");
    s.put_item(&item("a")).expect("an item");
    let mode = sqlite_at(&file.0)
        .read_one("PRAGMA journal_mode", &[])
        .expect("the journal mode");
    assert_eq!(mode[0].text(0).expect("text"), "wal");
}

#[test]
fn a_location_names_the_backend() {
    let file = File::new("location");
    let s = SqlStore::connect(&format!("sqlite:{}", file.0.display()), Settings::default())
        .expect("a SQLite location");
    assert_eq!(s.dialect(), Dialect::Sqlite);
    assert!(SqlStore::connect("mysql://localhost/catalog", Settings::default()).is_err());
    assert!(SqlStore::connect(&file.0.display().to_string(), Settings::default()).is_err());
}

/// Connections opening one new catalog at once all succeed, and make its schema once.
#[test]
fn connections_opening_a_new_catalog_at_once_all_open_it() {
    let db = TempDb::new("opening");
    let ready = Barrier::new(4);
    std::thread::scope(|scope| {
        for n in 0..4 {
            let (db, ready) = (&db, &ready);
            scope.spawn(move || {
                ready.wait();
                let mut s = db.open();
                s.put_item(&item(&format!("i{n}"))).expect("an item");
            });
        }
    });
    let ids = db.open().query(&Query::default()).expect("a query").ids;
    assert_eq!(ids, ["i0", "i1", "i2", "i3"]);
}

#[test]
fn claims_and_leases_run_on_the_database_clock() {
    let mut s = store();
    s.put_job(&queued("a")).expect("a job");
    let before = now_ms();
    let job = s
        .claim(&node("n"), LEASE, 1, false)
        .expect("a claim")
        .pop()
        .expect("the job");
    let until = job.lease_until.expect("a claim's end");
    let expected = before + i64::try_from(LEASE.as_millis()).expect("ms");
    // The database's clock is this machine's here, so the two agree to within a few seconds.
    assert!((until - expected).abs() < 5_000, "{until} vs {expected}");
    s.put_node(&node("n")).expect("a node");
    let seen = s.nodes().expect("nodes")[0].seen.expect("seen");
    assert!((seen - before).abs() < 5_000, "{seen} vs {before}");
}

#[test]
fn postgres_connections_claiming_at_once_never_share_a_job() {
    let Some(url) = server("postgres_connections_claiming_at_once_never_share_a_job") else {
        return;
    };
    let schema = TestSchema::create(&url).expect("a test schema");
    let open =
        || SqlStore::connect(schema.location().as_str(), Settings::default()).expect("a store");
    let mut s = open();
    for n in 0..200 {
        s.put_job(&queued(&format!("item-{n}"))).expect("a job");
    }
    let ready = Barrier::new(6);
    let runs: Vec<Vec<i64>> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..6)
            .map(|n| {
                let (open, ready) = (&open, &ready);
                scope.spawn(move || {
                    let id = format!("node-{n}");
                    let mut store = open();
                    ready.wait();
                    let mut ran = Vec::new();
                    // A claim that meets every row locked by others answers none: try a few times before stopping.
                    let mut empty = 0;
                    while empty < 20 {
                        let claimed = store.claim(&node(&id), LEASE, 4, false).expect("a claim");
                        if claimed.is_empty() {
                            empty += 1;
                            std::thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        for mut job in claimed {
                            assert_eq!(job.attempts, 1, "{job:?}");
                            ran.push(job.id);
                            job.state = state::DONE.to_string();
                            assert!(store.finish(&job, &id).expect("a finish"));
                        }
                    }
                    ran
                })
            })
            .collect();
        runs.into_iter()
            .map(|r| r.join().expect("a node"))
            .collect()
    });
    let all: Vec<i64> = runs.iter().flatten().copied().collect();
    let distinct: BTreeSet<i64> = all.iter().copied().collect();
    assert_eq!(all.len(), 200, "never twice");
    assert_eq!(distinct.len(), 200, "each once");
    assert!(
        s.jobs(None)
            .expect("jobs")
            .iter()
            .all(|j| j.state == state::DONE)
    );
    assert!(
        runs.iter().filter(|r| !r.is_empty()).count() > 1,
        "the claims ran side by side: {:?}",
        runs.iter().map(Vec::len).collect::<Vec<_>>()
    );
    drop(s);
}

#[test]
fn postgres_connections_taking_the_leader_lease_at_once_leave_one_holder() {
    let Some(url) = server("postgres_connections_taking_the_leader_lease_at_once_leave_one_holder")
    else {
        return;
    };
    let schema = TestSchema::create(&url).expect("a test schema");
    let open =
        || SqlStore::connect(schema.location().as_str(), Settings::default()).expect("a store");
    let mut stores: Vec<SqlStore> = (0..6).map(|_| open()).collect();
    for round in 0..5 {
        let ready = Barrier::new(stores.len());
        let held: Vec<bool> = std::thread::scope(|scope| {
            let tries: Vec<_> = stores
                .iter_mut()
                .enumerate()
                .map(|(n, store)| {
                    let ready = &ready;
                    scope.spawn(move || {
                        ready.wait();
                        lease::acquire(store, lease::LEADER, &format!("holder-{n}"), LEASE)
                            .expect("a try")
                    })
                })
                .collect();
            tries
                .into_iter()
                .map(|t| t.join().expect("a holder"))
                .collect()
        });
        assert_eq!(
            held.iter().filter(|h| **h).count(),
            1,
            "round {round}: {held:?}"
        );
        let winner = held.iter().position(|h| *h).expect("a winner");
        let holder = format!("holder-{winner}");
        assert_eq!(
            lease::holder(&stores[0], lease::LEADER).expect("a read"),
            Some(holder.clone())
        );
        lease::release(&mut stores[winner], lease::LEADER, &holder).expect("a release");
    }
}

/// The other suites' stores are on the backend this run chose: PostgreSQL when `AREYTO_TEST_POSTGRES_URL` is set.
#[test]
fn the_suites_run_on_the_backend_the_run_chose() {
    let wanted = if postgres_url().is_some() {
        Dialect::Postgres
    } else {
        Dialect::Sqlite
    };
    assert_eq!(store().dialect(), wanted);
    assert_eq!(TempDb::new("chosen").open().dialect(), wanted);
}
