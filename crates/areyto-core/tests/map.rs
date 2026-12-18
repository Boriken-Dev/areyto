//! The map and timeline over photos and captures: clusters count each item once per cell, `source`-`destination`
//! pairs become lines weighted by bytes, the timeline counts photos by `taken` and captures by `captured`, and an
//! offline geocoder names the places an enricher writes.

extern crate alloc;

mod common;

use alloc::sync::Arc;

use areyto_api::Geocoder;
use areyto_api::facets::Relation;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::kinds::geocoder::GeocoderInfo;
use areyto_api::names::{self, place_reason, time_reason};
use areyto_api::place::{BBox, Geometry, PlaceName, PlaceValue, Point};
use areyto_api::testing::mocks::MockGeocoder;
use areyto_core::jobs::Scheduler;
use areyto_core::places::{Line, cell};
use areyto_core::profile::ComputeProfile;
use areyto_core::query::{Query, Term, op};
use areyto_core::times::unit;
use areyto_core::{SqliteStore, Store, geocode};
use common::*;

const SAN_JUAN: (f64, f64) = (18.4655, -66.1057);
const CHENEY: (f64, f64) = (37.75, -97.82);
const BRISBANE: (f64, f64) = (-27.4767, 153.017);
const GEOIP: &str = "enricher:geoip";
const DISSECT: &str = "enricher:pcap-dissect";

fn host_place(reason: &str, ip: &str, (lat, lon): (f64, f64)) -> PlaceValue {
    PlaceValue {
        geometry: Geometry::point(lat, lon),
        reason: reason.to_string(),
        via: "geoip:dbip-lite@2026-12".to_string(),
        entity: Some(ip.to_string()),
        ..PlaceValue::default()
    }
}

fn talked(from: &str, to: &str, bytes: u64) -> Relation {
    let mut facts = Map::new();
    facts.set("bytes", bytes);
    Relation {
        from: from.to_string(),
        to: to.to_string(),
        kind: names::relation::TALKED_TO.to_string(),
        weight: Some(bytes as f64),
        facets: facts,
        anchor: None,
    }
}

/// A capture from Brisbane to Cheney, with a private client beside it, as the dissector and GeoIP write it.
fn capture(s: &mut SqliteStore, id: &str, bytes: u64, at: &str, tag: &str) {
    let dissected = Enrichment {
        facets: vec![text("tag", tag)],
        relations: vec![
            talked("1.0.0.5", "8.8.8.8", bytes),
            talked("10.0.0.2", "8.8.8.8", 900),
        ],
        times: vec![time(time_reason::CAPTURED, at, None)],
        ..Enrichment::default()
    };
    s.write_layer(id, DISSECT, &dissected)
        .expect("the dissection");
    let located = Enrichment {
        places: vec![
            host_place(place_reason::HOST, "1.0.0.5", BRISBANE),
            host_place(place_reason::HOST, "8.8.8.8", CHENEY),
            host_place(place_reason::SOURCE, "1.0.0.5", BRISBANE),
            host_place(place_reason::DESTINATION, "8.8.8.8", CHENEY),
        ],
        ..Enrichment::default()
    };
    s.write_layer(id, GEOIP, &located).expect("the places");
}

fn catalog() -> SqliteStore {
    let mut s = store();
    add(&mut s, &["photo", "cap1", "cap2", "note"]);
    let photo = Enrichment {
        facets: vec![text("tag", "photo")],
        places: vec![point(SAN_JUAN.0, SAN_JUAN.1)],
        times: vec![time(time_reason::TAKEN, "2026-12-01T10:00:00Z", None)],
        ..Enrichment::default()
    };
    s.write_layer("photo", ENRICHER, &photo).expect("the photo");
    capture(&mut s, "cap1", 1500, "2026-11-20T08:00:00Z", "first");
    capture(&mut s, "cap2", 500, "2026-12-15T08:00:00Z", "second");
    s
}

/// The catalog and a third capture the dissector saw but GeoIP did not: its hosts are placed only by the others.
fn with_unplaced() -> SqliteStore {
    let mut s = catalog();
    add(&mut s, &["cap3"]);
    let dissected = Enrichment {
        facets: vec![text("tag", "third")],
        relations: vec![talked("1.0.0.5", "8.8.8.8", 700)],
        ..Enrichment::default()
    };
    s.write_layer("cap3", DISSECT, &dissected)
        .expect("the dissection");
    s
}

