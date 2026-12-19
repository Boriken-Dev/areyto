//! People's records kept by kind: put, read and removed with a revision that moves only on a change; an update
//! decides from what it read while no other connection changes those kinds, so of connections adding one key, or one
//! name across two kinds, exactly one wins; and a catalog of the version before them gains their tables.

mod common;

use std::sync::Barrier;

use areyto_api::guatiao::Value;
use areyto_core::Error;
use areyto_core::store::{AccessChange, AccessRecords};

const KEYS: &str = "key";
const ACCOUNTS: &str = "password";

fn put(kind: &str, key: &str, record: &str) -> AccessChange {
    AccessChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record: Value::from(record),
    }
}

fn keys(read: &AccessRecords) -> Vec<&str> {
    read.records.iter().map(|r| r.key.as_str()).collect()
}

/// Adds `key` to `kind` unless any of `kinds` holds it; whether it did.
fn add_if_absent(store: &mut areyto_core::SqlStore, kind: &str, kinds: &[&str], key: &str) -> bool {
    store
        .update_access(kinds, |read| {
            if read.iter().any(|k| k.records.iter().any(|r| r.key == key)) {
                Ok::<_, Error>((Vec::new(), false))
            } else {
                Ok((vec![put(kind, key, "made")], true))
            }
        })
        .expect("an update")
}

#[test]
fn records_are_put_read_and_removed_and_the_revision_moves_only_on_a_change() {
    let mut store = common::store();
    assert_eq!(store.access_revision(KEYS).expect("a revision"), 0);
    let empty = store.access_records(KEYS).expect("records");
    assert_eq!((empty.revision, empty.records.len()), (0, 0));

    store
        .update_access(&[KEYS], |_| {
            Ok::<_, Error>((vec![put(KEYS, "b", "two"), put(KEYS, "a", "one")], ()))
        })
        .expect("put");
    let read = store.access_records(KEYS).expect("records");
    assert_eq!(keys(&read), ["a", "b"], "by key");
    assert_eq!(read.revision, 1, "one update is one change");
    assert_eq!(read.records[0].record, Value::from("one"));
    assert_eq!(
        store.access_record(KEYS, "b").expect("a record"),
        Some(Value::from("two"))
    );
    assert_eq!(store.access_record(KEYS, "c").expect("none"), None);
    assert_eq!(store.access_revision(ACCOUNTS).expect("a revision"), 0);

    store
        .update_access(&[KEYS], |_| {
            Ok::<_, Error>((
                vec![
                    put(KEYS, "a", "one"),
                    AccessChange::Remove {
                        kind: KEYS.to_string(),
                        key: "c".to_string(),
                    },
                ],
                (),
            ))
        })
        .expect("nothing to change");
    assert_eq!(
        store.access_revision(KEYS).expect("a revision"),
        1,
        "the same record again and a removal of none change nothing"
    );

    let answer = store
        .update_access(&[KEYS, ACCOUNTS], |read| {
            assert_eq!(read[0].kind, KEYS);
            assert_eq!(read[1].kind, ACCOUNTS);
            Ok::<_, Error>((
                vec![
                    put(KEYS, "a", "changed"),
                    AccessChange::Remove {
                        kind: KEYS.to_string(),
                        key: "b".to_string(),
                    },
                    put(ACCOUNTS, "z", "other"),
                ],
                "answered",
            ))
        })
        .expect("changed");
    assert_eq!(answer, "answered");
    let read = store.access_records(KEYS).expect("records");
    assert_eq!(keys(&read), ["a"]);
    assert_eq!(read.revision, 2);
    assert_eq!(store.access_revision(ACCOUNTS).expect("a revision"), 1);

    store
        .update_access(&[KEYS], |_| {
            Ok::<_, Error>((
                vec![AccessChange::Remove {
                    kind: KEYS.to_string(),
                    key: "a".to_string(),
                }],
                (),
            ))
        })
        .expect("removed");
    let read = store.access_records(KEYS).expect("records");
    assert_eq!(
        (read.revision, read.records.len()),
        (3, 0),
        "a kind emptied keeps counting"
    );
}

