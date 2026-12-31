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
fn a_full_scan_reads_every_entry_again_and_the_next_reads_none() {
    let lab = Lab::with(
        "full-scan",
        &[
            ("lab/one.pcap", &support::capture(true)),
            ("lab/two.pcap", &support::capture(false)),
        ],
    );
    let path = "/api/v1/libraries/lab/scans";
    let json = [("Content-Type", "application/json")];
    let count = |report: &serde_json::Value, key: &str| {
        report[key].as_array().map_or_else(
            || report[key].as_u64().expect("a count"),
            |a| a.len() as u64,
        )
    };
    // No body is a scan with the defaults: nothing changed, so nothing is read.
    let plain = lab.scan_posting(&[], b"");
    assert_eq!(count(&plain, "unchanged"), 2, "{plain}");
    assert_eq!(count(&plain, "changed"), 0, "{plain}");

    let full = lab.scan_posting(&json, br#"{"full": true}"#);
    assert_eq!(count(&full, "unchanged"), 0, "{full}");
    // The conversations of a capture are its parts, and count with it.
    let changed = full["changed"].as_array().expect("the changed items");
    for capture in ["lab:lab:lab/one.pcap", "lab:lab:lab/two.pcap"] {
        assert!(
            changed.contains(&json!(support::item_ref(capture))),
            "{full}"
        );
    }
    assert_eq!(changed.len(), 5, "{full}");

    let after = lab.scan();
    assert_eq!(count(&after, "unchanged"), 2, "{after}");
    assert_eq!(count(&after, "changed"), 0, "{after}");

    let misspelled = lab.send_bytes("POST", path, &json, br#"{"ful": true}"#);
    assert_eq!(misspelled.status, 400, "{}", misspelled.text());
    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read"])
        .expect("a grant");
    let refused = lab.send_as("POST", path, &guest, &json!({ "full": true }));
    assert_eq!(refused.status, 403, "{}", refused.text());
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
fn keys_are_rotated_and_removed_through_the_api_with_manage() {
    let lab = Lab::empty("key-routes");
    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    let other = lab.node.access.add_key("other", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read"])
        .expect("a grant");
    let opens = |key: &str| lab.get_as("/api/v1/items", Some(key), &[]).status;

    let refused = lab.send_as("POST", "/api/v1/keys/other/rotate", &guest, &json!({}));
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(refused.text().contains("manage"), "{}", refused.text());
    let refused = lab.delete_as("/api/v1/accounts/other", Some(&guest));
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(lab.delete_as("/api/v1/accounts/other", None).status, 401);
    assert_eq!(opens(&other), 200, "a refused request changes nothing");

    let rotated = lab.post("/api/v1/keys/other/rotate", &json!({}));
    assert_eq!(rotated.status, 200, "{}", rotated.text());
    assert_eq!(rotated.header("cache-control"), Some("no-store"));
    let new = rotated.json()["key"].as_str().expect("the key").to_owned();
    assert!(new.starts_with("ck_") && new != other, "a new key");
    assert_eq!(opens(&other), 401, "the key it replaced");
    assert_eq!(opens(&new), 200, "the new key, its groups kept");

    // Answered in the format asked for, like every route.
    let yaml = lab.send_bytes(
        "POST",
        "/api/v1/keys/other/rotate",
        &[("Accept", "application/yaml")],
        b"",
    );
    assert_eq!(yaml.status, 200, "{}", yaml.text());
    assert_eq!(yaml.header("content-type"), Some("application/yaml"));
    let text = yaml.text();
    let newer = text
        .lines()
        .find_map(|line| line.strip_prefix("key: "))
        .unwrap_or_else(|| panic!("a key in {text:?}"))
        .trim_matches(['"', '\''])
        .to_owned();
    assert_eq!(opens(&new), 401);
    assert_eq!(opens(&newer), 200);

    let removed = lab.delete_as("/api/v1/accounts/other", Some(&lab.admin));
    assert_eq!(removed.status, 204, "{}", removed.text());
    assert_eq!(opens(&newer), 401, "a removed key");
    assert_eq!(opens(&guest), 200, "another account's key");

    let gone = lab.delete_as("/api/v1/accounts/other", Some(&lab.admin));
    assert_eq!(gone.status, 404, "{}", gone.text());
    assert_eq!(gone.json()["code"], "not_found");
    assert!(gone.text().contains("other"), "{}", gone.text());
    let gone = lab.post("/api/v1/keys/other/rotate", &json!({}));
    assert_eq!(gone.status, 404, "{}", gone.text());
    assert!(gone.text().contains("other"), "{}", gone.text());
}

#[test]
fn plugins_lists_what_loaded() {
    let lab = Lab::empty("plugins");
    let answer = lab.get("/api/v1/plugins");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    assert_eq!(
        body["scan"]["loaded"].as_array().map(Vec::len),
        Some(22),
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
    // Each by its name, and one its settings leave off says how to turn it on.
    let tmdb = body["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .find(|p| p["id"] == "areyto_metadata_tmdb")
        .expect("the film database");
    assert_eq!(tmdb["name"], "TMDB", "{tmdb}");
    assert!(
        tmdb["off"]
            .as_str()
            .is_some_and(|why| why.starts_with("set `key_file`")),
        "{tmdb}"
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
