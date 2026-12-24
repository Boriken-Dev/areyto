//! How long `GET /api/v1/items?limit=100` takes, and how many bytes it answers, over a catalog of 20,000 films with
//! their chapters and tracks, each with a person's state. A measurement, run by hand on each build to compare: it
//! prints the fastest of several runs and checks nothing about time. The store's query alone (every id matched and
//! its facet counts) is timed apart, so what is left is reading the page's entries and writing the answer.

mod support;

use core::time::Duration;
use std::time::Instant;

use areyto_api::facets::{FacetValue, Selector};
use areyto_api::guatiao::{Map, ToValue as _, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::shape::{self, Shape, StreamShape, TocEntry, Track};
use areyto_core::model::SourceRef;
use areyto_core::query::Query;
use areyto_core::state::UserState;
use areyto_core::{Item, Store as _};
use support::Lab;

const ITEMS: usize = 20_000;
const RUNS: usize = 7;

fn film(n: usize) -> Item {
    let track = |kind: &str, codec: &str| Track {
        kind: kind.to_string(),
        codec: Some(codec.to_string()),
        detail: {
            let mut detail = Map::new();
            detail.set("language", "eng");
            detail
        },
        ..Track::default()
    };
    let toc = (0..24u64)
        .map(|c| TocEntry {
            label: format!("Chapter {c}"),
            selector: Some(Selector::time(c * 300_000, Some((c + 1) * 300_000))),
            ..TocEntry::default()
        })
        .collect();
    Item {
        title: Some(format!("Film {n}")),
        library: Some("films".to_string()),
        source: Some(SourceRef {
            source: "media".to_string(),
            key: format!("films/Film {n} (2001)/Film {n} (2001).mkv"),
            stamp: format!("{}:1700000000", 4_000_000_000u64 + n as u64),
        }),
        format: Some("video/x-matroska".to_string()),
        ..Item::new(
            &format!("films:media:{n:05}"),
            "video",
            "movie",
            Shape {
                stream: Some(StreamShape {
                    tracks: vec![
                        track(shape::track::VIDEO, "h264"),
                        track(shape::track::AUDIO, "ac3"),
                        track(shape::track::AUDIO, "aac"),
                        track(shape::track::SUBTITLE, "subrip"),
                    ],
                    clock: shape::clock::MEDIA.to_string(),
                    duration_ms: Some(7_200_000),
                    ..StreamShape::default()
                }),
                toc,
                ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
            },
        )
    }
}

fn value(facet: &str, value: Value) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value,
        ..FacetValue::default()
    }
}

#[test]
#[ignore = "a measurement, by hand: cargo test -p areyto-server --release --test page_speed -- --ignored --nocapture"]
fn a_page_of_a_hundred_of_twenty_thousand_films() {
    let lab = Lab::empty("page-speed");
    let admin = lab
        .node
        .access
        .by_key(&lab.admin)
        .expect("people")
        .expect("the admin");
    let person = format!("person:{}", admin.person);
    {
        let mut store = lab.node.store();
        for n in 0..ITEMS {
            let item = film(n);
            store.put_item(&item).expect("an item");
            let year = 1990 + i64::try_from(n % 30).expect("a year");
            let values = Enrichment {
                facets: vec![
                    value("genre", Value::from(format!("g{}", n % 10).as_str())),
                    value("title", Value::from(format!("Film {n}").as_str())),
                    value("year", year.to_value().expect("a year")),
                ],
                ..Enrichment::default()
            };
            store
                .write_layer(&item.id, "enricher:speed", &values)
                .expect("a layer");
            if n % 7 == 0 {
                store
                    .put_user_state(&UserState {
                        person: person.clone(),
                        item: item.id.clone(),
                        position_ms: Some(60_000),
                        ..UserState::default()
                    })
                    .expect("a state");
            }
        }
    }
    let mut best = Duration::MAX;
    for _ in 0..RUNS {
        let store = lab.node.store();
        let started = Instant::now();
        let found = store.query(&Query::default()).expect("a query");
        best = best.min(started.elapsed());
        assert_eq!(found.ids.len(), ITEMS);
    }
    println!(
        "the store's query alone: {:.1} ms; fastest of {RUNS}",
        best.as_secs_f64() * 1000.0
    );
    for path in [
        "/api/v1/items?limit=100",
        "/api/v1/items?limit=100&full=true",
        "/api/v1/items?limit=24&q=genre:g3",
    ] {
        let mut best = Duration::MAX;
        let mut bytes = 0;
        let mut packed = 0;
        for _ in 0..RUNS {
            let started = Instant::now();
            let answer = lab.get(path);
            let took = started.elapsed();
            if answer.status != 200 {
                break;
            }
            best = best.min(took);
            bytes = answer.body.len();
            let gzip = lab.get_as(path, Some(&lab.admin), &[("Accept-Encoding", "gzip")]);
            packed = gzip.body.len();
        }
        if best == Duration::MAX {
            println!("{path}: not answered");
            continue;
        }
        println!(
            "{path}: {:.1} ms, {bytes} bytes, {packed} on the wire with gzip; fastest of {RUNS}",
            best.as_secs_f64() * 1000.0
        );
    }
}
