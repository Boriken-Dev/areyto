//! The formats the API speaks: every answer is its model rendered once, in JSON (the default), Guatiao's wire
//! encoding or YAML as `Accept` chooses, each the same value; a body is read from the format its `Content-Type`
//! names; a format the API does not speak is `406` or `415`.

mod support;

use areyto_api::guatiao::{Alloc, Value};
use areyto_core::library::Library;
use areyto_server::negotiate::Format;
use guatiao_serde::{Presentation, text};
use serde_json::json;
use support::{Answer, Lab};

const JSON: &str = "application/json";
const WIRE: &str = "application/vnd.guatiao.wire";
const YAML: &str = "application/yaml";

/// The value an answer holds, read by the codec its `Content-Type` names. A data URI reads as bytes, as the wire
/// encoding carries them.
fn value_of(answer: &Answer) -> Value {
    let how = Presentation::new().reading_data_uris();
    match answer.header("content-type") {
        Some(WIRE) => areyto_core::wire::decode(&answer.body).expect("wire bytes"),
        Some(JSON) => text::json::from_str(&answer.text(), Alloc::rust(), how).expect("JSON"),
        Some(YAML) => text::yaml::from_str(&answer.text(), Alloc::rust(), how).expect("YAML"),
        other => panic!("an answer in {other:?}: {}", answer.text()),
    }
}

/// `path` asked for in each format: each answers it, says with `Vary` that it hangs on `Accept` and `Accept-Encoding`,
/// and holds the same value.
fn same_in_every_format(lab: &Lab, path: &str, status: u16) -> Value {
    let values: Vec<Value> = [JSON, WIRE, YAML]
        .iter()
        .map(|format| {
            let answer = lab.get_as(path, Some(&lab.admin), &[("Accept", format)]);
            assert_eq!(
                answer.status,
                status,
                "{path} in {format}: {}",
                answer.text()
            );
            assert_eq!(answer.header("content-type"), Some(*format), "{path}");
            assert_eq!(
                answer.header("vary"),
                Some("Accept, Accept-Encoding"),
                "{path}"
            );
            value_of(&answer)
        })
        .collect();
    assert_eq!(values[0], values[1], "{path}: JSON and wire");
    assert_eq!(values[0], values[2], "{path}: JSON and YAML");
    values[0].clone()
}

