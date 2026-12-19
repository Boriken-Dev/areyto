//! Settings records: libraries, sources' settings and profiles kept in the catalog, one per family and id.

mod common;

use areyto_api::guatiao::{Map, Value};
use areyto_core::Store;

fn value(root: &str) -> Value {
    let mut map = Map::new();
    map.set("root", root);
    map.into()
}

#[test]
fn a_setting_is_kept_replaced_listed_by_family_and_removed() {
    let mut store = common::store();
    assert_eq!(store.setting("source", "media").expect("read"), None);
    store
        .put_setting("source", "media", &value("/a"))
        .expect("put");
    store
        .put_setting("source", "captures", &value("/c"))
        .expect("put");
    store
        .put_setting("library", "media", &value("/l"))
        .expect("put");
    store
        .put_setting("source", "media", &value("/b"))
        .expect("replace");
    assert_eq!(
        store.setting("source", "media").expect("read"),
        Some(value("/b"))
    );
    let ids: Vec<String> = store
        .settings("source")
        .expect("list")
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, ["captures", "media"]);
    assert!(store.remove_setting("source", "media").expect("remove"));
    assert!(!store.remove_setting("source", "media").expect("again"));
    assert_eq!(store.settings("source").expect("list").len(), 1);
    assert_eq!(
        store.setting("library", "media").expect("read"),
        Some(value("/l"))
    );
}

#[test]
fn settings_survive_reopening_the_catalog() {
    let db = common::TempDb::new("settings");
    {
        let mut store = db.open();
        store
            .put_setting("library", "lab", &value("/lab"))
            .expect("put");
    }
    let store = db.open();
    assert_eq!(
        store.setting("library", "lab").expect("read"),
        Some(value("/lab"))
    );
}

#[test]
fn a_setting_added_only_when_absent_keeps_the_first() {
    let db = common::TempDb::new("settings-added");
    let mut one = db.open();
    let mut two = db.open();
    assert!(
        one.add_setting("secret", "tickets", &value("/first"))
            .expect("added")
    );
    assert!(
        !two.add_setting("secret", "tickets", &value("/second"))
            .expect("refused")
    );
    assert_eq!(
        two.setting("secret", "tickets").expect("read"),
        Some(value("/first"))
    );
}
