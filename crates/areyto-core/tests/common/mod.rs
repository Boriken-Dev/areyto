//! What every core test builds on: a store in memory, items of the mock type, and layers written as an enricher or a
//! person writes them.
#![allow(dead_code)]

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::{Timestamp, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_api::shape::{Shape, structure, temporality};
use areyto_api::time::TimeValue;
use areyto_core::{Item, Settings, SqliteStore, Store};

pub const ENRICHER: &str = "enricher:mock";
pub const PERSON: &str = "person:a";

pub fn store() -> SqliteStore {
    SqliteStore::in_memory(Settings::default()).expect("a store in memory")
}

/// An item of the mock content type.
pub fn item(id: &str) -> Item {
    Item::new(
        id,
        "mock",
        "mockstill",
        Shape::new(temporality::STATIC, structure::SINGLE),
    )
}

pub fn add(store: &mut SqliteStore, ids: &[&str]) {
    for id in ids {
        store.put_item(&item(id)).expect("the item is stored");
    }
}

pub fn text(facet: &str, value: &str) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value: Value::from(value),
        ..FacetValue::default()
    }
}

pub fn number(facet: &str, value: i64) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value: value.to_value().expect("a number"),
        ..FacetValue::default()
    }
}

pub fn facets(values: Vec<FacetValue>) -> Enrichment {
    Enrichment {
        facets: values,
        ..Enrichment::default()
    }
}

pub fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

pub fn time(reason: &str, start: &str, end: Option<&str>) -> TimeValue {
    TimeValue {
        start: at(start),
        end: end.map(at),
        reason: reason.to_string(),
        precision: names::precision::SECOND.to_string(),
        tz: None,
        source: String::new(),
    }
}

pub fn point(lat: f64, lon: f64) -> PlaceValue {
    PlaceValue {
        geometry: Geometry::point(lat, lon),
        reason: names::place_reason::TAKEN_AT.to_string(),
        via: "test".to_string(),
        ..PlaceValue::default()
    }
}
