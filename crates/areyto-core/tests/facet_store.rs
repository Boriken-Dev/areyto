//! Facet values are stored in layers by source: a rerun replaces only its own layer, a person's rejection hides a
//! value whoever wrote it, and two types that mean different things by one facet id are both kept.

mod common;

use areyto_api::facets::FacetDef;
use areyto_api::names;
use areyto_core::Store;
use common::*;

fn texts(store: &areyto_core::SqlStore, item: &str, facet: &str) -> Vec<String> {
    let mut found: Vec<String> = store
        .values(item)
        .expect("values")
        .into_iter()
        .filter(|v| v.facet == facet)
        .map(|v| <&str>::try_from(&v.value).map_or_else(|_| v.value.to_string(), str::to_string))
        .collect();
    found.sort();
    found
}

#[test]
fn layers_from_an_enricher_and_a_person_live_side_by_side() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.write_layer(
        "a",
        ENRICHER,
        &facets(vec![text("labels", "cat"), text("labels", "mat")]),
    )
    .expect("the enricher's layer");
    s.write_layer("a", PERSON, &facets(vec![text("labels", "home")]))
        .expect("the person's layer");
    assert_eq!(texts(&s, "a", "labels"), ["cat", "home", "mat"]);
    let sources: Vec<String> = s
        .values("a")
        .expect("values")
        .into_iter()
        .map(|v| v.source)
        .collect();
    assert!(
        sources.contains(&ENRICHER.to_string()) && sources.contains(&PERSON.to_string()),
        "{sources:?}"
    );
}

#[test]
fn a_rerun_replaces_only_its_own_values() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.write_layer("a", ENRICHER, &facets(vec![text("labels", "cat")]))
        .expect("first run");
    s.write_layer("a", PERSON, &facets(vec![text("labels", "home")]))
        .expect("the person");
    s.write_layer("a", ENRICHER, &facets(vec![text("labels", "dog")]))
        .expect("rerun");
    assert_eq!(texts(&s, "a", "labels"), ["dog", "home"]);
}

#[test]
fn a_persons_rejection_hides_the_enrichers_value_and_survives_a_rerun() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.write_layer(
        "a",
        ENRICHER,
        &facets(vec![text("labels", "cat"), text("labels", "mat")]),
    )
    .expect("the enricher's layer");
    s.reject("a", "labels", "cat", PERSON)
        .expect("the rejection");
    assert_eq!(texts(&s, "a", "labels"), ["mat"]);
    s.write_layer(
        "a",
        ENRICHER,
        &facets(vec![text("labels", "cat"), text("labels", "mat")]),
    )
    .expect("a rerun");
    assert_eq!(texts(&s, "a", "labels"), ["mat"]);
}

fn def(id: &str, value: &str) -> FacetDef {
    FacetDef {
        id: id.to_string(),
        title: id.to_string(),
        value: value.to_string(),
        ..FacetDef::default()
    }
}

#[test]
fn a_second_meaning_of_a_facet_id_is_filed_under_its_type() {
    let mut s = store();
    let first = s
        .declare_facets("mock", &[def("genre", names::value::TERM)])
        .expect("declared");
    assert!(first.is_empty(), "{first:?}");
    let same = s
        .declare_facets("other", &[def("genre", names::value::TERM)])
        .expect("declared");
    assert!(same.is_empty(), "the same meaning is shared: {same:?}");
    let notices = s
        .declare_facets("third", &[def("genre", names::value::NUMBER)])
        .expect("declared");
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].text.contains("third.genre"), "{notices:?}");
    assert_eq!(
        s.facet_def("genre").expect("read").map(|d| d.value),
        Some(names::value::TERM.to_string())
    );
    assert_eq!(
        s.facet_def("third.genre").expect("read").map(|d| d.value),
        Some(names::value::NUMBER.to_string())
    );
}

#[test]
fn the_bundled_sqlite_has_full_text_search_and_the_rtree() {
    let s = areyto_core::SqliteStore::in_memory(areyto_core::Settings::default()).expect("a store");
    let options = s.compile_options().expect("compile options");
    for needed in ["ENABLE_FTS5", "ENABLE_RTREE"] {
        assert!(
            options.iter().any(|o| o == needed),
            "{needed} missing from {options:?}"
        );
    }
}
