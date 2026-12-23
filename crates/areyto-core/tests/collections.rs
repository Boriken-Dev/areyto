//! Collections: a smart one is a saved query, a manual one keeps its members in order across a reopen.

mod common;

use areyto_core::Store;
use areyto_core::collections::Collection;
use areyto_core::query::{Query, Term, op};
use common::*;

#[test]
fn a_smart_collection_answers_its_query() {
    let mut s = store();
    add(&mut s, &["a", "b", "c"]);
    for (id, label) in [("a", "dog"), ("b", "cat"), ("c", "dog")] {
        s.write_layer(id, ENRICHER, &facets(vec![text("label", label)]))
            .expect("a label");
    }
    let dogs = Collection::smart(
        "dogs",
        "Dogs",
        Query {
            all: vec![Term::new("label", op::EQ, "dog")],
            ..Query::default()
        },
    );
    s.put_collection(&dogs).expect("stored");
    assert_eq!(
        s.collection_items("dogs", &Query::default())
            .expect("members"),
        ["a", "c"]
    );
    s.write_layer("b", ENRICHER, &facets(vec![text("label", "dog")]))
        .expect("b is a dog now");
    assert_eq!(
        s.collection_items("dogs", &Query::default())
            .expect("members"),
        ["a", "b", "c"]
    );
}

#[test]
fn a_manual_collection_keeps_its_order_after_a_reopen() {
    let db = TempDb::new("collections");
    {
        let mut s = db.open();
        add(&mut s, &["a", "b", "c"]);
        s.put_collection(&Collection::manual("mix", "Mix", true))
            .expect("stored");
        s.set_members("mix", &["c".to_string(), "a".to_string(), "b".to_string()])
            .expect("members");
    }
    let s = db.open();
    assert_eq!(
        s.collection_items("mix", &Query::default())
            .expect("members"),
        ["c", "a", "b"]
    );
    assert_eq!(
        s.collection("mix").expect("read").map(|c| c.name),
        Some("Mix".to_string())
    );
}

#[test]
fn an_unknown_collection_is_not_found() {
    let s = store();
    assert!(s.collection_items("nothing", &Query::default()).is_err());
}
