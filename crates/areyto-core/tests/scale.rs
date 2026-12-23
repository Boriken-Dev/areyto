//! A catalog of about 5,000 items, all sharing one facet value and many sharing others, with a few of them rejected,
//! answers the unfiltered query (its facet counts over every item included) and filtered ones in time far below what
//! a lookup per value of every value sharing its facet and text would take; and writing one more layer costs about
//! what it cost in a small catalog. Runs on the backend the run chose (`AREYTO_TEST_POSTGRES_URL`).
//!
//! Each bound is about ten times what a debug build measured on a developer's machine, fastest of three runs: a slow
//! runner stays inside it, a query whose cost grows with the square of the catalog does not.

mod common;

use core::time::Duration;
use std::io::Write as _;
use std::time::Instant;

use areyto_api::kinds::enricher::Enrichment;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::{DbStore, Item, PartOf, QueryResult, Store};
use common::*;

/// The items with values, written as parts of [`WHOLES`] wholes.
const ITEMS: usize = 5_000;
const WHOLES: usize = 50;
/// Every this many items, a person rejects the label all of them share.
const REJECT_EVERY: usize = 500;

const GENRES: usize = 10;
const COLOURS: [&str; 3] = ["red", "green", "blue"];
const YEARS: usize = 30;
/// The items a list answers at once, as the server's page.
const PAGE: usize = 100;

/// How long a query may take: the bound of a catalog in a file or memory, then of one on a server, whichever this run
/// uses.
fn bound(alone_ms: u64, server_ms: u64) -> Duration {
    Duration::from_millis(if postgres_url().is_some() {
        server_ms
    } else {
        alone_ms
    })
}

/// Where this run keeps its catalogs, for the report.
fn kept() -> &'static str {
    if postgres_url().is_some() {
        "a server"
    } else {
        "a file or memory"
    }
}

fn id(n: usize) -> String {
    format!("w{:02}#{ENRICHER}#{n:05}", n / (ITEMS / WHOLES))
}

/// The item `n` and its layer: the label every item shares, a genre a tenth share, a colour a third share, a year (a
/// number) a thirtieth share, and a title of its own.
fn valued(n: usize) -> (Item, Enrichment) {
    let whole = format!("w{:02}", n / (ITEMS / WHOLES));
    let part = Item {
        parent: Some(whole),
        part_of: Some(PartOf {
            layer: ENRICHER.to_string(),
            key: format!("{n:05}"),
            ..PartOf::default()
        }),
        ..item(&id(n))
    };
    let year = 1990 + i64::try_from(n % YEARS).expect("a year");
    let layer = facets(vec![
        text("labels", "red fox"),
        text("genre", &format!("g{}", n % GENRES)),
        text("colour", COLOURS[n % COLOURS.len()]),
        number("year", year),
        text("title", &format!("title {n}")),
    ]);
    (part, layer)
}

/// Items `0..ITEMS`, a whole's parts to a transaction: written one item at a time, a catalog on PostgreSQL commits
/// ten thousand transactions, which a loaded disk makes minutes. Then the rejections.
fn seed(s: &mut DbStore) {
    let per_whole = ITEMS / WHOLES;
    for w in 0..WHOLES {
        let whole = format!("w{w:02}");
        s.put_item(&item(&whole)).expect("a whole");
        let parts: Vec<(Item, Enrichment)> =
            (w * per_whole..(w + 1) * per_whole).map(valued).collect();
        s.put_parts(&whole, ENRICHER, &parts).expect("its parts");
    }
    for n in (0..ITEMS).step_by(REJECT_EVERY) {
        s.reject(&id(n), "labels", "red fox", PERSON)
            .expect("a rejection");
    }
}

/// The query's answer and the fastest of three runs: a run slowed by a busy machine says nothing of the query.
fn timed(s: &DbStore, query: &Query) -> (QueryResult, Duration) {
    let mut fastest = Duration::MAX;
    let mut answer = None;
    for _ in 0..3 {
        let started = Instant::now();
        let result = s.query(query).expect("a query");
        fastest = fastest.min(started.elapsed());
        answer = Some(result);
    }
    (answer.expect("three runs"), fastest)
}

fn count(result: &QueryResult, facet: &str, value: &str) -> u64 {
    result
        .counts
        .iter()
        .find(|c| c.facet == facet && c.value == value)
        .map_or(0, |c| c.count)
}

fn n(count: usize) -> u64 {
    u64::try_from(count).expect("a count")
}

/// Says what was measured, past the test harness's capture, which hides a passing test's output.
fn report(what: &str, took: Duration, bound: Duration) {
    let _ = writeln!(
        std::io::stderr(),
        "scale on {}, {ITEMS} items: {what} took {took:?} (bound {bound:?})",
        kept()
    );
}

/// The first page of `ids` as a list answers it, and the fastest of three reads of it.
fn page(s: &DbStore, ids: &[String]) -> Duration {
    let mut fastest = Duration::MAX;
    for _ in 0..3 {
        let started = Instant::now();
        for id in ids.iter().take(PAGE) {
            assert!(s.item(id).expect("an item").is_some(), "{id}");
        }
        fastest = fastest.min(started.elapsed());
    }
    fastest
}

