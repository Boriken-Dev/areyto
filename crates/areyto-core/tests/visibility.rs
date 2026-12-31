//! Entries out of view: an item whose visibility is not `shown`, everything under it at any depth, and what a person
//! hid in their own view, are left out of everything gathered (the items, their counts, views, the map, the
//! timeline, the graph, collections, playlists, members, duplicates), unless a query asks for them; the store's own
//! reads still see every item. The visibility outlasts every write over the item, a rescan, a full rescan and a
//! changed file; a temporary one ends by the sweep.

extern crate alloc;

mod common;

use areyto_api::facets::{Entity, Relation};
use areyto_api::guatiao::Timestamp;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::kinds::source::Source;
use areyto_api::names::{self, visibility as word};
use areyto_core::collections::Collection;
use areyto_core::model::SourceRef;
use areyto_core::playlists::{self, Playlist, PlaylistEntry};
use areyto_core::query::{self, Query, Term, field, op, text};
use areyto_core::scan::{self, ScanOptions};
use areyto_core::state::{Place, UserState};
use areyto_core::times::unit;
use areyto_core::visibility::{self, Visibility};
use areyto_core::{DbStore, Error, Item, PartOf, Store};
use common::*;

const OTHER: &str = "person:b";

fn when(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).expect("a time")
}

fn set(word: &str) -> Visibility {
    Visibility {
        word: word.to_string(),
        by: Some(PERSON.to_string()),
        at: Some(when(1_800_000_000)),
        until: None,
    }
}

fn hide(s: &mut DbStore, id: &str, word: &str) {
    visibility::set(s, &[id.to_string()], &set(word)).expect("set");
}

fn under(id: &str, parent: &str) -> Item {
    Item {
        parent: Some(parent.to_string()),
        ..item(id)
    }
}

fn part(id: &str, whole: &str) -> Item {
    Item {
        part_of: Some(PartOf {
            layer: ENRICHER.to_string(),
            key: id.to_string(),
            ..PartOf::default()
        }),
        ..under(id, whole)
    }
}

fn ids(s: &DbStore, q: &Query) -> Vec<String> {
    s.query(q).expect("a query").ids
}

fn listed(s: &DbStore, text_form: &str) -> Vec<String> {
    ids(s, &text::parse(text_form).expect("a query"))
}

fn of(person: &str) -> Query {
    Query::seen_by(Some(person))
}

/// A show `s` with a season `s1` holding episodes `e1` and `e2`, `e1` with a part `p`; and `x` on its own.
fn tree() -> DbStore {
    let mut s = store();
    for item in [
        item("s"),
        under("s1", "s"),
        under("e1", "s1"),
        under("e2", "s1"),
        part("p", "e1"),
        item("x"),
    ] {
        s.put_item(&item).expect("stored");
    }
    s
}

#[test]
fn a_hidden_item_is_out_of_the_answer_and_its_counts_until_asked_for() {
    let mut s = store();
    add(&mut s, &["a", "b", "c"]);
    for (id, label) in [("a", "dog"), ("b", "cat"), ("c", "dog")] {
        s.write_layer(id, ENRICHER, &facets(vec![text("label", label)]))
            .expect("a label");
    }
    hide(&mut s, "b", word::HIDDEN);
    let all = s.query(&Query::default()).expect("a query");
    assert_eq!(all.ids, ["a", "c"]);
    assert!(
        all.counts.iter().all(|c| c.value != "cat"),
        "{:?}",
        all.counts
    );
    assert_eq!(listed(&s, "label:cat"), Vec::<String>::new());
    assert_eq!(listed(&s, "visibility:hidden"), ["b"]);
    assert_eq!(listed(&s, "visibility:hidden label:cat"), ["b"]);
    assert_eq!(listed(&s, "visibility:any"), ["a", "b", "c"]);
    assert_eq!(listed(&s, "visibility:shown"), ["a", "c"]);
    assert_eq!(listed(&s, "-visibility:hidden"), ["a", "c"]);
    assert_eq!(listed(&s, "visibility:in:shown,hidden"), ["a", "b", "c"]);
    // Opened by its id, it answers with its visibility.
    let b = s.item("b").expect("read").expect("kept");
    assert_eq!(b.visibility.word, word::HIDDEN);
    assert_eq!(b.out_of_view.as_deref(), Some(word::HIDDEN));
    hide(&mut s, "b", word::SHOWN);
    assert_eq!(ids(&s, &Query::default()), ["a", "b", "c"]);
}

