//! Events kept for the processes sharing a catalog: kept as Guatiao values, numbered by the database, read by id and
//! after an id, pruned by age, and on PostgreSQL (`AREYTO_TEST_POSTGRES_URL`) announced to listeners as they commit.

mod common;

use core::time::Duration;

use areyto_api::guatiao::{Map, Value};
use areyto_core::store::{EVENTS_CHANNEL, Heard};

/// An event of `kind`, as the server sends one.
fn event(kind: &str) -> Value {
    let mut event = Map::new();
    event.set("type", kind);
    event.set("done", 3_u64);
    event.into()
}

#[test]
fn events_are_numbered_in_order_and_read_by_id_and_after_an_id() {
    let mut store = common::store();
    assert_eq!(store.last_event().expect("none yet"), 0);
    let first = store
        .put_event("everyone", &event("item.added"))
        .expect("kept");
    let second = store
        .put_event("owner:ana", &event("play.ended"))
        .expect("kept");
    assert!(second > first, "{first} then {second}");
    assert_eq!(store.last_event().expect("the last"), second);
    let read = store.event(second).expect("read").expect("kept");
    assert_eq!(read.audience, "owner:ana");
    assert_eq!(read.event, event("play.ended"), "read back as written");
    assert!(read.at > 0);
    assert_eq!(store.event(second + 100).expect("read"), None);
    let after: Vec<i64> = store
        .events_after(0, 10)
        .expect("read")
        .iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(after, [first, second]);
    let after: Vec<i64> = store
        .events_after(first, 10)
        .expect("read")
        .iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(after, [second]);
    assert_eq!(store.events_after(0, 1).expect("read").len(), 1);
}

#[test]
fn old_events_are_pruned_and_ids_are_not_reused() {
    let mut store = common::store();
    let first = store.put_event("everyone", &Map::new()).expect("kept");
    assert_eq!(
        store
            .prune_events(Duration::from_secs(3600))
            .expect("pruned"),
        0
    );
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(store.prune_events(Duration::ZERO).expect("pruned"), 1);
    assert_eq!(store.event(first).expect("read"), None);
    let next = store.put_event("everyone", &Map::new()).expect("kept");
    assert!(next > first, "{first} then {next}");
}

#[test]
fn a_listener_hears_each_event_id_once_it_commits_on_postgresql() {
    let mut store = common::store();
    if !store.listens() {
        assert!(
            store.listen(&[EVENTS_CHANNEL]).is_err(),
            "this database has no listener: one process holds its catalog"
        );
        eprintln!(
            "skipped: {} names no PostgreSQL server",
            common::POSTGRES_URL
        );
        return;
    }
    // The channel is the database's, and the other tests of this binary announce their first ids on it: these are
    // numbered past them, so each can be told from theirs.
    for _ in 0..20 {
        store.put_event("everyone", &Map::new()).expect("kept");
    }
    let listener = store.listen(&[EVENTS_CHANNEL]).expect("a listener");
    let ids: Vec<i64> = (0..5)
        .map(|_| store.put_event("everyone", &Map::new()).expect("kept"))
        .collect();
    let mut heard: Vec<String> = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    // Each id is waited for, then the listener is read a while longer for a second announcement of any.
    let mut quiet = None;
    loop {
        let all = ids.iter().all(|id| heard.contains(&id.to_string()));
        assert!(
            std::time::Instant::now() < until,
            "events {ids:?} were not all announced: {heard:?}"
        );
        if all
            && quiet.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_secs(1)
        {
            break;
        }
        if let Some(Heard::Notification(n)) = listener
            .recv(Duration::from_millis(200))
            .expect("a listener")
            && n.channel == EVENTS_CHANNEL
        {
            heard.push(n.payload);
        }
    }
    for id in ids {
        let said = heard
            .iter()
            .filter(|payload| **payload == id.to_string())
            .count();
        assert_eq!(said, 1, "event {id} was announced {said} times: {heard:?}");
    }
}
