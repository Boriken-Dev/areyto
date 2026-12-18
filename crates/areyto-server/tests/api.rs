//! The API over a generated library: items with their types, shapes and icons; settings refused
//! naming what is wrong; a key needed, and the right for what it asks.

mod support;

use serde_json::json;
use support::Lab;

#[test]
fn a_scanned_library_lists_its_items_with_types_shapes_and_icons() {
    let lab = Lab::with("list", &[("lab/one.pcap", &support::capture(true))]);
    let answer = lab.get("/api/v1/items");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    let capture = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|i| i["id"].as_str().is_some_and(|id| id.ends_with("one.pcap")))
        .unwrap_or_else(|| panic!("the capture in {body}"))
        .clone();
    assert_eq!(capture["content_type"], "pcap", "{capture}");
    assert_eq!(capture["item_kind"], "capture", "{capture}");
    assert!(capture["shape"].is_object(), "{capture}");
    assert!(capture["icon"].is_object(), "{capture}");
    let id = capture["id"].as_str().expect("an id");
    let one = lab.get(&format!("/api/v1/items/{}", support::item_ref(id)));
    assert_eq!(one.status, 200, "{}", one.text());
    assert_eq!(one.json()["item"]["id"], id);
}

#[test]
fn a_misspelled_settings_key_answers_400_naming_it() {
    let lab = Lab::empty("misspelled");
    let answer = lab.put(
        "/api/v1/sources/lab",
        &json!({ "provider": "areyto_source_fs", "settings": { "rooot": "/tmp" } }),
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert!(answer.text().contains("rooot"), "{}", answer.text());
    // Named against the provider's schema, with the keys it takes.
    assert!(answer.text().contains("; it takes "), "{}", answer.text());
    let answer = lab.put(
        "/api/v1/sources/lab",
        &json!({ "provider": "areyto_source_fss", "settings": { "root": "/tmp" } }),
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert!(
        answer.text().contains("areyto_source_fss"),
        "{}",
        answer.text()
    );
    let answer = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["nowhere"] }),
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert!(answer.text().contains("nowhere"), "{}", answer.text());
}

#[test]
fn every_route_needs_a_key_and_settings_need_manage() {
    let lab = Lab::empty("keys");
    assert_eq!(lab.get_as("/api/v1/items", None, &[]).status, 401);
    assert_eq!(
        lab.get_as("/api/v1/items", Some("ck_not-a-key"), &[])
            .status,
        401
    );
    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read"])
        .expect("a grant");
    assert_eq!(lab.get_as("/api/v1/items", Some(&guest), &[]).status, 200);
    let refused = lab.get_as("/api/v1/plugins", Some(&guest), &[]);
    assert_eq!(refused.status, 403);
    assert!(refused.text().contains("manage"), "{}", refused.text());
}

#[test]
fn plugins_lists_what_loaded() {
    let lab = Lab::empty("plugins");
    let answer = lab.get("/api/v1/plugins");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    assert_eq!(
        body["scan"]["loaded"].as_array().map(Vec::len),
        Some(19),
        "{body}"
    );
    assert!(
        body["providers"]
            .as_array()
            .expect("providers")
            .iter()
            .any(|p| p["id"] == "areyto_target_replay"),
        "{body}"
    );
}

#[test]
fn the_extcap_programs_two_routes_answer_as_it_reads_them() {
    let bytes = support::capture(true);
    let lab = Lab::with("extcap", &[("one.pcap", &bytes)]);
    let list = lab.get("/api/v1/items?q=kind%3Acapture");
    assert_eq!(list.status, 200, "{}", list.text());
    let items = list.json()["items"].as_array().expect("items").clone();
    assert_eq!(items.len(), 1, "{items:?}");
    let id = items[0]["id"].as_str().expect("an id");
    assert!(items[0]["title"].is_string() || items[0]["title"].is_null());
    let stream = lab.get(&format!("/api/v1/items/{}/stream", support::item_ref(id)));
    assert_eq!(stream.status, 200, "{}", stream.text());
    assert_eq!(stream.body, bytes);
}

#[test]
fn health_answers_without_a_key() {
    let lab = Lab::empty("health");
    let live = lab.get_as("/healthz", None, &[]);
    assert_eq!(live.status, 200, "{}", live.text());
    assert_eq!(live.json()["status"], "ok");
    let ready = lab.get_as("/readyz", None, &[]);
    assert_eq!(ready.status, 200, "{}", ready.text());
    let body = ready.json();
    assert_eq!(body["status"], "ready", "{body}");
    assert_eq!(body["node"], "local", "{body}");
    // Nothing about the catalog's contents.
    assert!(
        body.get("items").is_none() && body.get("libraries").is_none(),
        "{body}"
    );
}
