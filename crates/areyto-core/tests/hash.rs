//! Exact duplicates: the hash job fills each item's content hash, and items with the same bytes are reported together.

mod common;

use areyto_core::Store;
use areyto_core::jobs::Scheduler;
use areyto_core::profile::ComputeProfile;
use areyto_core::query::Query;
use common::index::*;
use common::store;

#[test]
fn identical_entries_are_duplicates() {
    let src = source(&[
        ("a.mock", "same bytes"),
        ("copy.mock", "same bytes"),
        ("b.mock", "other bytes"),
    ]);
    let providers = providers(&src);
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");

    let hash = |key: &str| {
        s.item(&id_of(&s, key))
            .expect("read")
            .expect("an item")
            .hash
    };
    let (a, copy, b) = (hash("a.mock"), hash("copy.mock"), hash("b.mock"));
    assert!(
        a.as_deref().is_some_and(|h| h.starts_with("sample256:")),
        "{a:?}"
    );
    assert_eq!(a, copy);
    assert_ne!(a, b);
    let mut same = vec![id_of(&s, "a.mock"), id_of(&s, "copy.mock")];
    same.sort();
    assert_eq!(s.duplicates(&Query::default()).expect("duplicates"), [same]);
}
