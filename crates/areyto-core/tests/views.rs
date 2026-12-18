//! A result offers the views its items can fill: list and card always, the map only once something has a place.

mod common;

use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_core::Store;
use areyto_core::query::Query;
use areyto_core::views;
use common::*;

#[test]
fn the_map_is_offered_only_with_a_place() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    let offered = s.query(&Query::default()).expect("answers").views;
    assert_eq!(offered, [views::LIST, views::CARD]);

    let layer = Enrichment {
        places: vec![point(18.4655, -66.1057)],
        ..Enrichment::default()
    };
    s.write_layer("b", ENRICHER, &layer).expect("a place");
    let offered = s.query(&Query::default()).expect("answers").views;
    assert_eq!(offered, [views::LIST, views::CARD, views::MAP]);
}

#[test]
fn the_timeline_comes_with_a_time() {
    let mut s = store();
    add(&mut s, &["a"]);
    let layer = Enrichment {
        times: vec![time(
            names::time_reason::TAKEN,
            "2026-12-18T10:00:00Z",
            None,
        )],
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a time");
    assert!(
        s.query(&Query::default())
            .expect("answers")
            .views
            .contains(&views::TIMELINE.to_string())
    );
}
