//! The API's contract: every refusal is `{"error", "code"}` JSON; bytes need `play.stream`;
//! a session is its owner's; a source a library uses is not deleted; provider settings are
//! checked; stream URLs start with the public URL; tickets never reach an event.

mod support;

use areyto_core::Store as _;
use areyto_server::api::{item_ref, scrub};
use areyto_server::node::Audience;
use serde_json::json;
use support::Lab;

#[test]
fn refusals_are_json_with_a_code() {
    let lab = Lab::empty("refusals");
    let unknown = lab.get("/api/v1/nowhere");
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.json()["code"], "not_found");
    let anonymous = lab.get_as("/api/v1/libraries", None, &[]);
    assert_eq!(anonymous.status, 401);
    assert_eq!(anonymous.json()["code"], "unauthorized");
    assert_eq!(anonymous.header("www-authenticate"), Some("Bearer"));
    let lowercase = lab.get_as(
        "/api/v1/libraries",
        None,
        &[("Authorization", &format!("bearer {}", lab.admin))],
    );
    assert_eq!(lowercase.status, 200, "{}", lowercase.text());
    let wrong_method = lab.post("/api/v1/libraries", &json!({}));
    assert_eq!(wrong_method.status, 405);
    assert_eq!(wrong_method.json()["code"], "method_not_allowed");
    let bad_body = lab.send_as("PUT", "/api/v1/libraries/x", &lab.admin, &json!([1, 2]));
    assert_eq!(bad_body.status, 400, "{}", bad_body.text());
    assert_eq!(bad_body.json()["code"], "bad_request");
    let bad_query = lab.get("/api/v1/map?zoom=999");
    assert_eq!(bad_query.status, 400);
    assert_eq!(bad_query.json()["code"], "bad_request");
    assert_eq!(unknown.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(unknown.header("cache-control"), Some("no-store"));
    let not_a_ref = lab.get("/api/v1/items/%25%25/parts");
    assert_eq!(not_a_ref.status, 404, "{}", not_a_ref.text());
}