/// The cell at `zoom` a point falls in.
fn cell_of((lat, lon): (f64, f64), zoom: u8) -> (u32, u32) {
    let (w, h) = cell(zoom);
    (((lon + 180.0) / w) as u32, ((lat + 90.0) / h) as u32)
}

#[test]
fn one_query_clusters_photos_and_captures_each_item_once_per_cell() {
    let s = catalog();
    let clusters = s.clusters(&Query::default(), 3).expect("clusters");
    let count = |at: (f64, f64)| {
        let (x, y) = cell_of(at, 3);
        clusters
            .iter()
            .find(|c| (c.x, c.y) == (x, y))
            .map_or(0, |c| c.count)
    };
    assert_eq!(count(SAN_JUAN), 1, "the photo");
    assert_eq!(
        count(CHENEY),
        2,
        "two captures, each once for its host and destination places"
    );
    assert_eq!(count(BRISBANE), 2);
    assert_eq!(clusters.len(), 3, "{clusters:?}");
}

#[test]
fn source_destination_pairs_are_lines_weighted_by_bytes() {
    let s = catalog();
    let lines = s.lines(&Query::default()).expect("lines");
    assert_eq!(
        lines,
        [Line {
            from: "1.0.0.5".to_string(),
            to: "8.8.8.8".to_string(),
            from_point: Point {
                lat: BRISBANE.0,
                lon: BRISBANE.1,
                alt: None
            },
            to_point: Point {
                lat: CHENEY.0,
                lon: CHENEY.1,
                alt: None
            },
            bytes: 2000,
            items: 2,
        }],
        "10.0.0.2 has no place, so no line"
    );
}

#[test]
fn lines_follow_the_query() {
    let s = catalog();
    let second = Query {
        all: vec![Term::new("tag", op::EQ, "second")],
        ..Query::default()
    };
    let lines = s.lines(&second).expect("lines");
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].bytes, lines[0].items), (500, 1));
    let photos = Query {
        all: vec![Term::new("tag", op::EQ, "photo")],
        ..Query::default()
    };
    assert!(s.lines(&photos).expect("lines").is_empty());
    let s = with_unplaced();
    let third = Query {
        all: vec![Term::new("tag", op::EQ, "third")],
        ..Query::default()
    };
    assert!(
        s.lines(&third).expect("lines").is_empty(),
        "places come from the query's items only"
    );
    let everything = s.lines(&Query::default()).expect("lines");
    assert_eq!((everything[0].bytes, everything[0].items), (2700, 3));
}

#[test]
fn the_timeline_counts_photos_by_taken_and_captures_by_captured() {
    let s = catalog();
    let months = |reason: Option<&str>| -> Vec<(String, u64)> {
        s.histogram(&Query::default(), unit::MONTH, reason)
            .expect("a histogram")
            .into_iter()
            .map(|b| (b.label, b.count))
            .collect()
    };
    assert_eq!(
        months(None),
        [("2026-11".to_string(), 1), ("2026-12".to_string(), 2)]
    );
    assert_eq!(
        months(Some(time_reason::TAKEN)),
        [("2026-12".to_string(), 1)]
    );
    assert_eq!(
        months(Some(time_reason::CAPTURED)),
        [("2026-11".to_string(), 1), ("2026-12".to_string(), 1)]
    );
}

#[test]
fn places_are_named_by_the_geocoder_unless_already_named() {
    let mut places = vec![
        point(SAN_JUAN.0, SAN_JUAN.1),
        PlaceValue {
            name: Some(PlaceName {
                label: Some("Home".to_string()),
                ..PlaceName::default()
            }),
            ..point(0.5, 0.5)
        },
        PlaceValue {
            geometry: Geometry {
                kind: names::geometry::REGION.to_string(),
                bbox: Some(BBox {
                    west: -66.2,
                    south: 18.4,
                    east: -66.0,
                    north: 18.6,
                }),
                ..Geometry::default()
            },
            ..point(0.0, 0.0)
        },
    ];
    let named = geocode::name_places(&MockGeocoder, &mut places).expect("named");
    assert_eq!(named, 2);
    assert_eq!(
        places[2].name.as_ref().and_then(|n| n.label.as_deref()),
        Some("18.50, -66.10"),
        "a box is named by its middle"
    );
    assert_eq!(
        places[0].name.as_ref().and_then(|n| n.label.as_deref()),
        Some("18.47, -66.11")
    );
    assert_eq!(
        places[1].name.as_ref().and_then(|n| n.label.as_deref()),
        Some("Home"),
        "a name already there stays"
    );
}

