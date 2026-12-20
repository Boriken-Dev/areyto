//! The timeline: a histogram counts each item once per bucket, and an item spanning two buckets in both.

mod common;

use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_core::query::{Query, Term, op};
use areyto_core::times::unit;
use areyto_core::{SqlStore, Store};
use common::*;

fn catalog() -> SqlStore {
    let mut s = store();
    add(&mut s, &["nov", "dec1", "dec2", "span"]);
    let times = [
        (
            "nov",
            vec![time(
                names::time_reason::TAKEN,
                "2026-11-10T08:00:00Z",
                None,
            )],
        ),
        // Two times in one month: still one item there.
        (
            "dec1",
            vec![
                time(names::time_reason::TAKEN, "2026-12-01T00:00:00Z", None),
                time(names::time_reason::MODIFIED, "2026-12-20T00:00:00Z", None),
            ],
        ),
        (
            "dec2",
            vec![time(
                names::time_reason::TAKEN,
                "2026-12-31T23:59:59Z",
                None,
            )],
        ),
        // A capture on the wall clock from late December into January.
        (
            "span",
            vec![time(
                names::time_reason::CAPTURED,
                "2026-12-30T22:00:00Z",
                Some("2027-01-02T03:00:00Z"),
            )],
        ),
    ];
    for (id, times) in times {
        let layer = Enrichment {
            times,
            ..Enrichment::default()
        };
        s.write_layer(id, ENRICHER, &layer).expect("its times");
    }
    s
}

#[test]
fn a_monthly_histogram_counts_each_item_once_per_month() {
    let s = catalog();
    let buckets: Vec<(String, u64)> = s
        .histogram(&Query::default(), unit::MONTH, None)
        .expect("a histogram")
        .into_iter()
        .map(|b| (b.label, b.count))
        .collect();
    assert_eq!(
        buckets,
        [
            ("2026-11".to_string(), 1),
            ("2026-12".to_string(), 3),
            ("2027-01".to_string(), 1),
        ]
    );
}

#[test]
fn one_reason_only() {
    let s = catalog();
    let buckets = s
        .histogram(
            &Query::default(),
            unit::YEAR,
            Some(names::time_reason::CAPTURED),
        )
        .expect("a histogram");
    let labels: Vec<(&str, u64)> = buckets
        .iter()
        .map(|b| (b.label.as_str(), b.count))
        .collect();
    assert_eq!(labels, [("2026", 1), ("2027", 1)]);
}

#[test]
fn during_matches_a_span_that_overlaps() {
    let s = catalog();
    let ids = |facet: &str, value: &str| {
        s.query(&Query {
            all: vec![Term::new(facet, op::DURING, value)],
            ..Query::default()
        })
        .expect("answers")
        .ids
    };
    assert_eq!(ids("captured", "2027-01"), ["span"]);
    assert_eq!(ids("time", "2026-12"), ["dec1", "dec2", "span"]);
    assert_eq!(ids("taken", "2026-11-01..2026-12-01"), ["dec1", "nov"]);
    assert!(ids("taken", "2025").is_empty());
}

/// Instants are compared whole, seconds and nanoseconds: a nanosecond either side of a month's end falls in the month
/// it is in, before 1970 as after it, and the first and last years a catalog keeps are found.
#[test]
fn during_compares_instants_to_the_nanosecond() {
    let mut s = store();
    add(&mut s, &["last", "first", "old", "end"]);
    for (id, start) in [
        ("last", "2026-12-31T23:59:59.999999999Z"),
        ("first", "2027-01-01T00:00:00.000000001Z"),
        ("old", "1600-01-01T00:00:00.000000001Z"),
        ("end", "9999-12-31T23:59:59.999999999Z"),
    ] {
        let layer = Enrichment {
            times: vec![time(names::time_reason::TAKEN, start, None)],
            ..Enrichment::default()
        };
        s.write_layer(id, ENRICHER, &layer).expect("its time");
    }
    let ids = |value: &str| {
        s.query(&Query {
            all: vec![Term::new("taken", op::DURING, value)],
            ..Query::default()
        })
        .expect("answers")
        .ids
    };
    assert_eq!(ids("2026-12"), ["last"]);
    assert_eq!(ids("2027-01"), ["first"]);
    assert_eq!(ids("2026-12-31..2027-01-01"), ["first", "last"]);
    assert_eq!(ids("1600"), ["old"]);
    assert!(ids("1599").is_empty());
    assert_eq!(ids("9999-12-31"), ["end"]);
    assert_eq!(ids("9999"), ["end"]);
}

#[test]
fn more_buckets_than_the_setting_are_refused() {
    let mut s = store_with(areyto_core::Settings {
        max_buckets: 2,
        ..areyto_core::Settings::default()
    });
    add(&mut s, &["long"]);
    let layer = Enrichment {
        times: vec![time(
            names::time_reason::RECORDED,
            "2026-01-01T00:00:00Z",
            Some("2026-06-01T00:00:00Z"),
        )],
        ..Enrichment::default()
    };
    s.write_layer("long", ENRICHER, &layer).expect("its time");
    assert!(s.histogram(&Query::default(), unit::MONTH, None).is_err());
    assert_eq!(
        s.histogram(&Query::default(), unit::YEAR, None)
            .expect("one bucket")
            .len(),
        1
    );
}