#[test]
fn every_route_family_answers_one_value_in_every_format() {
    let lab = Lab::with("formats", &[("lab/one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let item = support::item_ref(&id);
    let started = lab.post("/api/v1/libraries/lab/scans", &json!({}));
    assert_eq!(started.status, 202, "{}", started.text());
    let task = started.header("location").expect("a location").to_string();
    while lab.get(&task).json()["state"] == "running" {
        std::thread::sleep(core::time::Duration::from_millis(20));
    }
    for path in [
        task,
        "/api/v1/plugins".to_string(),
        "/api/v1/sources".to_string(),
        "/api/v1/libraries".to_string(),
        "/api/v1/libraries/lab".to_string(),
        "/api/v1/forms/library".to_string(),
        "/api/v1/items?q=kind:capture".to_string(),
        format!("/api/v1/items/{item}"),
        format!("/api/v1/items/{item}/parts"),
        format!("/api/v1/items/{item}/targets"),
        "/api/v1/sessions".to_string(),
        "/api/v1/map?zoom=0".to_string(),
        "/api/v1/tiles".to_string(),
        "/readyz".to_string(),
    ] {
        same_in_every_format(&lab, &path, 200);
    }
    same_in_every_format(&lab, "/api/v1/nowhere", 404);
    let refused = lab.get_as("/api/v1/libraries", None, &[("Accept", YAML)]);
    assert_eq!(refused.status, 401);
    assert_eq!(refused.header("content-type"), Some(YAML));
    assert!(
        refused.text().contains("unauthorized"),
        "{}",
        refused.text()
    );
}

#[test]
fn an_answer_is_its_model_written_once() {
    let lab = Lab::with("written-once", &[("lab/one.pcap", &support::capture(true))]);
    let library = lab.node.library("lab").expect("the library");
    for format in Format::ALL {
        let answer = lab.get_as(
            "/api/v1/libraries/lab",
            Some(&lab.admin),
            &[("Accept", format.media_type())],
        );
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(
            answer.body,
            format.render(&library).expect("rendered"),
            "{format:?}"
        );
    }
    assert_eq!(
        lab.get("/api/v1/libraries/lab").body,
        Format::Json.render(&library).expect("JSON"),
        "JSON with no Accept"
    );
}

#[test]
fn a_body_is_read_in_the_format_its_content_type_names() {
    let lab = Lab::with("bodies", &[("lab/one.pcap", &support::capture(true))]);
    let mut wire = Library::new("wire", &["lab"]);
    wire.name = "By wire".to_string();
    let bytes = areyto_core::wire::encode(&wire).expect("wire bytes");
    let put = lab.send_bytes(
        "PUT",
        "/api/v1/libraries/wire",
        &[("Content-Type", WIRE)],
        &bytes,
    );
    assert_eq!(put.status, 204, "{}", put.text());
    assert_eq!(lab.node.library("wire").expect("kept"), wire);
    let yaml = "id: yaml\nname: By YAML\nsources: [lab]\n";
    let put = lab.send_bytes(
        "PUT",
        "/api/v1/libraries/yaml",
        &[("Content-Type", "application/yaml; charset=utf-8")],
        yaml.as_bytes(),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    assert_eq!(lab.node.library("yaml").expect("kept").name, "By YAML");
    let untyped = br#"{"id": "untyped", "name": "Untyped", "sources": ["lab"]}"#;
    let put = lab.send_bytes("PUT", "/api/v1/libraries/untyped", &[], untyped);
    assert_eq!(
        put.status,
        204,
        "JSON when no type is named: {}",
        put.text()
    );
    assert_eq!(lab.node.library("untyped").expect("kept").name, "Untyped");
    let refused = lab.send_bytes(
        "PUT",
        "/api/v1/libraries/wire",
        &[("Content-Type", WIRE)],
        b"{}",
    );
    assert_eq!(refused.status, 400, "{}", refused.text());
}

#[test]
fn a_format_the_api_does_not_speak_is_refused_naming_those_it_does() {
    let lab = Lab::with("unspoken", &[("lab/one.pcap", &support::capture(true))]);
    let supported = json!([JSON, WIRE, YAML]);
    let unacceptable = lab.get_as(
        "/api/v1/libraries",
        Some(&lab.admin),
        &[("Accept", "text/html")],
    );
    assert_eq!(unacceptable.status, 406, "{}", unacceptable.text());
    assert_eq!(unacceptable.header("content-type"), Some(JSON));
    let body = unacceptable.json();
    assert_eq!(body["code"], "not_acceptable");
    assert_eq!(body["supported"], supported);
    let unread = lab.send_bytes(
        "PUT",
        "/api/v1/libraries/text",
        &[("Content-Type", "text/plain")],
        b"name: x",
    );
    assert_eq!(unread.status, 415, "{}", unread.text());
    let body = unread.json();
    assert_eq!(body["code"], "unsupported_media_type");
    assert_eq!(body["supported"], supported);
    assert!(lab.node.library("text").is_err(), "nothing kept");
    let unrun = lab.send_bytes(
        "PUT",
        "/api/v1/libraries/unrun",
        &[("Content-Type", JSON), ("Accept", "text/html")],
        br#"{"id": "unrun", "sources": ["lab"]}"#,
    );
    assert_eq!(unrun.status, 406, "{}", unrun.text());
    assert!(lab.node.library("unrun").is_err(), "refused before it ran");
    let id = lab.ids("kind:capture").remove(0);
    let bytes = lab.get_as(
        &format!("/api/v1/items/{}/stream", support::item_ref(&id)),
        Some(&lab.admin),
        &[("Accept", "application/vnd.tcpdump.pcap")],
    );
    assert_eq!(
        bytes.status, 200,
        "a byte route answers bytes whatever `Accept` says"
    );
}