/// A geocoder that knows only the northern hemisphere.
struct North;

impl Geocoder for North {
    fn describe(&self) -> Result<GeocoderInfo, ProviderError> {
        MockGeocoder.describe()
    }

    fn reverse(&self, points: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError> {
        let named = MockGeocoder.reverse(points.clone())?;
        Ok(points
            .iter()
            .zip(named)
            .map(|(p, n)| if p.lat > 0.0 { n } else { PlaceName::default() })
            .collect())
    }
}

#[test]
fn a_place_the_geocoder_cannot_name_stays_unnamed() {
    let mut places = vec![point(SAN_JUAN.0, SAN_JUAN.1), point(BRISBANE.0, BRISBANE.1)];
    assert_eq!(geocode::name_places(&North, &mut places).expect("named"), 1);
    assert!(places[0].name.is_some());
    assert_eq!(places[1].name, None, "not an empty name");
}

/// A geocoder that would send coordinates away, and fails if asked.
struct Online;

impl Geocoder for Online {
    fn describe(&self) -> Result<GeocoderInfo, ProviderError> {
        Ok(GeocoderInfo {
            id: "online".to_string(),
            title: "Online".to_string(),
            sends_coordinates: true,
            ..GeocoderInfo::default()
        })
    }

    fn reverse(&self, _: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError> {
        panic!("an online geocoder was asked without consent")
    }
}

fn enriched_places(geocoder: Arc<dyn Geocoder>) -> Vec<PlaceValue> {
    let mut enricher = index::TestEnricher::new("pins");
    enricher.places = vec![point(SAN_JUAN.0, SAN_JUAN.1)];
    let src = index::source(&[("a.mock", "red fox")]);
    let mut providers = index::providers(&src);
    providers
        .add_enricher(Arc::new(enricher))
        .expect("an enricher");
    providers.add_geocoder(geocoder).expect("a geocoder");
    let mut s = store();
    let report = index::run_scan(&mut s, &providers, &index::library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    s.places(&index::id_of(&s, "a.mock")).expect("its places")
}

#[test]
fn an_enricher_s_places_are_named_as_they_are_written() {
    let places = enriched_places(Arc::new(MockGeocoder));
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!(
        places[0].name.as_ref().and_then(|n| n.label.as_deref()),
        Some("18.47, -66.11")
    );
}

#[test]
fn a_geocoder_that_sends_coordinates_is_not_asked_on_its_own() {
    let places = enriched_places(Arc::new(Online));
    assert_eq!(places.len(), 1);
    assert_eq!(places[0].name, None);
}

#[test]
fn a_photo_s_place_from_its_metadata_reaches_the_map_named() {
    let mut sidecar = index::Scored::sidecar(90);
    sidecar.places = vec![point(SAN_JUAN.0, SAN_JUAN.1)];
    let src = index::source(&[("a.mock", "body"), ("a.mock.meta", "title=Old San Juan\n")]);
    let mut providers = index::providers(&src);
    providers
        .add_metadata(Arc::new(sidecar))
        .expect("the sidecar");
    providers
        .add_geocoder(Arc::new(MockGeocoder))
        .expect("a geocoder");
    let mut s = store();
    index::run_scan(&mut s, &providers, &index::library());
    let places = s.places(&index::id_of(&s, "a.mock")).expect("its places");
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!(places[0].reason, place_reason::TAKEN_AT);
    assert_eq!(
        places[0].name.as_ref().and_then(|n| n.label.as_deref()),
        Some("18.47, -66.11")
    );
    let clusters = s.clusters(&Query::default(), 0).expect("clusters");
    assert_eq!(clusters.iter().map(|c| c.count).sum::<u64>(), 1);
}