#[test]
fn an_unknown_word_is_out_of_view_and_temporary_too() {
    let mut s = store();
    add(&mut s, &["a", "b", "c"]);
    hide(&mut s, "a", "archived");
    hide(&mut s, "b", word::TEMPORARY);
    assert_eq!(ids(&s, &Query::default()), ["c"]);
    assert_eq!(listed(&s, "visibility:archived"), ["a"]);
    assert_eq!(listed(&s, "visibility:temporary"), ["b"]);
}

#[test]
fn a_container_out_of_view_takes_everything_under_it_and_showing_it_brings_back_the_rest() {
    let mut s = tree();
    hide(&mut s, "e2", word::HIDDEN);
    assert_eq!(ids(&s, &Query::default()), ["e1", "p", "s", "s1", "x"]);
    hide(&mut s, "s", word::HIDDEN);
    assert_eq!(ids(&s, &Query::default()), ["x"]);
    // One put under it now is out of view with it; one moved out of it comes back.
    s.put_item(&under("e3", "s1")).expect("stored");
    assert_eq!(ids(&s, &Query::default()), ["x"]);
    s.put_item(&item("e3")).expect("moved");
    assert_eq!(ids(&s, &Query::default()), ["e3", "x"]);
    assert_eq!(
        s.item("p").expect("read").and_then(|p| p.out_of_view),
        Some(word::HIDDEN.to_string()),
        "a part, at the fourth level"
    );
    hide(&mut s, "s", word::SHOWN);
    assert_eq!(
        ids(&s, &Query::default()),
        ["e1", "e3", "p", "s", "s1", "x"]
    );
    // The store's own reads see every item.
    assert_eq!(s.members("s1").expect("members").len(), 2);
    assert!(s.item("e2").expect("read").is_some());
    let seen: Vec<String> = query::members(&s, "s1", &Query::default())
        .expect("members")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(seen, ["e1"]);
}

#[test]
fn a_member_put_before_its_container_is_out_of_view_when_the_container_comes_hidden() {
    let mut s = store();
    s.put_item(&under("m", "c")).expect("a member first");
    s.put_item(&Item {
        visibility: set(word::HIDDEN),
        ..item("c")
    })
    .expect("its container, new and hidden");
    assert_eq!(listed(&s, "visibility:any"), ["c", "m"]);
    assert_eq!(ids(&s, &Query::default()), Vec::<String>::new());
}

#[test]
fn a_visibility_outlasts_every_write_over_the_item_and_its_parts() {
    let mut s = tree();
    hide(&mut s, "e1", word::HIDDEN);
    // A scan, a pairing and a job write the item whole, as they found it.
    s.put_item(&under("e1", "s1")).expect("written again");
    s.put_item(&Item {
        visibility: Visibility::default(),
        out_of_view: None,
        title: Some("Paired".to_string()),
        ..under("e1", "s1")
    })
    .expect("written again");
    s.put_parts("e1", ENRICHER, &[(part("p", "e1"), Enrichment::default())])
        .expect("its parts again");
    assert_eq!(ids(&s, &Query::default()), ["e2", "s", "s1", "x"]);
    let e1 = s.item("e1").expect("read").expect("kept");
    assert_eq!(e1.visibility, set(word::HIDDEN));
    assert_eq!(e1.title.as_deref(), Some("Paired"));
}

#[test]
fn a_rescan_a_full_rescan_and_a_changed_file_keep_it_hidden() {
    use common::index::{id_of, library, providers, run_scan, source};
    let src = source(&[("a.mock", "red"), ("b.mock", "blue")]);
    let providers = providers(&src);
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let a = id_of(&s, "a.mock");
    hide(&mut s, &a, word::HIDDEN);
    let b = id_of(&s, "b.mock");
    let in_view = |s: &DbStore| ids(s, &Query::default());
    assert_eq!(in_view(&s), core::slice::from_ref(&b));
    run_scan(&mut s, &providers, &library());
    scan::scan_with(&mut s, &providers, &library(), &ScanOptions { full: true }).expect("full");
    assert_eq!(in_view(&s), core::slice::from_ref(&b));
    src.write("a.mock", b"green, and changed")
        .expect("a change");
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.changed, core::slice::from_ref(&a), "{report:?}");
    assert_eq!(in_view(&s), [b]);
    assert_eq!(
        s.item(&a).expect("read").map(|i| i.visibility),
        Some(set(word::HIDDEN))
    );
}

