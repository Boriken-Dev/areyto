//! Scanning: entries become items of the type that recognises them best, grouped into containers, each with its
//! item kind's shape; an unchanged entry is never recognised twice.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::Ordering;

use areyto_api::kinds::source::Source;
use areyto_api::shape::{direction, structure};
use areyto_core::Store;
use common::index::*;
use common::store;

const FILES: [(&str, &str); 3] = [
    ("a.mock", "#title A\nbody"),
    ("b.txt", "not mine"),
    ("show/s01e01.mock", "#title Pilot"),
];

#[test]
fn two_items_one_container_and_one_unrecognised() {
    let src = source(&FILES);
    let providers = providers(&src);
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.new.len(), 2, "{report:?}");
    assert_eq!(report.containers.len(), 1, "{report:?}");
    assert_eq!(report.unrecognised, 1, "{report:?}");

    let container = s
        .item(&report.containers[0])
        .expect("read")
        .expect("the container");
    assert_eq!(container.shape.structure, structure::CONTAINER);
    assert_eq!(container.item_kind, "mockset");
    assert_eq!(container.title.as_deref(), Some("show"));
    let episode = s
        .item(&id_of(&s, "show/s01e01.mock"))
        .expect("read")
        .expect("the episode");
    assert_eq!(episode.parent.as_deref(), Some(container.id.as_str()));
    assert_eq!(episode.positions.len(), 1);
}

#[test]
fn an_unchanged_rescan_recognises_nothing() {
    let src = source(&FILES);
    let mut providers = areyto_core::registry::Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let counted = TestType::new("mock");
    let calls = counted.calls.clone();
    providers
        .add_content_type(Arc::new(counted), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let first = calls.load(Ordering::SeqCst);
    assert!(first >= 2, "the first scan recognises: {first}");
    let again = run_scan(&mut s, &providers, &library());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        first,
        "a second scan recognised again"
    );
    assert_eq!(again.unchanged, 3, "{again:?}");
    assert!(
        again.new.is_empty() && again.changed.is_empty(),
        "{again:?}"
    );
}

#[test]
fn a_changed_entry_keeps_its_item_and_a_removed_one_is_gone() {
    let src = source(&FILES);
    let providers = providers(&src);
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let a = id_of(&s, "a.mock");
    src.write("a.mock", b"#title A again").expect("a change");
    src.remove("show/s01e01.mock").expect("a removal");
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.changed, core::slice::from_ref(&a), "{report:?}");
    assert_eq!(report.gone, 1, "{report:?}");
    assert!(s.item(&a).expect("read").is_some());
    let gone = s
        .entries(SOURCE)
        .expect("entries")
        .into_iter()
        .find(|e| e.key == "show/s01e01.mock");
    assert!(
        gone.is_some_and(|e| e.gone.is_some()),
        "a gone entry is kept, marked"
    );
}

#[test]
fn equal_confidence_is_a_notice_naming_both() {
    let src = source(&FILES);
    let mut providers = providers(&src);
    providers
        .add_content_type(Arc::new(TestType::new("other")), 0)
        .expect("a rival");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let tie = report
        .notices
        .iter()
        .find(|n| n.text.contains("other") && n.text.contains("mock"));
    assert!(tie.is_some(), "{:?}", report.notices);
    // The registry's order decides: priority, then the type's id.
    assert_eq!(
        s.item(&id_of(&s, "a.mock"))
            .expect("read")
            .expect("a")
            .content_type,
        "mock"
    );
}

#[test]
fn a_higher_priority_wins_a_tie() {
    let src = source(&FILES);
    let mut providers = providers(&src);
    providers
        .add_content_type(Arc::new(TestType::new("other")), 5)
        .expect("a preferred rival");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    assert_eq!(
        s.item(&id_of(&s, "a.mock"))
            .expect("read")
            .expect("a")
            .content_type,
        "other"
    );
}

#[test]
fn every_item_has_its_kinds_shape_and_a_recognition_may_refine_it() {
    let src = source(&[("still.mock", "x"), ("book.mock", "x"), ("clip.mock", "x")]);
    let mut providers = areyto_core::registry::Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let mut ltr = TestType::new("mock");
    ltr.ltr_books = true;
    providers
        .add_content_type(Arc::new(ltr), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let kinds = &providers.content_types[0].info.item_kinds;
    for (key, kind) in [("still.mock", "mockstill"), ("clip.mock", "mockclip")] {
        let item = s.item(&id_of(&s, key)).expect("read").expect("an item");
        let declared = kinds.iter().find(|k| k.id == kind).expect("declared");
        assert_eq!(item.shape, declared.shape, "{key}");
    }
    let book = s
        .item(&id_of(&s, "book.mock"))
        .expect("read")
        .expect("the book");
    let sequence = book.shape.sequence.expect("a sequence");
    assert_eq!(
        sequence.direction,
        direction::LTR,
        "the recognition's override wins over the kind's rtl"
    );
}
