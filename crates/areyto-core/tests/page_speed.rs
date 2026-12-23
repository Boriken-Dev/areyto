//! How long a page of 100 items of a catalog of 20,000 takes on SQLite: the query with its counts and views, then
//! each of the 100 items and its values, as the server lists them. A measurement, run by hand on each build to
//! compare: it prints the fastest of several runs and checks nothing about time.

mod common;

use core::time::Duration;
use std::time::Instant;

use areyto_core::query::{Query, Term, op};
use areyto_core::{DbStore, Item, Settings, Store};
use common::*;

const ITEMS: usize = 20_000;
const CONTAINERS: usize = 100;
const PAGE: usize = 100;
const RUNS: usize = 7;

/// The fastest of [`RUNS`] listings of the first page `q` answers.
fn fastest(s: &DbStore, q: &Query) -> (Duration, usize) {
    let mut best = Duration::MAX;
    let mut total = 0;
    for _ in 0..RUNS {
        let started = Instant::now();
        let result = s.query(q).expect("a query");
        for id in result.ids.iter().take(PAGE) {
            let item = s.item(id).expect("read");
            assert!(item.is_some());
            s.values(id).expect("values");
        }
        best = best.min(started.elapsed());
        total = result.ids.len();
    }
    (best, total)
}

#[test]
#[ignore = "a measurement, by hand: cargo test -p areyto-core --release --test page_speed -- --ignored --nocapture"]
fn a_page_of_a_hundred_of_twenty_thousand() {
    let mut s = DbStore::in_memory(Settings::default()).expect("a catalog");
    for c in 0..CONTAINERS {
        s.put_item(&item(&format!("c{c:03}"))).expect("a container");
    }
    for n in 0..ITEMS {
        let id = format!("c{:03}/i{n:05}", n % CONTAINERS);
        s.put_item(&Item {
            parent: Some(format!("c{:03}", n % CONTAINERS)),
            ..item(&id)
        })
        .expect("an item");
        let year = 1990 + i64::try_from(n % 30).expect("a year");
        s.write_layer(
            &id,
            ENRICHER,
            &facets(vec![
                text("genre", &format!("g{}", n % 10)),
                text("title", &format!("title {n}")),
                number("year", year),
            ]),
        )
        .expect("a layer");
    }
    let (all, total) = fastest(&s, &Query::default());
    let genre = Query {
        all: vec![Term::new("genre", op::EQ, "g3")],
        ..Query::default()
    };
    let (some, of_genre) = fastest(&s, &genre);
    println!(
        "page of {PAGE}: every item {:.1} ms ({total} answered), one genre {:.1} ms ({of_genre} answered); fastest of {RUNS}",
        all.as_secs_f64() * 1000.0,
        some.as_secs_f64() * 1000.0
    );
    assert_eq!(total, ITEMS + CONTAINERS);
}
