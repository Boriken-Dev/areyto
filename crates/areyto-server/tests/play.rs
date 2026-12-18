//! Play over the API: an item's targets with their needs; a target needing a right the person
//! lacks answers 403; an export runs and is audited.

mod support;

use areyto_core::Store;
use serde_json::json;
use support::Lab;

#[test]
fn an_items_targets_are_listed_with_their_needs() {
    let lab = Lab::with("targets", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let exports = support::Folder::new("targets-exports");
    let put = lab.put(
        "/api/v1/providers/areyto_target_export/settings",
        &json!({ "folder": exports.0.to_string_lossy() }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let answer = lab.get(&format!("/api/v1/items/{}/targets", support::item_ref(&id)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let targets = answer.json()["targets"]
        .as_array()
        .expect("targets")
        .clone();
    assert!(!targets.is_empty(), "the export target at least");
    for target in &targets {
        assert!(target["needs"].is_array(), "{target}");
    }
    assert!(
        targets.iter().any(|t| t["target"] == "export"),
        "{targets:?}"
    );
    // Replay is privileged and needs `net.raw`: not offered under the default profile.
    assert!(
        !targets.iter().any(|t| t["target"] == "replay"),
        "{targets:?}"
    );
}

#[test]
fn starting_a_replay_without_play_replay_answers_403() {
    let lab = Lab::with("replay", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let staff = lab.node.access.add_key("staff", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read", "export"])
        .expect("a grant");
    let answer = lab.send_as(
        "POST",
        &format!("/api/v1/items/{}/play", support::item_ref(&id)),
        &staff,
        &json!({ "target": "replay", "destination": "lo" }),
    );
    assert_eq!(answer.status, 403, "{}", answer.text());
    assert!(answer.text().contains("play.replay"), "{}", answer.text());
    assert!(lab.node.store().audit(None).expect("the audit").is_empty());
    let unknown = lab.post(
        &format!("/api/v1/items/{}/play", support::item_ref(&id)),
        &json!({ "target": "nowhere" }),
    );
    assert_eq!(unknown.status, 404, "{}", unknown.text());
}

#[test]
fn an_export_writes_the_items_bytes_into_the_folder_and_is_audited() {
    let bytes = support::capture(true);
    let lab = Lab::with("export", &[("one.pcap", &bytes)]);
    let id = lab.ids("kind:capture").remove(0);
    let exports = support::Folder::new("export-exports");
    lab.put(
        "/api/v1/providers/areyto_target_export/settings",
        &json!({ "folder": exports.0.to_string_lossy() }),
    );
    let started = lab.post(
        &format!("/api/v1/items/{}/play", support::item_ref(&id)),
        &json!({ "target": "export", "destination": "folder", "options": { "name": "copy.pcap" } }),
    );
    assert_eq!(started.status, 201, "{}", started.text());
    let written = exports.0.join("copy.pcap");
    for _ in 0..100 {
        if std::fs::read(&written).is_ok_and(|b| b.len() == bytes.len()) {
            break;
        }
        std::thread::sleep(core::time::Duration::from_millis(50));
    }
    assert_eq!(std::fs::read(&written).expect("the export"), bytes);
    let audit = lab.node.store().audit(Some(&id)).expect("the audit");
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].target, "export");
    assert_eq!(
        audit[0].person,
        lab.node
            .access
            .by_key(&lab.admin)
            .expect("a lookup")
            .expect("admin")
            .person
    );
}
