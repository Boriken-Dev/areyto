//! One query model over every facet: all, any and not over terms, hierarchies matched by `under`, and facet counts
//! that agree with a count by hand.

mod common;

use areyto_core::query::{Query, Term, op};
use areyto_core::{SqlStore, Store};
use common::*;

fn catalog() -> SqlStore {
    let mut s = store();
    add(&mut s, &["a", "b", "c", "d"]);
    s.put_item(&areyto_core::Item::new(
        "x",
        "other",
        "otherthing",
        areyto_api::shape::Shape::new("static", "single"),
    ))
    .expect("an item of another type");
    let layers: [(&str, Vec<areyto_api::facets::FacetValue>); 5] = [
        (
            "a",
            vec![
                number("year", 2001),
                text("label", "dog"),
                text("protocol", "eth/ipv4/tcp/tls"),
            ],
        ),
        (
            "b",
            vec![
                number("year", 2010),
                text("label", "cat"),
                text("protocol", "eth/ipv4/udp"),
            ],
        ),
        (
            "c",
            vec![
                number("year", 1999),
                text("label", "dog"),
                text("protocol", "eth/ipv4/tcp"),
            ],
        ),
        (
            "d",
            vec![
                number("year", 2020),
                text("label", "bird"),
                text("protocol", "eth/ipv6/tcp"),
            ],
        ),
        ("x", vec![number("year", 2015), text("label", "dog")]),
    ];
    for (id, values) in layers {
        s.write_layer(id, ENRICHER, &facets(values))
            .expect("a layer");
    }
    s
}

fn term(facet: &str, op: &str, value: &str) -> Term {
    Term::new(facet, op, value)
}

#[test]
fn all_and_not_narrow_by_type_number_and_label() {
    let s = catalog();
    let q = Query {
        all: vec![term("type", op::EQ, "mock"), term("year", op::GE, "2000")],
        not: vec![term("label", op::EQ, "cat")],
        ..Query::default()
    };
    assert_eq!(s.query(&q).expect("answers").ids, ["a", "d"]);
}

#[test]
fn not_on_an_item_column_keeps_items_whose_column_is_empty() {
    let s = catalog();
    let ids = |all: Vec<Term>, not: Vec<Term>| {
        s.query(&Query {
            all,
            not,
            ..Query::default()
        })
        .expect("answers")
        .ids
    };
    assert_eq!(
        ids(vec![], vec![term("type", op::EQ, "other")]),
        ["a", "b", "c", "d"]
    );
    assert_eq!(
        ids(
            vec![term("label", op::EQ, "dog")],
            vec![term("kind", op::EQ, "otherthing")]
        ),
        ["a", "c"]
    );
    assert_eq!(ids(vec![], vec![term("type", op::IN, "mock, none")]), ["x"]);
    // No item here is a part: its part column is empty, so no item is one of a part's layer, nor any part at all.
    let every = ["a", "b", "c", "d", "x"];
    assert_eq!(
        ids(vec![], vec![term("part", op::EQ, "enricher:cutter")]),
        every
    );
    assert_eq!(ids(vec![], vec![term("part", op::EXISTS, "")]), every);
    assert!(ids(vec![term("part", op::EXISTS, "")], vec![]).is_empty());
    assert_eq!(
        ids(
            vec![term("type", op::EQ, "mock"), term("year", op::LT, "2015")],
            vec![term("part", op::EXISTS, ""), term("label", op::EQ, "cat")]
        ),
        ["a", "c"]
    );
}

#[test]
fn any_widens() {
    let s = catalog();
    let q = Query {
        any: vec![term("label", op::EQ, "cat"), term("label", op::EQ, "bird")],
        ..Query::default()
    };
    assert_eq!(s.query(&q).expect("answers").ids, ["b", "d"]);
}

#[test]
fn under_matches_a_hierarchy_and_nothing_that_only_shares_a_prefix() {
    let mut s = catalog();
    add(&mut s, &["e"]);
    s.write_layer(
        "e",
        ENRICHER,
        &facets(vec![text("protocol", "eth/ipv4/tcpx")]),
    )
    .expect("a near miss");
    let q = Query {
        all: vec![term("protocol", op::UNDER, "eth/ipv4/tcp")],
        ..Query::default()
    };
    assert_eq!(s.query(&q).expect("answers").ids, ["a", "c"]);
}

/// `under` compares bytes on every backend: letter case counts, and `LIKE`'s wildcards are only characters.
#[test]
fn under_compares_bytes() {
    let mut s = store();
    add(&mut s, &["a", "b", "c", "d"]);
    for (id, value) in [
        ("a", "Rock/indie"),
        ("b", "rock/indie"),
        ("c", "r_ck/indie"),
        ("d", "r%/indie"),
    ] {
        s.write_layer(id, ENRICHER, &facets(vec![text("genre", value)]))
            .expect("a genre");
    }
    let under = |value: &str| {
        s.query(&Query {
            all: vec![term("genre", op::UNDER, value)],
            ..Query::default()
        })
        .expect("answers")
        .ids
    };
    assert_eq!(under("rock"), ["b"]);
    assert_eq!(under("Rock"), ["a"]);
    assert_eq!(under("r_ck"), ["c"]);
    assert_eq!(under("r%"), ["d"]);
}

#[test]
fn the_comparisons_and_in() {
    let s = catalog();
    let ids = |t: Term| {
        s.query(&Query {
            all: vec![t],
            ..Query::default()
        })
        .expect("answers")
        .ids
    };
    assert_eq!(ids(term("year", op::LT, "2001")), ["c"]);
    assert_eq!(ids(term("year", op::LE, "2001")), ["a", "c"]);
    assert_eq!(ids(term("year", op::GT, "2015")), ["d"]);
    assert_eq!(ids(term("label", op::NE, "dog")), ["b", "d"]);
    assert_eq!(ids(term("label", op::IN, "cat,bird")), ["b", "d"]);
    assert_eq!(ids(term("protocol", op::EXISTS, "")), ["a", "b", "c", "d"]);
    assert_eq!(ids(term("*", op::TEXT, "bird")), ["d"]);
}

#[test]
fn an_unknown_operator_is_refused() {
    let s = catalog();
    let q = Query {
        all: vec![term("year", "about", "2000")],
        ..Query::default()
    };
    assert!(s.query(&q).is_err());
}

#[test]
fn facet_counts_agree_with_a_count_by_hand() {
    let s = catalog();
    let q = Query {
        all: vec![term("year", op::GE, "2000")],
        ..Query::default()
    };
    let result = s.query(&q).expect("answers");
    assert_eq!(result.ids, ["a", "b", "d", "x"]);
    let count = |facet: &str, value: &str| {
        result
            .counts
            .iter()
            .find(|c| c.facet == facet && c.value == value)
            .map_or(0, |c| c.count)
    };
    // By hand, over a, b, d and x.
    assert_eq!(count("label", "dog"), 2);
    assert_eq!(count("label", "cat"), 1);
    assert_eq!(count("label", "bird"), 1);
    assert_eq!(count("protocol", "eth/ipv4/udp"), 1);
    assert_eq!(count("protocol", "eth/ipv4/tcp"), 0);
    let total: u64 = result
        .counts
        .iter()
        .filter(|c| c.facet == "label")
        .map(|c| c.count)
        .sum();
    assert_eq!(total, 4);
}
