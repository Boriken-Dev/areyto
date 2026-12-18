//! Places: `within` answers exactly the items inside a box, and the map's clusters count every place once.

mod common;

use areyto_api::kinds::enricher::Enrichment;
use areyto_core::query::{Query, Term, op};
use areyto_core::{SqliteStore, Store};
use common::*;

const POINTS: usize = 1_000;

/// Points spread over the globe by a fixed generator, so every run sees the same ones.
fn points() -> Vec<(f64, f64)> {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..POINTS)
        .map(|_| (next() * 170.0 - 85.0, next() * 360.0 - 180.0))
        .collect()
}

fn catalog() -> (SqliteStore, Vec<(f64, f64)>) {
    let mut s = store();
    let points = points();
    for (i, (lat, lon)) in points.iter().enumerate() {
        let id = format!("p{i:04}");
        s.put_item(&item(&id)).expect("an item");
        let layer = Enrichment {
            places: vec![point(*lat, *lon)],
            ..Enrichment::default()
        };
        s.write_layer(&id, ENRICHER, &layer).expect("its place");
    }
    (s, points)
}

#[test]
fn within_answers_exactly_the_points_inside() {
    let (s, points) = catalog();
    let (west, south, east, north) = (-30.0, -20.0, 60.0, 40.0);
    let mut expected: Vec<String> = points
        .iter()
        .enumerate()
        .filter(|(_, (lat, lon))| (south..=north).contains(lat) && (west..=east).contains(lon))
        .map(|(i, _)| format!("p{i:04}"))
        .collect();
    expected.sort();
    assert!(
        expected.len() > 50,
        "the box holds a fair sample: {}",
        expected.len()
    );
    let q = Query {
        all: vec![Term::new(
            "place",
            op::WITHIN,
            &format!("{west},{south},{east},{north}"),
        )],
        ..Query::default()
    };
    assert_eq!(s.query(&q).expect("answers").ids, expected);
}

#[test]
fn clusters_at_zoom_three_count_every_point_once() {
    let (s, _) = catalog();
    let clusters = s.clusters(&Query::default(), 3).expect("clusters");
    assert!(clusters.len() > 1, "more than one cell");
    assert!(clusters.len() <= 64, "at most 8 by 8 cells");
    assert_eq!(clusters.iter().map(|c| c.count).sum::<u64>(), POINTS as u64);
}

#[test]
fn a_zoom_past_the_setting_is_refused() {
    let s = store();
    assert!(
        s.clusters(
            &Query::default(),
            areyto_core::Settings::default().max_zoom + 1
        )
        .is_err()
    );
}

#[test]
fn a_place_with_no_position_is_refused() {
    let mut s = store();
    add(&mut s, &["a"]);
    let mut nowhere = point(0.0, 0.0);
    nowhere.geometry.point = None;
    let layer = Enrichment {
        places: vec![nowhere],
        ..Enrichment::default()
    };
    assert!(s.write_layer("a", ENRICHER, &layer).is_err());
}
