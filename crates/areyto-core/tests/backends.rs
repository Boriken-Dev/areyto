//! What depends on the backend: a catalog file is in WAL, connections opening one new catalog at once all succeed,
//! claims and leases keep the database's clock, and on PostgreSQL (`AREYTO_TEST_POSTGRES_URL`) connections claiming
//! and taking the leader lease at once never share a job or the lease, and a job queued while the one it requires
//! ends never waits for ever.

mod common;

extern crate alloc;

use alloc::collections::BTreeSet;
use core::time::Duration;
use std::io::Write as _;
use std::sync::Barrier;

use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::{Node, now_ms};
use areyto_core::query::Query;
use areyto_core::state::Place;
use areyto_core::{DbStore, Settings, Store, lease};
use common::*;
use coqui_db::testing::TestSchema;
use coqui_db::{Database, Location};

const LEASE: Duration = Duration::from_secs(60);

fn database_at(path: &std::path::Path) -> Database {
    Database::builder(Location::file(path))
        .open()
        .expect("a database")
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
fn a_catalog_file_is_in_wal() {
    let file = File::new("wal");
    let mut s = DbStore::open(Location::file(&file.0), Settings::default()).expect("opened");
    s.put_item(&item("a")).expect("an item");
    let mode = database_at(&file.0)
        .read_one("PRAGMA journal_mode", &[])
        .expect("the journal mode");
    assert_eq!(mode[0].text(0).expect("text"), "wal");
}

/// A file location makes the catalog's file; a memory location is a catalog of its own, gone when its handles are.
#[test]
fn a_location_names_the_catalog() {
    let file = File::new("location");
    let mut s = DbStore::open(Location::file(&file.0), Settings::default()).expect("a file");
    s.put_item(&item("a")).expect("an item");
    assert!(file.0.exists(), "the catalog's file was made");
    let mut memory = DbStore::open(Location::memory(), Settings::default()).expect("memory");
    assert!(
        memory
            .query(&Query::default())
            .expect("a query")
            .ids
            .is_empty()
    );
    memory.put_item(&item("b")).expect("an item");
    assert_eq!(s.query(&Query::default()).expect("a query").ids, ["a"]);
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
    let open = || DbStore::open(schema.location(), Settings::default()).expect("a store");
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
    let open = || DbStore::open(schema.location(), Settings::default()).expect("a store");
    let mut stores: Vec<DbStore> = (0..6).map(|_| open()).collect();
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

/// A job queued on one connection while the job it requires ends on another is queued once both are written, never
/// left waiting: whichever write comes second sees what the first committed.
#[test]
fn postgres_a_job_queued_while_the_one_it_requires_ends_never_waits_for_ever() {
    let Some(url) =
        server("postgres_a_job_queued_while_the_one_it_requires_ends_never_waits_for_ever")
    else {
        return;
    };
    let schema = TestSchema::create(&url).expect("a test schema");
    let open = || DbStore::open(schema.location(), Settings::default()).expect("a store");
    let (mut ending, mut queueing) = (open(), open());
    let mut stuck = Vec::new();
    for round in 0..100 {
        let item = format!("item-{round}");
        let running = Job {
            state: state::RUNNING.to_string(),
            node: Some("n".to_string()),
            lease_until: Some(now_ms() + 60_000),
            ..queued(&item)
        };
        let id = ending.put_job(&running).expect("a running job");
        let geo = Job {
            task: "enricher:geo".to_string(),
            requires: vec!["hash".to_string()],
            ..queued(&item)
        };
        let ready = Barrier::new(2);
        let geo = std::thread::scope(|scope| {
            let (ready, ending, queueing) = (&ready, &mut ending, &mut queueing);
            scope.spawn(move || {
                ready.wait();
                let done = Job {
                    id,
                    state: state::DONE.to_string(),
                    ..running
                };
                assert!(ending.finish(&done, "n").expect("a finish"));
            });
            let queued = scope.spawn(move || {
                ready.wait();
                queueing.put_job(&geo).expect("a job")
            });
            queued.join().expect("queued")
        });
        let kept = ending.job(geo).expect("read").expect("the job");
        if kept.state != state::QUEUED {
            stuck.push((round, kept.state));
        }
    }
    assert!(
        stuck.is_empty(),
        "left waiting for a job that ended: {stuck:?}"
    );
}

/// The other suites' stores are on the backend this run chose: PostgreSQL when `AREYTO_TEST_POSTGRES_URL` is set.
#[test]
fn the_suites_run_on_the_backend_the_run_chose() {
    let wanted = postgres_url().is_some();
    assert_eq!(store().listens(), wanted);
    assert_eq!(TempDb::new("chosen").open().listens(), wanted);
}

/// Connections to one catalog that each count ends, while another hides and shows the item: every end is counted, and
/// neither write undoes the other's.
fn ends_counted_at_once(open: &(dyn Fn() -> DbStore + Sync)) {
    const PLAYERS: usize = 4;
    const ENDS: usize = 12;
    let mut first = open();
    add(&mut first, &["a"]);
    let at = at("2026-12-01T00:00:00Z");
    let start = Barrier::new(PLAYERS + 1);
    std::thread::scope(|scope| {
        for _ in 0..PLAYERS {
            scope.spawn(|| {
                let mut s = open();
                start.wait();
                for _ in 0..ENDS {
                    s.set_place(PERSON, "a", Place::Finished, at)
                        .expect("an end");
                }
            });
        }
        scope.spawn(|| {
            let mut s = open();
            start.wait();
            for n in 0..ENDS {
                s.set_hidden(PERSON, "a", n % 2 == 0)
                    .expect("hidden or shown");
            }
        });
    });
    let kept = first.user_state(PERSON, "a").expect("read").expect("kept");
    assert_eq!(kept.played as usize, PLAYERS * ENDS);
    assert!(!kept.hidden, "the last of the writes that hide stands");
}

#[test]
fn a_person_s_writes_at_once_lose_nothing() {
    let file = File::new("state");
    drop(DbStore::open(Location::file(&file.0), Settings::default()).expect("a file"));
    ends_counted_at_once(&|| {
        DbStore::open(Location::file(&file.0), Settings::default()).expect("opened")
    });
    if let Some(url) = server("a_person_s_writes_at_once_lose_nothing on PostgreSQL") {
        let schema = TestSchema::create(&url).expect("a test schema");
        drop(DbStore::open(schema.location(), Settings::default()).expect("a store"));
        ends_counted_at_once(&|| {
            DbStore::open(schema.location(), Settings::default()).expect("a store")
        });
    }
}