#[test]
fn bytes_need_play_stream() {
    let lab = Lab::with("stream-right", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let reader = lab
        .node
        .access
        .add_key("reader", &["readers"])
        .expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    let path = |end: &str| format!("/api/v1/items/{}/{end}", item_ref(&id));
    let ticket = lab.send_as("POST", &path("ticket"), &reader, &json!({}));
    assert_eq!(ticket.status, 403, "{}", ticket.text());
    assert_eq!(ticket.json()["right"], "play.stream");
    let stream = lab.get_as(&path("stream"), Some(&reader), &[]);
    assert_eq!(stream.status, 403, "{}", stream.text());
    assert_eq!(lab.get(&path("stream")).status, 200);
}

#[test]
fn a_session_is_seen_and_stopped_only_by_its_owner_or_a_manager() {
    let bytes = support::capture(true);
    let lab = Lab::with("owned", &[("one.pcap", &bytes)]);
    let id = lab.ids("kind:capture").remove(0);
    let exports = support::Folder::new("owned-exports");
    lab.put(
        "/api/v1/providers/areyto_target_export/settings",
        &json!({ "folder": exports.0.to_string_lossy() }),
    );
    let staff = lab.node.access.add_key("staff", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read", "export"])
        .expect("a grant");
    let started = lab.send_as(
        "POST",
        &format!("/api/v1/items/{}/play", item_ref(&id)),
        &staff,
        &json!({ "target": "export", "destination": "folder", "options": { "name": "a.pcap" } }),
    );
    assert_eq!(started.status, 201, "{}", started.text());
    let session = started.json()["session"]
        .as_str()
        .expect("a session")
        .to_string();
    assert_eq!(session.len(), 32, "a random id: {session}");
    let other = lab.node.access.add_key("other", &["staff"]).expect("a key");
    let seen = lab.get_as("/api/v1/sessions", Some(&other), &[]).json();
    assert_eq!(seen["sessions"], json!([]), "{seen}");
    let stop = |key: &str| {
        let url = lab.url(&format!("/api/v1/sessions/{session}"));
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent()
            .delete(&url)
            .header("Authorization", &format!("Bearer {key}"))
            .call()
            .expect("an answer")
            .status()
            .as_u16()
    };
    assert_eq!(stop(&other), 404);
    assert_eq!(stop(&staff), 204);
    assert_eq!(stop(&staff), 404);
    let again = lab.send_as(
        "POST",
        &format!("/api/v1/items/{}/play", item_ref(&id)),
        &staff,
        &json!({ "target": "export", "destination": "folder", "options": { "name": "b.pcap" } }),
    );
    assert_eq!(again.status, 201, "{}", again.text());
    let managed = lab.get("/api/v1/sessions").json();
    let listed = managed["sessions"].as_array().expect("sessions");
    assert_eq!(listed.len(), 1, "a manager sees every session: {managed}");
    assert_eq!(listed[0]["session"], again.json()["session"]);
    assert_eq!(listed[0]["item"], item_ref(&id).as_str());
}

#[test]
fn a_source_a_library_uses_is_not_deleted() {
    let lab = Lab::with("in-use", &[("one.pcap", &support::capture(true))]);
    let url = lab.url("/api/v1/sources/lab");
    let answer = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent()
        .delete(&url)
        .header("Authorization", &format!("Bearer {}", lab.admin))
        .call()
        .expect("an answer");
    assert_eq!(answer.status().as_u16(), 409);
    let text = answer.into_body().read_to_string().expect("a refusal");
    let body: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(body["code"], "conflict");
    assert!(
        body["error"].as_str().is_some_and(|e| e.contains("lab")),
        "{body}"
    );
}

#[test]
fn provider_settings_are_checked_before_they_are_kept() {
    let lab = Lab::empty("provider-settings");
    let unknown_key = lab.put(
        "/api/v1/providers/areyto_target_export/settings",
        &json!({ "folder": "/x", "colour": "red" }),
    );
    assert_eq!(unknown_key.status, 400, "{}", unknown_key.text());
    assert!(
        unknown_key.text().contains("colour"),
        "{}",
        unknown_key.text()
    );
    let unknown_provider = lab.put("/api/v1/providers/nothing/settings", &json!({}));
    assert_eq!(unknown_provider.status, 404, "{}", unknown_provider.text());
    let unread = lab.node.store().setting("provider", "areyto_target_export");
    assert_eq!(unread.expect("a read"), None, "nothing kept");
}

#[test]
fn a_ticket_url_starts_with_the_public_url_and_its_path_streams() {
    let bytes = support::capture(true);
    let lab = Lab::with("public", &[("one.pcap", &bytes)]);
    lab.node.set_public_url("https://media.example.org/");
    let id = lab.ids("kind:capture").remove(0);
    let ticket = lab
        .post(
            &format!("/api/v1/items/{}/ticket", item_ref(&id)),
            &json!({}),
        )
        .json();
    let url = ticket["url"].as_str().expect("a url");
    let path = ticket["path"].as_str().expect("a path");
    assert_eq!(url, format!("https://media.example.org{path}"));
    let streamed = lab.get_as(path, None, &[]);
    assert_eq!(streamed.status, 200);
    assert_eq!(streamed.body, bytes);
    assert_eq!(streamed.header("referrer-policy"), Some("no-referrer"));
}

#[test]
fn tickets_are_scrubbed_from_reasons() {
    assert_eq!(
        scrub("http://h/api/v1/items/x/stream?ticket=00ff12&x=1: refused"),
        "http://h/api/v1/items/x/stream?ticket=…&x=1: refused"
    );
    assert_eq!(
        scrub("http://h/api/v1/items/x/content/Ab-c_9.s.hls/films/k/list.m3u8: refused"),
        "http://h/api/v1/items/x/content/….s.hls/films/k/list.m3u8: refused"
    );
    assert_eq!(scrub("no ticket here"), "no ticket here");
    assert_eq!(scrub("ticket=a ticket=b"), "ticket=… ticket=…");
}

#[test]
fn an_owners_events_reach_them_and_managers_only() {
    let manage = vec!["list".to_string(), "manage".to_string()];
    let list = vec!["list".to_string()];
    let owned = Audience::Owner("p1".to_string());
    assert!(owned.hears("p1", &list));
    assert!(!owned.hears("p2", &list));
    assert!(owned.hears("p2", &manage));
    assert!(Audience::Everyone.hears("p2", &list));
    assert!(!Audience::Managers.hears("p2", &list));
    assert!(Audience::Managers.hears("p2", &manage));
}