#[test]
fn a_refused_decision_or_a_change_to_a_kind_not_read_writes_nothing() {
    let mut store = common::store();
    let refused = store.update_access(&[KEYS], |_| {
        Err::<(Vec<AccessChange>, ()), _>(Error::Invalid("no".to_string()))
    });
    assert!(matches!(refused, Err(Error::Invalid(ref why)) if why == "no"));
    let unread = store.update_access(&[KEYS], |_| {
        Ok::<_, Error>((vec![put(KEYS, "a", "one"), put(ACCOUNTS, "a", "one")], ()))
    });
    let why = unread.expect_err("an unread kind is refused").to_string();
    assert!(why.contains(ACCOUNTS), "{why}");
    assert_eq!(store.access_record(KEYS, "a").expect("read"), None);
    assert_eq!(store.access_revision(KEYS).expect("a revision"), 0);
}

#[test]
fn records_survive_reopening_and_every_connection_sees_another_s_change() {
    let db = common::TempDb::new("access-shared");
    let mut one = db.open();
    let two = db.open();
    assert!(add_if_absent(&mut one, KEYS, &[KEYS], "alice"));
    assert_eq!(two.access_revision(KEYS).expect("a revision"), 1);
    assert_eq!(keys(&two.access_records(KEYS).expect("records")), ["alice"]);
    drop((one, two));
    let again = db.open();
    assert_eq!(
        again.access_record(KEYS, "alice").expect("read"),
        Some(Value::from("made"))
    );
}

/// Each of `connections` runs `try_add` at once; how many added.
fn race(
    db: &common::TempDb,
    connections: usize,
    try_add: impl Fn(usize, &mut areyto_core::SqlStore) -> bool + Sync,
) -> usize {
    let mut stores: Vec<_> = (0..connections).map(|_| db.open()).collect();
    let ready = Barrier::new(connections);
    std::thread::scope(|scope| {
        let tries: Vec<_> = stores
            .iter_mut()
            .enumerate()
            .map(|(n, store)| {
                let (ready, try_add) = (&ready, &try_add);
                scope.spawn(move || {
                    ready.wait();
                    try_add(n, store)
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
fn of_connections_adding_one_key_at_once_exactly_one_wins() {
    let db = common::TempDb::new("access-race");
    for round in 0..5 {
        let key = format!("name-{round}");
        let added = race(&db, 6, |_, store| add_if_absent(store, KEYS, &[KEYS], &key));
        assert_eq!(added, 1, "round {round}");
    }
    let read = db.open().access_records(KEYS).expect("records");
    assert_eq!(read.records.len(), 5);
    assert_eq!(read.revision, 5);
}

#[test]
fn of_connections_taking_one_name_in_two_kinds_at_once_exactly_one_wins() {
    let db = common::TempDb::new("access-race-kinds");
    for round in 0..5 {
        let name = format!("name-{round}");
        let added = race(&db, 6, |n, store| {
            let kind = if n % 2 == 0 { KEYS } else { ACCOUNTS };
            add_if_absent(store, kind, &[KEYS, ACCOUNTS], &name)
        });
        assert_eq!(added, 1, "round {round}");
    }
    let store = db.open();
    let both = store.access_records(KEYS).expect("keys").records.len()
        + store
            .access_records(ACCOUNTS)
            .expect("accounts")
            .records
            .len();
    assert_eq!(both, 5);
}

#[test]
fn a_catalog_of_the_version_before_access_records_gains_their_tables() {
    let db = common::TempDb::new("access-version");
    // Version 3's layout, the last one before records, less the tables version 2 added.
    common::v3::Catalog::new().write(&db.raw());
    db.raw()
        .write(|tx| {
            tx.batch(
                "DROP TABLE access_records; DROP TABLE access_revisions; \
                 UPDATE catalog_version SET version = 1;",
            )
        })
        .expect("the catalog as version 1 left it");
    let mut store = db.open();
    assert!(add_if_absent(&mut store, KEYS, &[KEYS], "alice"));
    let version = db
        .raw()
        .read_one("SELECT MAX(version) FROM catalog_version", &[])
        .expect("the version");
    assert!(version[0].int(0).expect("a number") >= 2, "past version 1");
}