#[test]
fn a_persons_hiding_is_out_of_their_view_alone() {
    let mut s = tree();
    s.put_user_state(&UserState {
        person: PERSON.to_string(),
        item: "s1".to_string(),
        hidden: true,
        ..UserState::default()
    })
    .expect("hidden by a");
    assert_eq!(ids(&s, &of(PERSON)), ["s", "x"]);
    assert_eq!(ids(&s, &of(OTHER)), ["e1", "e2", "p", "s", "s1", "x"]);
    assert_eq!(
        ids(&s, &Query::default()),
        ["e1", "e2", "p", "s", "s1", "x"]
    );
    let mine = Query {
        all: vec![Term::new(
            field::VISIBILITY,
            op::EQ,
            query::visibility::MINE,
        )],
        ..of(PERSON)
    };
    assert_eq!(ids(&s, &mine), ["e1", "e2", "p", "s1"]);
    // One added under it later is out of their view too.
    s.put_item(&under("e3", "s1")).expect("stored");
    assert_eq!(ids(&s, &of(PERSON)), ["s", "x"]);
    s.put_user_state(&UserState {
        person: PERSON.to_string(),
        item: "s1".to_string(),
        hidden: false,
        ..UserState::default()
    })
    .expect("shown again");
    assert_eq!(
        ids(&s, &of(PERSON)),
        ["e1", "e2", "e3", "p", "s", "s1", "x"]
    );
}

#[test]
fn hiding_for_oneself_keeps_the_rest_of_the_persons_state() {
    let mut s = tree();
    let place = UserState {
        person: PERSON.to_string(),
        item: "e1".to_string(),
        position_ms: Some(61_000),
        played: 2,
        favourite: true,
        rating: Some(4),
        ..UserState::default()
    };
    s.put_user_state(&place).expect("a place");
    let kept = s.set_hidden(PERSON, "e1", true).expect("hidden");
    assert_eq!(
        kept,
        UserState {
            hidden: true,
            ..place.clone()
        }
    );
    assert_eq!(s.user_state(PERSON, "e1").expect("read"), Some(kept));
    assert_eq!(
        ids(&s, &of(PERSON)),
        ["e2", "s", "s1", "x"],
        "its part with it"
    );
    assert_eq!(s.set_hidden(PERSON, "e1", false).expect("shown"), place);
    assert_eq!(ids(&s, &of(PERSON)), ["e1", "e2", "p", "s", "s1", "x"]);
    // With no state yet, hiding makes one that says nothing else.
    let fresh = s.set_hidden(OTHER, "x", true).expect("hidden");
    assert_eq!(
        fresh,
        UserState {
            person: OTHER.to_string(),
            item: "x".to_string(),
            hidden: true,
            ..UserState::default()
        }
    );
    assert_eq!(ids(&s, &of(OTHER)), ["e1", "e2", "p", "s", "s1"]);
}

#[test]
fn a_place_keeps_the_rest_of_the_persons_state() {
    let mut s = tree();
    let before = UserState {
        person: PERSON.to_string(),
        item: "e1".to_string(),
        position_ms: Some(61_000),
        played: 2,
        last_played: Some(when(1_700_000_000)),
        favourite: true,
        rating: Some(4),
        hidden: true,
        ..UserState::default()
    };
    s.put_user_state(&before).expect("a state");
    let at = |position_ms, unit| Place::At { position_ms, unit };
    let kept = s
        .set_place(
            PERSON,
            "e1",
            at(Some(5_000), None),
            when(1_800_000_000),
            None,
        )
        .expect("a place");
    let moved = UserState {
        position_ms: Some(5_000),
        last_played: Some(when(1_800_000_000)),
        ..before.clone()
    };
    assert_eq!(kept, moved);
    assert_eq!(s.user_state(PERSON, "e1").expect("read"), Some(kept));
    assert!(
        !ids(&s, &of(PERSON)).contains(&"e1".to_string()),
        "still hidden"
    );
    let unit = s
        .set_place(PERSON, "e1", at(None, Some(3)), when(1_800_000_001), None)
        .expect("a unit");
    assert_eq!(
        (unit.position_ms, unit.unit, unit.played),
        (None, Some(3), 2)
    );
    let done = s
        .set_place(PERSON, "e1", Place::Finished, when(1_800_000_002), None)
        .expect("the end");
    assert_eq!(
        done,
        UserState {
            position_ms: None,
            unit: None,
            played: 3,
            last_played: Some(when(1_800_000_002)),
            ..before
        }
    );
    // With no state yet, a place makes one that says nothing else.
    let fresh = s
        .set_place(OTHER, "x", at(Some(1), None), when(1_800_000_003), None)
        .expect("a first place");
    assert_eq!(
        fresh,
        UserState {
            person: OTHER.to_string(),
            item: "x".to_string(),
            position_ms: Some(1),
            last_played: Some(when(1_800_000_003)),
            ..UserState::default()
        }
    );
    assert!(ids(&s, &of(OTHER)).contains(&"x".to_string()), "not hidden");
}

