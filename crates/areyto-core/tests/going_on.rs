//! What a person is going on with is a query of their own state: `state:going` answers the items they began and did
//! not finish, anywhere in the catalog, and `query_sorted` with `played` puts the latest played first. Hidden ones
//! stay out, as in every query. The batched reads a page uses answer what the reads one by one do.

mod common;

use areyto_api::guatiao::Timestamp;
use areyto_core::query::{self, Query, Term, field, op, sort, text};
use areyto_core::state::UserState;
use areyto_core::{DbStore, Error, Store};
use common::*;

const OTHER: &str = "person:b";

fn played(s: &mut DbStore, person: &str, id: &str, position_ms: Option<u64>, at: i64) {
    s.put_user_state(&UserState {
        person: person.to_string(),
        item: id.to_string(),
        position_ms,
        last_played: Some(Timestamp::from_unix(at, 0).expect("a time")),
        ..UserState::default()
    })
    .expect("a state");
}

fn going(person: Option<&str>) -> Query {
    Query {
        all: vec![Term::new(field::STATE, op::EQ, query::state::GOING)],
        person: person.map(str::to_string),
        ..Query::default()
    }
}

/// A catalog of 300 items, far more than a page, with the person's states on some far down it.
fn catalog() -> DbStore {
    let mut s = store();
    let ids: Vec<String> = (0..300).map(|n| format!("i{n:03}")).collect();
    for id in &ids {
        s.put_item(&item(id)).expect("an item");
    }
    played(&mut s, PERSON, "i290", Some(5_000), 1_800_000_300);
    played(&mut s, PERSON, "i007", Some(9_000), 1_800_000_100);
    played(&mut s, PERSON, "i150", Some(1_000), 1_800_000_200);
    // Finished: the place was cleared.
    played(&mut s, PERSON, "i151", None, 1_800_000_400);
    played(&mut s, OTHER, "i100", Some(1_000), 1_800_000_500);
    s
}

#[test]
fn going_answers_what_the_person_began_wherever_it_is_latest_first() {
    let s = catalog();
    let mine = s
        .query_sorted(&going(Some(PERSON)), sort::PLAYED, false)
        .expect("a query");
    assert_eq!(mine.ids, ["i290", "i150", "i007"]);
    let by_id = s.query(&going(Some(PERSON))).expect("a query");
    assert_eq!(by_id.ids, ["i007", "i150", "i290"]);
    let theirs = s.query(&going(Some(OTHER))).expect("a query");
    assert_eq!(theirs.ids, ["i100"]);
    assert!(s.query(&going(None)).expect("a query").ids.is_empty());
}

#[test]
fn the_text_form_names_it_and_other_words() {
    let s = catalog();
    let mut q = text::parse("state:going").expect("parsed");
    q.person = Some(PERSON.to_string());
    assert_eq!(s.query(&q).expect("a query").ids.len(), 3);
    let mut finished = text::parse("state:played").expect("parsed");
    finished.person = Some(PERSON.to_string());
    assert!(s.query(&finished).expect("a query").ids.is_empty());
    let mut not = text::parse("-state:going").expect("parsed");
    not.person = Some(PERSON.to_string());
    assert_eq!(s.query(&not).expect("a query").ids.len(), 297);
    let mut wrong = text::parse("state:paused").expect("parsed");
    wrong.person = Some(PERSON.to_string());
    assert!(matches!(s.query(&wrong), Err(Error::Invalid(_))));
    assert!(matches!(
        s.query_sorted(&q, "newest", false),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn what_the_person_hid_stays_out_of_what_they_go_on_with() {
    let mut s = catalog();
    s.set_hidden(PERSON, "i150", true).expect("hidden");
    let mine = s
        .query_sorted(&going(Some(PERSON)), sort::PLAYED, false)
        .expect("a query");
    assert_eq!(mine.ids, ["i290", "i007"]);
}

#[test]
fn played_first_puts_the_rest_after_by_id() {
    let s = catalog();
    let all = s
        .query_sorted(&Query::seen_by(Some(PERSON)), sort::PLAYED, false)
        .expect("a query");
    assert_eq!(all.ids.len(), 300);
    assert_eq!(all.ids[..5], ["i151", "i290", "i150", "i007", "i000"]);
}

#[test]
fn batched_reads_answer_as_reads_one_by_one() {
    let mut s = catalog();
    s.write_layer(
        "i007",
        ENRICHER,
        &facets(vec![text("genre", "a"), number("year", 2001)]),
    )
    .expect("a layer");
    let ids: Vec<String> = ["i290", "nothing", "i007"].map(String::from).to_vec();
    let items = s.items(&ids).expect("items");
    assert_eq!(
        items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["i290", "i007"]
    );
    assert_eq!(items[1], s.item("i007").expect("read").expect("there"));
    let values = s.values_of(&ids).expect("values");
    assert_eq!(values.get("i007"), Some(&s.values("i007").expect("values")));
    assert!(!values.contains_key("i290"));
    let states = s.user_states(PERSON, &ids).expect("states");
    assert_eq!(states.len(), 2);
    assert_eq!(
        states.get("i290"),
        s.user_state(PERSON, "i290").expect("a state").as_ref()
    );
}
