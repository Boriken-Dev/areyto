//! Chapters are navigation inside an item: item detail lists them, and a person makes parts (entries of the catalog)
//! from a run of them or from a slice of their own, and changes or deletes those parts.

mod support;

use areyto_api::facets::{Part, Selector};
use areyto_api::shape::TocEntry;
use areyto_core::{Store as _, parts};
use serde_json::json;
use support::{Lab, item_ref};

/// A second of 8-bit mono PCM silence, which the audio type reads.
fn wav() -> Vec<u8> {
    let data = [128u8; 8000];
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for field in [1u16, 1] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// A lab holding `talk.wav`, five chapters on its item (the second untitled, the last open-ended), and `plain.wav`
/// with none; the ids of the two.
fn lab(name: &str) -> (Lab, String, String) {
    let lab = Lab::with(name, &[("talk.wav", &wav()), ("plain.wav", &wav())]);
    let ids = lab.ids("kind:track");
    let find = |suffix: &str| {
        ids.iter()
            .find(|id| id.ends_with(suffix))
            .unwrap_or_else(|| panic!("no {suffix} in {ids:?}"))
            .clone()
    };
    let (talk, plain) = (find("talk.wav"), find("plain.wav"));
    let mut store = lab.node.store();
    let mut item = store.item(&talk).expect("an item").expect("the talk");
    item.shape.toc = (0..5u64)
        .map(|n| TocEntry {
            label: if n == 1 {
                String::new()
            } else {
                format!("Part {n}")
            },
            selector: Some(Selector::time(n * 1000, (n < 4).then_some((n + 1) * 1000))),
            ..TocEntry::default()
        })
        .collect();
    store.put_item(&item).expect("chapters kept");
    drop(store);
    (lab, talk, plain)
}

/// A key that may list and view, and nothing else.
fn reader(lab: &Lab) -> String {
    let key = lab.node.access.add_key("ana", &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    key
}

fn parts_path(id: &str) -> String {
    format!("/api/v1/items/{}/parts", item_ref(id))
}

fn item_path(id: &str) -> String {
    format!("/api/v1/items/{}", item_ref(id))
}

#[test]
fn an_item_lists_its_chapters_in_order_and_one_without_has_none() {
    let (lab, talk, plain) = lab("chapters-detail");
    let body = lab.get(&item_path(&talk)).json();
    let chapters = body["chapters"].as_array().expect("chapters");
    assert_eq!(chapters.len(), 5, "{body}");
    assert_eq!(chapters[0]["title"], "Part 0");
    assert_eq!(
        chapters[1]["title"], "Chapter 2",
        "an untitled one is numbered"
    );
    assert_eq!(
        chapters[1]["selector"],
        json!({"kind": "time", "value": "1000-2000"})
    );
    assert_eq!(
        chapters[4]["selector"],
        json!({"kind": "time", "value": "4000-"})
    );
    assert_eq!(lab.get(&item_path(&plain)).json()["chapters"], json!([]));
    assert_eq!(
        lab.get(&parts_path(&talk)).json()["parts"],
        json!([]),
        "a chapter is not an entry"
    );
}

#[test]
fn a_part_made_from_chapters_two_to_four_spans_them_and_is_listed_as_a_part() {
    let (lab, talk, _) = lab("chapters-make");
    let made = lab.post(
        &parts_path(&talk),
        &json!({"title": "The rest", "first": 2, "last": 4}),
    );
    assert_eq!(made.status, 201, "{}", made.text());
    let body = made.json();
    assert_eq!(body["item"]["title"], "The rest", "{body}");
    assert_eq!(body["item"]["parent"], talk.as_str());
    assert_eq!(body["item"]["item_kind"], "track", "the whole's kind");
    assert_eq!(
        body["item"]["part_of"]["selector"],
        json!({"kind": "time", "value": "2000-"}),
        "from the start of chapter 2 to the open end of chapter 4"
    );
    assert_eq!(body["chapters"], json!([]));
    let listed = lab.get(&parts_path(&talk)).json();
    let ids: Vec<&str> = listed["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(ids, [body["item"]["id"].as_str().expect("an id")]);
    let closed = lab.post(
        &parts_path(&talk),
        &json!({"title": "Opening", "first": 0, "last": 2}),
    );
    assert_eq!(closed.status, 201, "{}", closed.text());
    assert_eq!(
        closed.json()["item"]["part_of"]["selector"]["value"],
        "0-3000"
    );
    assert!(lab.ids("part:exists").len() >= 2);
}

#[test]
fn a_part_may_name_its_own_slice_and_a_kind_of_the_whole_s_type() {
    let (lab, talk, _) = lab("chapters-selector");
    let by_slice = lab.post(
        &parts_path(&talk),
        &json!({"title": "Cut", "selector": {"kind": "time", "value": "0010-20"}}),
    );
    assert_eq!(by_slice.status, 201, "{}", by_slice.text());
    assert_eq!(
        by_slice.json()["item"]["part_of"]["selector"]["value"],
        "10-20",
        "kept in its plain form"
    );
    let kinded = lab.post(
        &parts_path(&talk),
        &json!({"title": "Whole book", "first": 0, "last": 1, "item_kind": "audiobook"}),
    );
    assert_eq!(kinded.status, 201, "{}", kinded.text());
    assert_eq!(kinded.json()["item"]["item_kind"], "audiobook");
}

#[test]
fn a_request_without_the_right_is_refused() {
    let (lab, talk, _) = lab("chapters-right");
    let ana = reader(&lab);
    let body = json!({"title": "Mine", "first": 0, "last": 1});
    let refused = lab.send_as("POST", &parts_path(&talk), &ana, &body);
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(refused.json()["right"], "edit_metadata");
    assert!(lab.ids("part:exists").is_empty(), "nothing was made");

    let made = lab.post(&parts_path(&talk), &body).json();
    let part = made["item"]["id"].as_str().expect("an id").to_string();
    let path = item_path(&part);
    let patched = lab.request("PATCH", &path, Some(&ana), &[], &json!({"title": "Taken"}));
    assert_eq!(patched.status, 403, "{}", patched.text());
    assert_eq!(lab.delete_as(&path, Some(&ana)).status, 403);
    assert_eq!(lab.get(&path).json()["item"]["title"], "Mine");
    assert_eq!(
        lab.request("POST", &parts_path(&talk), None, &[], &body)
            .status,
        401
    );
}

#[test]
fn positions_and_bodies_that_do_not_make_a_part_are_refused() {
    let (lab, talk, plain) = lab("chapters-bad");
    let refused = |path: &str, body: serde_json::Value| {
        let answer = lab.post(path, &body);
        assert_eq!(answer.status, 400, "{body}: {}", answer.text());
    };
    let path = parts_path(&talk);
    refused(&path, json!({"title": "x", "first": 3, "last": 2}));
    refused(&path, json!({"title": "x", "first": 0, "last": 5}));
    refused(&path, json!({"title": "x", "first": 4, "last": 9}));
    refused(&path, json!({"title": "x", "first": 1}));
    refused(&path, json!({"title": "x", "last": 1}));
    refused(&path, json!({"title": "x"}));
    refused(&path, json!({"title": " ", "first": 0, "last": 1}));
    refused(&path, json!({"title": "x", "first": -1, "last": 1}));
    refused(&path, json!({"first": 0, "last": 1}));
    refused(
        &path,
        json!({"title": "x", "first": 0, "last": 1, "colour": "red"}),
    );
    refused(
        &path,
        json!({"title": "x", "first": 0, "last": 1, "selector": {"kind": "time", "value": "0-5"}}),
    );
    refused(
        &path,
        json!({"title": "x", "selector": {"kind": "units", "value": "0-1"}}),
    );
    refused(
        &path,
        json!({"title": "x", "selector": {"kind": "time", "value": "20-10"}}),
    );
    refused(
        &path,
        json!({"title": "x", "first": 0, "last": 1, "item_kind": "nonesuch"}),
    );
    refused(
        &parts_path(&plain),
        json!({"title": "x", "first": 0, "last": 0}),
    );
    let gone = lab.post(
        &parts_path("lab:lab:nothing.wav"),
        &json!({"title": "x", "first": 0, "last": 0}),
    );
    assert_eq!(gone.status, 404);
    assert!(lab.ids("part:exists").is_empty(), "nothing was made");
}

#[test]
fn a_person_changes_and_deletes_their_part() {
    let (lab, talk, _) = lab("chapters-change");
    let made = lab
        .post(
            &parts_path(&talk),
            &json!({"title": "Mine", "first": 1, "last": 2}),
        )
        .json();
    let part = made["item"]["id"].as_str().expect("an id").to_string();
    let path = item_path(&part);

    let renamed = lab.request(
        "PATCH",
        &path,
        Some(&lab.admin),
        &[],
        &json!({"title": "Renamed"}),
    );
    assert_eq!(renamed.status, 200, "{}", renamed.text());
    let body = renamed.json();
    assert_eq!(body["item"]["title"], "Renamed");
    assert_eq!(
        body["item"]["part_of"]["selector"]["value"], "1000-3000",
        "what is not said stays"
    );
    let moved = lab.request(
        "PATCH",
        &path,
        Some(&lab.admin),
        &[],
        &json!({"first": 3, "last": 4}),
    );
    assert_eq!(moved.status, 200, "{}", moved.text());
    assert_eq!(
        moved.json()["item"]["part_of"]["selector"]["value"],
        "3000-"
    );
    for (body, why) in [
        (json!({"first": 3}), "one position"),
        (json!({"first": 0, "last": 9}), "past the chapters"),
        (json!({"colour": "red"}), "an unknown key"),
        (
            json!({"selector": {"kind": "units", "value": "0-1"}}),
            "a slice the kind is not cut by",
        ),
    ] {
        let answer = lab.request("PATCH", &path, Some(&lab.admin), &[], &body);
        assert_eq!(answer.status, 400, "{why}: {}", answer.text());
    }

    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 204);
    assert_eq!(lab.get(&path).status, 404);
    assert_eq!(lab.get(&parts_path(&talk)).json()["parts"], json!([]));
    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 404);
}

#[test]
fn a_provider_s_part_and_a_whole_are_not_changed_through_the_parts_routes() {
    let (lab, talk, _) = lab("chapters-provider");
    let provided = {
        let built = lab.node.built();
        let mut store = lab.node.store();
        let report = parts::write(
            &mut *store,
            built.providers(),
            &talk,
            "enricher:test",
            &[Part {
                key: "1".to_string(),
                title: "Theirs".to_string(),
                item_kind: "track".to_string(),
                selector: Selector::time(0, Some(500)),
                ..Part::default()
            }],
        )
        .expect("a provider's part");
        assert!(report.notices.is_empty(), "{:?}", report.notices);
        parts::id(&talk, "enricher:test", "1")
    };
    let path = item_path(&provided);
    let patched = lab.request(
        "PATCH",
        &path,
        Some(&lab.admin),
        &[],
        &json!({"title": "Mine now"}),
    );
    assert_eq!(patched.status, 409, "{}", patched.text());
    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 409);
    let kept = lab.get(&path).json();
    assert_eq!(kept["item"]["title"], "Theirs", "{kept}");

    let whole = item_path(&talk);
    let answer = lab.request(
        "PATCH",
        &whole,
        Some(&lab.admin),
        &[],
        &json!({"title": "x"}),
    );
    assert_eq!(
        answer.status,
        400,
        "a whole is not a part: {}",
        answer.text()
    );
    assert_eq!(lab.delete_as(&whole, Some(&lab.admin)).status, 400);
    assert_eq!(lab.get(&whole).status, 200);
}