#[test]
fn what_is_out_of_view_is_out_of_the_map_the_timeline_and_the_graph() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    for id in ["a", "b"] {
        let layer = Enrichment {
            places: vec![point(18.0, -66.0)],
            times: vec![time(
                names::time_reason::TAKEN,
                "2026-05-01T00:00:00Z",
                None,
            )],
            entities: vec![Entity {
                id: format!("host-{id}"),
                kind: names::entity::HOST.to_string(),
                ..Entity::default()
            }],
            relations: vec![Relation {
                from: format!("host-{id}"),
                to: "host-z".to_string(),
                kind: names::relation::TALKED_TO.to_string(),
                ..Relation::default()
            }],
            ..Enrichment::default()
        };
        s.write_layer(id, ENRICHER, &layer).expect("written");
    }
    hide(&mut s, "b", word::HIDDEN);
    let clusters = s.clusters(&Query::default(), 0).expect("clusters");
    assert_eq!(clusters.iter().map(|c| c.count).sum::<u64>(), 1);
    let buckets = s
        .histogram(&Query::default(), unit::YEAR, None)
        .expect("a histogram");
    assert_eq!(buckets.iter().map(|b| b.count).sum::<u64>(), 1);
    let graph = s.graph(&Query::default()).expect("a graph");
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].from, "host-a");
    let views = s.query(&Query::default()).expect("a query").views;
    assert!(!views.is_empty(), "{views:?}");
    assert_eq!(
        s.query(&text::parse("visibility:hidden").expect("q"))
            .expect("a query")
            .ids,
        ["b"]
    );
}

#[test]
fn collections_playlists_and_duplicates_leave_out_what_is_out_of_view() {
    let mut s = store();
    for id in ["a", "b", "c"] {
        s.put_item(&Item {
            hash: Some("sample256:same".to_string()),
            ..item(id)
        })
        .expect("stored");
        s.write_layer(id, ENRICHER, &facets(vec![text("label", "dog")]))
            .expect("a label");
    }
    s.put_collection(&Collection::smart(
        "dogs",
        "Dogs",
        Query {
            all: vec![Term::new("label", op::EQ, "dog")],
            ..Query::default()
        },
    ))
    .expect("smart");
    s.put_collection(&Collection::manual("mix", "Mix", true))
        .expect("manual");
    s.set_members("mix", &["c".to_string(), "b".to_string(), "a".to_string()])
        .expect("members");
    s.put_playlist(&Playlist {
        id: "list".to_string(),
        name: "List".to_string(),
        entries: ["b", "a"]
            .into_iter()
            .map(|item| PlaylistEntry {
                item: item.to_string(),
                ..PlaylistEntry::default()
            })
            .collect(),
        ..Playlist::default()
    })
    .expect("a playlist");
    hide(&mut s, "b", word::HIDDEN);
    s.put_user_state(&UserState {
        person: PERSON.to_string(),
        item: "c".to_string(),
        hidden: true,
        ..UserState::default()
    })
    .expect("hidden by a");
    let everyone = Query::default();
    assert_eq!(
        s.collection_items("dogs", &everyone).expect("smart"),
        ["a", "c"]
    );
    assert_eq!(
        s.collection_items("dogs", &of(PERSON)).expect("smart"),
        ["a"]
    );
    assert_eq!(
        s.collection_items("mix", &everyone).expect("manual"),
        ["c", "a"]
    );
    assert_eq!(
        s.collection_items("mix", &of(PERSON)).expect("manual"),
        ["a"]
    );
    assert_eq!(
        s.collection_items("mix", &Query::everything())
            .expect("manual"),
        ["c", "b", "a"]
    );
    let entries: Vec<String> = playlists::entries(&s, "list", &everyone)
        .expect("entries")
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert_eq!(entries, ["a"]);
    assert_eq!(s.duplicates(&everyone).expect("duplicates"), [["a", "c"]]);
    assert!(s.duplicates(&of(PERSON)).expect("duplicates").is_empty());
    assert_eq!(
        s.duplicates(&Query::everything()).expect("duplicates"),
        [["a", "b", "c"]]
    );
}