/// What the effective view's lookup of rejections once made quadratic: facet counts over every item.
#[test]
fn whole_catalog_queries_and_their_facet_counts_stay_far_below_quadratic() {
    let mut s = store();
    seed(&mut s);
    let rejected = n(ITEMS / REJECT_EVERY);

    let (all, unfiltered) = timed(&s, &Query::default());
    assert_eq!(all.ids.len(), ITEMS + WHOLES);
    let first_page = page(&s, &all.ids);
    assert_eq!(count(&all, "labels", "red fox"), n(ITEMS) - rejected);
    assert_eq!(count(&all, "genre", "g3"), n(ITEMS / GENRES));
    assert_eq!(
        count(&all, "year", "1999"),
        n((0..ITEMS).filter(|i| i % YEARS == 9).count())
    );
    assert_eq!(count(&all, "title", "title 4999"), 1);
    assert_eq!(
        all.counts.len(),
        1 + GENRES + COLOURS.len() + YEARS + ITEMS,
        "one count per facet value"
    );

    let genre = Query {
        all: vec![Term::new("genre", op::EQ, "g3")],
        ..Query::default()
    };
    let (in_genre, by_genre) = timed(&s, &genre);
    assert_eq!(in_genre.ids.len(), ITEMS / GENRES);
    assert_eq!(
        count(&in_genre, "labels", "red fox"),
        n(ITEMS / GENRES),
        "no rejection is in g3"
    );

    let mixed = Query {
        all: vec![Term::new("labels", op::EQ, "red fox")],
        any: vec![
            Term::new("colour", op::IN, "red, blue"),
            Term::new("year", op::GE, "2015"),
        ],
        not: vec![Term::new("genre", op::EQ, "g1")],
        person: None,
    };
    let (in_mixed, by_mixed) = timed(&s, &mixed);
    let expected = (0..ITEMS)
        .filter(|i| i % REJECT_EVERY != 0 && i % GENRES != 1)
        .filter(|i| COLOURS[i % COLOURS.len()] != "green" || 1990 + i % YEARS >= 2015)
        .count();
    assert_eq!(in_mixed.ids.len(), expected);
    assert_eq!(count(&in_mixed, "genre", "g1"), 0);
    assert_eq!(count(&in_mixed, "labels", "red fox"), n(expected));

    let bounds = [
        ("the unfiltered query", unfiltered, bound(700, 800)),
        ("a page of its items", first_page, bound(40, 1_500)),
        ("a query by genre", by_genre, bound(250, 250)),
        ("a query of all, any and not", by_mixed, bound(1_800, 1_500)),
    ];
    for (what, took, bound) in bounds {
        report(what, took, bound);
    }
    for (what, took, bound) in bounds {
        assert!(took < bound, "{what}: {took:?}, past {bound:?}");
    }
}

#[test]
fn a_text_query_over_a_value_most_items_share_stays_far_below_quadratic() {
    let mut s = store();
    seed(&mut s);
    let rejected = n(ITEMS / REJECT_EVERY);
    let words = Query {
        all: vec![Term::new(field::ANY_TEXT, op::TEXT, "red fox")],
        ..Query::default()
    };
    let (with_words, by_text) = timed(&s, &words);
    assert_eq!(
        with_words.ids.len(),
        ITEMS - ITEMS / REJECT_EVERY,
        "a rejected value is not found"
    );
    assert_eq!(
        count(&with_words, "genre", "g0"),
        n(ITEMS / GENRES) - rejected
    );
    // A file has had no linear run to measure: it is held to a server's bound.
    let bound = bound(2_000, 2_000);
    report("a text query", by_text, bound);
    assert!(by_text < bound, "{by_text:?}, past {bound:?}");
}

/// The middle of `times` writes of one item's layer in `s`.
fn layer_write(s: &mut DbStore, item: &str, times: usize) -> Duration {
    let mut took: Vec<Duration> = (0..times)
        .map(|round| {
            let layer = facets(vec![
                text("labels", &format!("round {round}")),
                text("genre", "g0"),
            ]);
            let started = Instant::now();
            s.write_layer(item, PERSON, &layer).expect("a layer");
            started.elapsed()
        })
        .collect();
    took.sort_unstable();
    took[times / 2]
}

#[test]
fn writing_a_layer_costs_about_the_same_in_a_large_catalog_as_in_a_small_one() {
    let mut s = store();
    for w in 0..WHOLES / 10 {
        let whole = format!("w{w:02}");
        let per_whole = ITEMS / WHOLES;
        let parts: Vec<(Item, Enrichment)> =
            (w * per_whole..(w + 1) * per_whole).map(valued).collect();
        s.put_parts(&whole, ENRICHER, &parts).expect("its parts");
    }
    let small = layer_write(&mut s, &id(0), 21);
    let mut large = store();
    seed(&mut large);
    let large = layer_write(&mut large, &id(0), 21);
    let _ = writeln!(
        std::io::stderr(),
        "scale on {}: a layer written among {} items took {small:?}, among {ITEMS} {large:?}",
        kept(),
        ITEMS / 10,
    );
    assert!(
        large < small * 3 + Duration::from_millis(5),
        "{large:?} among {ITEMS} items, {small:?} among {}",
        ITEMS / 10
    );
}
