//! People's records are coqui-access-kit's tables in the catalog's own schema, on a connection given over to them
//! ([`DbStore::into_people`](areyto_core::DbStore::into_people)): they outlive the connection, every connection sees
//! another's change, and of connections taking one name across two kinds at once exactly one wins.

mod common;

extern crate alloc;

use alloc::borrow::Cow;
use std::sync::Barrier;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_core::People;
use areyto_core::store::Store as _;
use coqui_access_kit::table::{Keyed, SourceError, Table};

const KEYS: &str = "key";
const ACCOUNTS: &str = "password";

#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Named {
    name: String,
    note: String,
}

impl Keyed for Named {
    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.name)
    }
}

fn named(name: &str, note: &str) -> Named {
    Named {
        name: name.to_owned(),
        note: note.to_owned(),
    }
}

fn people(db: &common::TempDb) -> People {
    db.open().into_people()
}

/// Adds `name` to `kind`, apart from `others`; whether it did.
fn add(people: &People, kind: &'static str, others: &[&'static str], name: &str) -> bool {
    match people
        .tables()
        .table::<Named>(kind)
        .apart_from(others)
        .put_new(named(name, "made"))
    {
        Ok(()) => true,
        Err(SourceError::Taken) => false,
        Err(other) => panic!("refused otherwise: {other}"),
    }
}

#[test]
fn records_survive_reopening_and_every_connection_sees_another_s_change() {
    let db = common::TempDb::new("access-shared");
    let one = people(&db);
    let two = people(&db);
    assert!(add(&one, KEYS, &[], "alice"));
    let read = two.tables().table::<Named>(KEYS).load().expect("records");
    assert_eq!(read.records, [named("alice", "made")]);
    assert_eq!(read.revision.get(), 1);
    drop((one, two));
    let again = people(&db);
    assert_eq!(
        again
            .tables()
            .table::<Named>(KEYS)
            .get("alice")
            .expect("read"),
        Some(named("alice", "made"))
    );
}

#[test]
fn the_catalog_s_own_connections_work_beside_the_people_s() {
    let db = common::TempDb::new("access-beside");
    let mut catalog = db.open();
    let people = people(&db);
    assert!(add(&people, KEYS, &[], "alice"));
    catalog
        .put_setting("family", "id", &areyto_api::guatiao::Value::from("x"))
        .expect("the catalog writes");
    assert!(!add(&people, KEYS, &[], "alice"), "held");
}

/// Each of `connections` runs `try_add` at once; how many added.
fn race(
    db: &common::TempDb,
    connections: usize,
    try_add: impl Fn(usize, &People) -> bool + Sync,
) -> usize {
    let people: Vec<_> = (0..connections).map(|_| self::people(db)).collect();
    let ready = Barrier::new(connections);
    std::thread::scope(|scope| {
        let tries: Vec<_> = people
            .iter()
            .enumerate()
            .map(|(n, people)| {
                let (ready, try_add) = (&ready, &try_add);
                scope.spawn(move || {
                    ready.wait();
                    try_add(n, people)
                })
            })
            .collect();
        tries
            .into_iter()
            .map(|t| t.join().expect("a try"))
            .filter(|added| *added)
            .count()
    })
}

#[test]
fn of_connections_taking_one_name_in_two_kinds_at_once_exactly_one_wins() {
    let db = common::TempDb::new("access-race-kinds");
    for round in 0..5 {
        let name = format!("name-{round}");
        let added = race(&db, 6, |n, people| {
            let (kind, other) = if n % 2 == 0 {
                (KEYS, ACCOUNTS)
            } else {
                (ACCOUNTS, KEYS)
            };
            add(people, kind, &[other], &name)
        });
        assert_eq!(added, 1, "round {round}");
    }
    let people = people(&db);
    let both = people
        .tables()
        .table::<Named>(KEYS)
        .load()
        .expect("keys")
        .records
        .len()
        + people
            .tables()
            .table::<Named>(ACCOUNTS)
            .load()
            .expect("accounts")
            .records
            .len();
    assert_eq!(both, 5);
}