#[test]
fn only_known_words_are_asked_and_an_end_only_for_temporary() {
    let at = when(1_800_000_000);
    assert!(visibility::asked("archived", None, PERSON, at).is_err());
    assert!(visibility::asked(word::HIDDEN, Some(at), PERSON, at).is_err());
    assert!(visibility::asked(word::TEMPORARY, Some(at), PERSON, at).is_ok());
    assert!(visibility::asked(word::SHOWN, None, PERSON, at).is_ok());
    let mut s = store();
    add(&mut s, &["a"]);
    let missing = visibility::set(
        &mut s,
        &["a".to_string(), "nothing".to_string()],
        &set(word::HIDDEN),
    );
    assert!(missing.is_err());
    assert_eq!(ids(&s, &Query::default()), ["a"], "nothing set");
}

#[test]
fn the_sweep_forgets_an_ended_temporary_entry_with_no_file_and_hides_one_with_a_file() {
    let mut s = store();
    let file = Item {
        source: Some(SourceRef {
            source: "mem".to_string(),
            key: "f.mock".to_string(),
            stamp: "1".to_string(),
        }),
        ..item("f")
    };
    for item in [
        file,
        item("whole"),
        part("cut", "whole"),
        item("made"),
        item("group"),
        under("member", "group"),
        item("later"),
        item("open"),
    ] {
        s.put_item(&item).expect("stored");
    }
    let ending = |until: i64| Visibility {
        until: Some(when(until)),
        ..set(word::TEMPORARY)
    };
    let named = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
    visibility::set(
        &mut s,
        &named(&["f", "cut", "made", "group"]),
        &ending(1_800_000_100),
    )
    .expect("set");
    visibility::set(&mut s, &named(&["later"]), &ending(1_900_000_000)).expect("set");
    visibility::set(&mut s, &named(&["open"]), &set(word::TEMPORARY)).expect("set");
    let swept = visibility::sweep(&mut s, when(1_800_000_200)).expect("swept");
    assert_eq!(swept.forgotten, ["cut", "made"]);
    assert_eq!(swept.hidden, ["f", "group"]);
    assert!(s.item("cut").expect("read").is_none());
    assert!(s.item("made").expect("read").is_none());
    let f = s.item("f").expect("read").expect("kept");
    assert_eq!(f.visibility.word, word::HIDDEN);
    assert_eq!(f.visibility.until, None);
    assert_eq!(
        listed(&s, "visibility:temporary"),
        ["later", "open"],
        "no end, or one still to come"
    );
    assert_eq!(listed(&s, "visibility:hidden"), ["f", "group", "member"]);
    assert_eq!(ids(&s, &Query::default()), ["whole"]);
}

/// Refuses, behind the store's back, any write of the item `refused`: a store failing in the middle of a write.
fn refuse_writes_of(db: &TempDb, refused: &str) {
    let sql = if postgres_url().is_some() {
        format!(
            "CREATE FUNCTION refuse_item() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$ \
             LANGUAGE plpgsql; \
             CREATE TRIGGER refuse_item BEFORE INSERT OR UPDATE ON items FOR EACH ROW \
             WHEN (NEW.id = '{refused}') EXECUTE FUNCTION refuse_item()"
        )
    } else {
        format!(
            "CREATE TRIGGER refuse_update BEFORE UPDATE ON items WHEN NEW.id = '{refused}' \
             BEGIN SELECT RAISE(ABORT, 'refused'); END; \
             CREATE TRIGGER refuse_insert BEFORE INSERT ON items WHEN NEW.id = '{refused}' \
             BEGIN SELECT RAISE(ABORT, 'refused'); END"
        )
    };
    db.raw()
        .write(|tx| tx.batch(&sql))
        .expect("the write refused");
}

#[test]
fn several_items_are_set_all_or_none_when_the_store_fails_in_the_middle() {
    let db = TempDb::new("visibility-all-or-none");
    let mut s = db.open();
    add(&mut s, &["a", "b", "c"]);
    refuse_writes_of(&db, "b");
    let failed = visibility::set(
        &mut s,
        &["a".to_string(), "b".to_string(), "c".to_string()],
        &set(word::HIDDEN),
    );
    assert!(matches!(failed, Err(Error::Database(_))), "{failed:?}");
    assert_eq!(ids(&s, &Query::default()), ["a", "b", "c"], "none set");
    assert_eq!(listed(&s, "visibility:hidden"), Vec::<String>::new());
}

#[test]
fn a_store_failing_to_read_is_not_answered_as_an_item_not_found() {
    let db = TempDb::new("visibility-unreadable");
    let mut s = db.open();
    add(&mut s, &["a"]);
    db.raw()
        .write(|tx| tx.batch("ALTER TABLE items RENAME TO items_gone"))
        .expect("the items out of the store's reach");
    let failed = visibility::set(&mut s, &["a".to_string()], &set(word::HIDDEN));
    assert!(matches!(failed, Err(Error::Database(_))), "{failed:?}");
}
