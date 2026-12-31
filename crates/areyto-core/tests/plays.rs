//! The log of plays: a sitting goes on or begins anew, is kept the time set, is its person's alone, goes with its
//! item, and answers `played-within`.

mod common;

use areyto_api::guatiao::Timestamp;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::state::{Place, Play};
use areyto_core::{DbStore, Settings, Store};
use common::*;

const OTHER: &str = "person:b";
const MINUTE: i64 = 60;
const DAY: i64 = 86_400;

fn when(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).expect("a time")
}

fn at(ms: u64) -> Place {
    Place::At {
        position_ms: Some(ms),
        unit: None,
    }
}

fn heard(s: &mut DbStore, person: &str, item: &str, place: Place, t: i64, target: Option<&str>) {
    s.set_place(person, item, place, when(t), target)
        .expect("a place");
}

fn log(s: &DbStore, person: &str) -> Vec<Play> {
    let (total, plays) = s.plays(person, 0, 100).expect("the log");
    assert_eq!(total, plays.len());
    plays
}

#[test]
fn a_sitting_goes_on_within_half_an_hour_and_then_another_begins() {
    let mut s = store();
    add(&mut s, &["a"]);
    let start = 1_800_000_000;
    heard(&mut s, PERSON, "a", at(1_000), start, None);
    heard(&mut s, PERSON, "a", at(2_000), start + 30 * MINUTE, None);
    heard(
        &mut s,
        PERSON,
        "a",
        Place::Finished,
        start + 40 * MINUTE,
        None,
    );
    let one = log(&s, PERSON);
    assert_eq!(one.len(), 1, "{one:?}");
    assert_eq!(
        (one[0].began, one[0].heard),
        (when(start), when(start + 40 * MINUTE))
    );
    // The end keeps how far the sitting got.
    assert_eq!((one[0].position_ms, one[0].finished), (Some(2_000), true));

    heard(&mut s, PERSON, "a", at(5), start + 70 * MINUTE + 1, None);
    let two = log(&s, PERSON);
    assert_eq!(two.len(), 2, "{two:?}");
    assert_eq!(two[0].began, when(start + 70 * MINUTE + 1), "newest first");
    assert!(!two[0].finished);

    // Somewhere else is another sitting, however soon.
    heard(&mut s, PERSON, "a", at(9), start + 71 * MINUTE, Some("tv"));
    let three = log(&s, PERSON);
    assert_eq!(three.len(), 3, "{three:?}");
    assert_eq!(three[0].target.as_deref(), Some("tv"));

    assert_eq!(
        s.plays(PERSON, 1, 1).expect("a page"),
        (3, vec![two[0].clone()])
    );
}

#[test]
fn a_log_is_its_persons_alone_and_an_item_takes_its_rows() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    let start = 1_800_000_000;
    heard(&mut s, PERSON, "a", at(1), start, None);
    heard(&mut s, PERSON, "b", at(1), start + MINUTE, None);
    heard(&mut s, OTHER, "a", at(1), start, None);
    let theirs = log(&s, OTHER);
    assert_eq!(theirs.len(), 1);
    assert!(!s.remove_play(PERSON, theirs[0].id).expect("not theirs"));
    assert_eq!(log(&s, OTHER), theirs);

    let newest = log(&s, PERSON)[0].id;
    assert!(s.remove_play(PERSON, newest).expect("their own"));
    assert_eq!(log(&s, PERSON).len(), 1);

    s.remove_item("a").expect("removed");
    assert!(log(&s, PERSON).is_empty());
    assert!(log(&s, OTHER).is_empty());

    heard(&mut s, PERSON, "b", at(1), start, None);
    heard(&mut s, OTHER, "b", at(1), start, None);
    s.remove_plays(PERSON).expect("all of theirs");
    assert!(log(&s, PERSON).is_empty());
    assert_eq!(log(&s, OTHER).len(), 1);
}

#[test]
fn plays_are_kept_the_days_set_and_none_at_zero() {
    let db = TempDb::new("plays-kept");
    let days = |keep_plays_days| {
        db.open_with(Settings {
            keep_plays_days,
            ..Settings::default()
        })
    };
    let mut s = days(10);
    add(&mut s, &["a", "b"]);
    let now = 1_800_000_000;
    heard(&mut s, PERSON, "a", at(1), now - 11 * DAY, None);
    heard(&mut s, PERSON, "b", at(1), now - 9 * DAY, None);
    assert_eq!(s.prune_plays(when(now)).expect("pruned"), 1);
    assert_eq!(log(&s, PERSON)[0].item, "b");

    let mut none = days(0);
    heard(&mut none, PERSON, "a", at(2), now, None);
    assert_eq!(log(&none, PERSON).len(), 1, "nothing new is logged");
    assert_eq!(none.prune_plays(when(now)).expect("pruned"), 1);
    assert!(log(&none, PERSON).is_empty());
    // The place is kept as before.
    let state = none
        .user_state(PERSON, "a")
        .expect("read")
        .expect("a state");
    assert_eq!(state.position_ms, Some(2));
}

#[test]
fn played_within_finds_what_the_persons_log_heard_of_lately() {
    let mut s = store();
    add(&mut s, &["a", "b", "c"]);
    let now = areyto_core::visibility::now().expect("the clock").seconds();
    heard(&mut s, PERSON, "a", at(1), now - 40 * DAY, None);
    heard(&mut s, PERSON, "b", at(1), now - DAY, None);
    heard(&mut s, OTHER, "c", at(1), now - DAY, None);

    let ask = |person: Option<&str>, op: &str, value: &str| Query {
        all: vec![Term::new(field::PLAYED_WITHIN, op, value)],
        ..Query::seen_by(person)
    };
    let ids = |query: &Query| s.query(query).expect("a query").ids;
    assert_eq!(ids(&ask(Some(PERSON), op::EQ, "30d")), ["b"]);
    assert_eq!(ids(&ask(Some(PERSON), op::EQ, "60d")), ["a", "b"]);
    assert_eq!(ids(&ask(Some(PERSON), op::NE, "30d")), ["a", "c"]);
    assert!(ids(&ask(None, op::EQ, "30d")).is_empty());
    assert!(s.query(&ask(Some(PERSON), op::EQ, "30")).is_err());
    assert!(s.query(&ask(None, op::GT, "30d")).is_err());
}
