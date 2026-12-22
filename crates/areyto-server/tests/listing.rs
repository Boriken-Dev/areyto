//! A page of items carries what a list and a card draw: the values of the facets each item's kind lists as columns,
//! and the asking person's own state of the item (where they stopped, a favourite, a rating), which each person reads
//! and writes for themselves alone.

mod support;

use serde_json::json;
use support::{Lab, both_formats, send};

/// A key in a group granted `read` (list, view and play).
fn reader(lab: &Lab, name: &str) -> String {
    let key = lab.node.access.add_key(name, &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    key
}

#[test]
fn a_page_lists_the_values_of_its_kinds_columns_and_no_other() {
    let lab = Lab::with("listed", &[("one.pcap", &support::capture(true))]);
    let page = both_formats(&lab, "/api/v1/items?q=kind:capture", &lab.admin, 200);
    let item = &page["items"][0];
    assert!(item["ref"].is_string(), "{page}");
    let values = item["values"].as_array().expect("values");
    let facets: Vec<&str> = values.iter().filter_map(|v| v["facet"].as_str()).collect();
    assert!(facets.contains(&"packets"), "{item}");
    assert!(facets.contains(&"link_type"), "{item}");
    assert!(
        facets.iter().all(|f| ["packets", "link_type"].contains(f)),
        "only the columns: {facets:?}"
    );
    assert!(
        values
            .iter()
            .any(|v| v["facet"] == "packets" && v["value"] == 3),
        "{item}"
    );
    assert!(
        item.get("state").is_none_or(serde_json::Value::is_null),
        "{item}"
    );
    // A flow's kind lists no columns: its values are none.
    let flows = lab.get("/api/v1/items?q=part:exists").json();
    for flow in flows["items"].as_array().expect("items") {
        assert_eq!(flow["values"], json!([]), "{flow}");
    }
    let empty = both_formats(&lab, "/api/v1/items?q=kind:nothing", &lab.admin, 200);
    assert_eq!(empty["items"], json!([]), "{empty}");
    assert_eq!(empty["total"], 0, "{empty}");
}

#[test]
fn a_container_opens_to_its_members_and_every_item_listed_has_a_title() {
    let capture = support::capture(true);
    let lab = Lab::with(
        "members",
        &[
            ("night_00002_20260101000100.pcap", &capture),
            ("night_00001_20260101000000.pcap", &capture),
        ],
    );
    let session = lab.ids("kind:capture_session").remove(0);
    let path = format!("/api/v1/items/{}", support::item_ref(&session));
    let opened = both_formats(&lab, &path, &lab.admin, 200);
    let members = both_formats(&lab, &format!("{path}/parts"), &lab.admin, 200);
    let titles: Vec<&str> = members["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .filter_map(|p| p["title"].as_str())
        .collect();
    assert_eq!(
        titles,
        ["night_00001_20260101000000", "night_00002_20260101000100"]
    );
    assert_eq!(opened["parts"][0]["ref"], members["parts"][0]["ref"]);
    assert_eq!(opened["parts"].as_array().map(Vec::len), Some(2));
    let top = lab.get("/api/v1/items?q=-parent:exists").json();
    assert_eq!(top["total"], 1, "{top}");
    assert_eq!(top["items"][0]["id"], session.as_str());
}

#[test]
fn a_persons_state_is_their_own_to_read_and_write() {
    let lab = Lab::with("state", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let path = format!("/api/v1/items/{}/state", support::item_ref(&id));
    let ana = reader(&lab, "ana");
    let ben = reader(&lab, "ben");
    let fresh = both_formats(&lab, &path, &ana, 200);
    assert_eq!(fresh["item"], id.as_str(), "{fresh}");
    assert_eq!(fresh["played"], 0, "{fresh}");
    assert_eq!(fresh["favourite"], false, "{fresh}");
    assert!(
        fresh["person"]
            .as_str()
            .is_some_and(|p| p.starts_with("person:")),
        "{fresh}"
    );
    let put = send(
        &lab,
        "PUT",
        &path,
        Some(&ana),
        &json!({ "position_ms": 61_000, "unit": 4, "favourite": true, "rating": 5 }),
    );
    assert_eq!(put.status, 200, "{}", put.text());
    assert_eq!(put.json()["position_ms"], 61_000);
    let read = both_formats(&lab, &path, &ana, 200);
    assert_eq!(read["position_ms"], 61_000, "{read}");
    assert_eq!(read["unit"], 4, "{read}");
    assert_eq!(read["favourite"], true, "{read}");
    assert_eq!(read["rating"], 5, "{read}");
    assert_eq!(read["person"], fresh["person"], "{read}");
    // Ben's is his own, untouched by Ana's.
    let bens = lab.get_as(&path, Some(&ben), &[]).json();
    assert!(
        bens.get("position_ms")
            .is_none_or(serde_json::Value::is_null),
        "{bens}"
    );
    assert_eq!(bens["favourite"], false, "{bens}");
    // The page Ana reads carries her state of the item; Ben's carries none.
    let page = lab
        .get_as("/api/v1/items?q=kind:capture", Some(&ana), &[])
        .json();
    assert_eq!(page["items"][0]["state"]["position_ms"], 61_000, "{page}");
    let page = lab
        .get_as("/api/v1/items?q=kind:capture", Some(&ben), &[])
        .json();
    assert!(
        page["items"][0]
            .get("state")
            .is_none_or(serde_json::Value::is_null),
        "{page}"
    );
}

#[test]
fn a_state_is_refused_without_view_for_an_unknown_item_or_out_of_range() {
    let lab = Lab::with("state-refused", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let path = format!("/api/v1/items/{}/state", support::item_ref(&id));
    let nobody = lab
        .node
        .access
        .add_key("nobody", &["nobody"])
        .expect("a key");
    assert_eq!(lab.get_as(&path, Some(&nobody), &[]).status, 403);
    assert_eq!(
        send(
            &lab,
            "PUT",
            &path,
            Some(&nobody),
            &json!({ "favourite": true })
        )
        .status,
        403
    );
    assert_eq!(lab.get_as(&path, None, &[]).status, 401);
    let unknown = format!("/api/v1/items/{}/state", support::item_ref("lab:lab:none"));
    assert_eq!(lab.get(&unknown).status, 404);
    let rated = send(
        &lab,
        "PUT",
        &path,
        Some(&lab.admin),
        &json!({ "rating": 9 }),
    );
    assert_eq!(rated.status, 400, "{}", rated.text());
    let unknown_key = send(
        &lab,
        "PUT",
        &path,
        Some(&lab.admin),
        &json!({ "person": "x" }),
    );
    assert_eq!(unknown_key.status, 400, "{}", unknown_key.text());
}
