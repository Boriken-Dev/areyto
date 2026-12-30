//! Entries out of view: `PUT /api/v1/items/{id}/visibility` (and `/api/v1/visibility` for several) with
//! `edit_metadata` hides an item for everyone, a person's state hides it for them alone, and every route that gathers
//! items leaves it out (the list, its total and counts, the map, the timeline, the graph, the parts, an item's parts,
//! the events) unless the query asks for it; opened by its ref it answers, with its visibility.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use core::time::Duration;
use std::net::TcpStream;

use areyto_api::facets::{Entity, Relation, Selector};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_api::time::TimeValue;
use areyto_core::{Item, PartOf, Store as _};
use areyto_server::node::{Audience, Happening};
use serde_json::{Value, json};
use support::{Lab, escape, item_ref};
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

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

/// What a layer says of `n`: a label of its own, a place, a time in 2026 and a host it talked to.
fn layer(n: &str) -> Enrichment {
    let host = |id: &str| Entity {
        id: id.to_string(),
        kind: names::entity::HOST.to_string(),
        label: id.to_string(),
        ..Entity::default()
    };
    Enrichment {
        facets: vec![areyto_api::facets::FacetValue {
            facet: "label".to_string(),
            value: format!("label-{n}").as_str().into(),
            ..areyto_api::facets::FacetValue::default()
        }],
        entities: vec![host(&format!("host:{n}")), host("host:z")],
        relations: vec![Relation {
            from: format!("host:{n}"),
            to: "host:z".to_string(),
            kind: names::relation::TALKED_TO.to_string(),
            weight: Some(1.0),
            ..Relation::default()
        }],
        places: vec![PlaceValue {
            reason: names::place_reason::TAKEN_AT.to_string(),
            geometry: Geometry::point(18.4, -66.1),
            ..PlaceValue::default()
        }],
        times: vec![TimeValue {
            start: "2026-03-01T12:00:00Z".parse().expect("a time"),
            end: None,
            reason: names::time_reason::PUBLISHED.to_string(),
            precision: names::precision::SECOND.to_string(),
            tz: None,
            source: String::new(),
        }],
        ..Enrichment::default()
    }
}

/// Two tracks, `a` with a part `p`, each with a [`layer`]; their ids, `a` first, then the part's.
fn lab(name: &str) -> (Lab, String, String, String) {
    let lab = Lab::with(name, &[("a.wav", &wav()), ("b.wav", &wav())]);
    let ids = lab.ids("kind:track");
    assert_eq!(ids.len(), 2, "{ids:?}");
    let (a, b) = (ids[0].clone(), ids[1].clone());
    let mut store = lab.node.store();
    for (id, n) in [(&a, "a"), (&b, "b")] {
        store
            .write_layer(id, "person:test", &layer(n))
            .expect("a layer");
    }
    let whole = store.item(&a).expect("read").expect("a");
    let part = Item {
        id: format!("{a}#person:test#1"),
        parent: Some(a.clone()),
        part_of: Some(PartOf {
            layer: "person:test".to_string(),
            key: "1".to_string(),
            selector: Selector::time(0, Some(500)),
        }),
        ..whole
    };
    store.put_item(&part).expect("a part");
    drop(store);
    (lab, a, b, part.id)
}

fn visibility_path(id: &str) -> String {
    format!("/api/v1/items/{}/visibility", item_ref(id))
}

/// The ids `path` answers under `key` in `items` or `parts`.
fn listed(lab: &Lab, path: &str, key: &str, field: &str) -> Vec<String> {
    let answer = lab.get_as(path, Some(key), &[]);
    assert_eq!(answer.status, 200, "{path}: {}", answer.text());
    answer.json()[field]
        .as_array()
        .expect("a list")
        .iter()
        .map(|i| i["id"].as_str().expect("an id").to_string())
        .collect()
}

fn items(lab: &Lab, q: &str, key: &str) -> Vec<String> {
    listed(lab, &format!("/api/v1/items?q={}", escape(q)), key, "items")
}

/// A key that may list, view and edit metadata.
fn editor(lab: &Lab) -> String {
    let key = lab.node.access.add_key("eve", &["editors"]).expect("a key");
    lab.node
        .access
        .grant("group:editors", &["read", "edit_metadata"])
        .expect("a grant");
    key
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

fn total(answer: &Value, what: &str) -> u64 {
    answer[what]
        .as_array()
        .expect("a list")
        .iter()
        .map(|c| c["count"].as_u64().expect("a count"))
        .sum()
}

#[test]
fn an_item_hidden_for_everyone_is_out_of_every_gathering_route_but_opens_by_its_ref() {
    let (lab, a, b, part) = lab("hidden-routes");
    let key = editor(&lab);
    let hid = lab.send_as(
        "PUT",
        &visibility_path(&b),
        &key,
        &json!({ "visibility": "hidden" }),
    );
    assert_eq!(hid.status, 200, "{}", hid.text());
    let answered = hid.json();
    assert_eq!(answered["item"]["visibility"]["word"], "hidden");
    assert!(
        answered["item"]["visibility"]["by"]
            .as_str()
            .is_some_and(|by| by.starts_with("person:")),
        "{answered}"
    );
    assert_eq!(answered["item"]["out_of_view"], "hidden");

    let list = lab.get("/api/v1/items?counts=true").json();
    assert_eq!(list["total"], 2, "{list}");
    let ids: Vec<&str> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert_eq!(ids, [a.as_str(), part.as_str()]);
    let counts = list["counts"].as_array().expect("counts");
    assert!(!counts.is_empty(), "{list}");
    assert!(counts.iter().all(|c| c["value"] != "label-b"), "{counts:?}");
    assert_eq!(
        items(&lab, "visibility:hidden", &lab.admin),
        core::slice::from_ref(&b)
    );
    assert_eq!(
        items(&lab, "label:label-b", &lab.admin),
        Vec::<String>::new()
    );

    let map = lab.get("/api/v1/map?zoom=0").json();
    assert_eq!(total(&map, "clusters"), 1, "{map}");
    let timeline = lab.get("/api/v1/timeline?reason=published").json();
    assert_eq!(total(&timeline, "buckets"), 1, "{timeline}");
    let graph = lab.get("/api/v1/graph").json();
    let edges = graph["edges"].as_array().expect("edges");
    assert_eq!(edges.len(), 1, "{graph}");
    assert_eq!(edges[0]["from"], "host:a");

    let opened = lab.get(&format!("/api/v1/items/{}", item_ref(&b)));
    assert_eq!(opened.status, 200, "{}", opened.text());
    assert_eq!(opened.json()["item"]["visibility"]["word"], "hidden");

    // A whole hidden takes its part with it; asking for any shows it.
    let hid = lab.put(&visibility_path(&a), &json!({ "visibility": "hidden" }));
    assert_eq!(hid.status, 200, "{}", hid.text());
    let parts_path = format!("/api/v1/items/{}/parts", item_ref(&a));
    assert!(listed(&lab, &parts_path, &lab.admin, "parts").is_empty());
    let detail = lab.get(&format!("/api/v1/items/{}", item_ref(&a))).json();
    assert_eq!(detail["parts"], json!([]), "{detail}");
    assert_eq!(
        listed(
            &lab,
            &format!("{parts_path}?q={}", escape("visibility:any")),
            &lab.admin,
            "parts"
        ),
        core::slice::from_ref(&part)
    );
    assert!(items(&lab, "", &lab.admin).is_empty());
    let shown = lab.put(&visibility_path(&a), &json!({ "visibility": "shown" }));
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(items(&lab, "", &lab.admin), [a, part]);
}

#[test]
fn a_persons_own_hiding_is_out_of_their_view_alone() {
    let (lab, a, b, part) = lab("hidden-mine");
    let ana = reader(&lab);
    let state = lab.send_as(
        "PUT",
        &format!("/api/v1/items/{}/state", item_ref(&a)),
        &ana,
        &json!({ "hidden": true }),
    );
    assert_eq!(state.status, 200, "{}", state.text());
    assert_eq!(items(&lab, "", &ana), core::slice::from_ref(&b));
    assert_eq!(items(&lab, "", &lab.admin), [a.clone(), part.clone(), b]);
    assert_eq!(items(&lab, "visibility:mine", &ana), [a, part]);
    let timeline = lab
        .get_as("/api/v1/timeline?reason=published", Some(&ana), &[])
        .json();
    assert_eq!(total(&timeline, "buckets"), 1, "{timeline}");
}

#[test]
fn the_route_needs_edit_metadata_a_known_word_and_an_end_only_for_temporary() {
    let (lab, a, b, _) = lab("hidden-refused");
    let ana = reader(&lab);
    let refused = lab.send_as(
        "PUT",
        &visibility_path(&a),
        &ana,
        &json!({ "visibility": "hidden" }),
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(refused.json()["right"], "edit_metadata");
    let unknown = lab.put(&visibility_path(&a), &json!({ "visibility": "archived" }));
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    let ended = lab.put(
        &visibility_path(&a),
        &json!({ "visibility": "hidden", "until": "2030-01-01T00:00:00Z" }),
    );
    assert_eq!(ended.status, 400, "{}", ended.text());
    let extra = lab.put(
        &visibility_path(&a),
        &json!({ "visibility": "hidden", "why": "x" }),
    );
    assert_eq!(extra.status, 400, "{}", extra.text());
    assert_eq!(items(&lab, "visibility:shown", &lab.admin).len(), 3);

    let temporary = lab.put(
        &visibility_path(&a),
        &json!({ "visibility": "temporary", "until": "2030-01-01T00:00:00Z" }),
    );
    assert_eq!(temporary.status, 200, "{}", temporary.text());
    let kept = temporary.json();
    assert_eq!(kept["item"]["visibility"]["word"], "temporary");
    assert!(!kept["item"]["visibility"]["until"].is_null(), "{kept}");

    // Several at once, all or none.
    let missing = lab.put(
        "/api/v1/visibility",
        &json!({ "items": [item_ref(&b), item_ref("lab:lab:nothing.wav")], "visibility": "hidden" }),
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
    assert_eq!(
        items(&lab, "visibility:hidden", &lab.admin),
        Vec::<String>::new()
    );
    let both = lab.put(
        "/api/v1/visibility",
        &json!({ "items": [item_ref(&a), item_ref(&b)], "visibility": "hidden" }),
    );
    assert_eq!(both.status, 200, "{}", both.text());
    let answered = both.json();
    let words: Vec<&str> = answered["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|i| i["visibility"]["word"].as_str())
        .collect();
    assert_eq!(words, ["hidden", "hidden"]);
    assert!(items(&lab, "", &lab.admin).is_empty());
}

#[test]
fn an_event_about_an_item_out_of_view_says_no_more_than_that_it_left() {
    let (lab, a, b, _) = lab("hidden-events");
    let hid = lab.put(&visibility_path(&b), &json!({ "visibility": "hidden" }));
    assert_eq!(hid.status, 200, "{}", hid.text());
    let mut socket = listen(&lab, &lab.admin);
    for id in [&b, &a] {
        lab.node.send(
            Audience::Everyone,
            &Happening::ItemChanged { item: item_ref(id) },
        );
    }
    lab.node.send(
        Audience::Everyone,
        &Happening::ItemAdded { item: item_ref(&b) },
    );
    done(&lab);
    let heard: Vec<(String, String)> = heard_until_done(&mut socket)
        .iter()
        .map(|e| {
            (
                e["type"].as_str().expect("a type").to_string(),
                e["item"].as_str().expect("a ref").to_string(),
            )
        })
        .collect();
    assert_eq!(
        heard,
        [
            ("item.left".to_string(), item_ref(&b)),
            ("item.changed".to_string(), item_ref(&a)),
        ]
    );
}

/// A socket hearing `/api/v1/events` with `key`.
fn listen(lab: &Lab, key: &str) -> tungstenite::WebSocket<TcpStream> {
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let mut request = url.into_client_request().expect("a request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {key}").parse().expect("a header"),
    );
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("a timeout");
    tungstenite::client(request, stream).expect("a WebSocket").0
}

/// The events `socket` hears up to the `task.done` the test sends last, without it.
fn heard_until_done(socket: &mut tungstenite::WebSocket<TcpStream>) -> Vec<Value> {
    let mut heard = Vec::new();
    loop {
        if let Message::Text(text) = socket.read().expect("an event") {
            let event: Value = serde_json::from_str(&text).expect("JSON");
            if event["type"] == "task.done" {
                return heard;
            }
            heard.push(event);
        }
    }
}

fn done(lab: &Lab) {
    lab.node.send(
        Audience::Everyone,
        &Happening::TaskDone {
            task: "last".to_string(),
            state: "done".to_string(),
        },
    );
}

#[test]
fn hiding_for_oneself_changes_that_alone_of_the_persons_state() {
    let (lab, a, _, _) = lab("hidden-keeps-place");
    let ana = reader(&lab);
    let state_path = format!("/api/v1/items/{}/state", item_ref(&a));
    let put = lab.send_as(
        "PUT",
        &state_path,
        &ana,
        &json!({ "position_ms": 61000, "played": 2, "favourite": true, "rating": 4 }),
    );
    assert_eq!(put.status, 200, "{}", put.text());
    let hid = lab.send_as(
        "PUT",
        &format!("{state_path}/hidden"),
        &ana,
        &json!({ "hidden": true }),
    );
    assert_eq!(hid.status, 200, "{}", hid.text());
    let kept = lab.get_as(&state_path, Some(&ana), &[]).json();
    assert_eq!(kept["hidden"], true, "{kept}");
    assert_eq!(kept["position_ms"], 61000, "{kept}");
    assert_eq!(kept["played"], 2, "{kept}");
    assert_eq!(kept["favourite"], true, "{kept}");
    assert_eq!(kept["rating"], 4, "{kept}");
    assert_eq!(hid.json(), kept, "the answer is the whole state");
    assert!(!items(&lab, "", &ana).contains(&a));
    let extra = lab.send_as(
        "PUT",
        &format!("{state_path}/hidden"),
        &ana,
        &json!({ "hidden": true, "rating": 1 }),
    );
    assert_eq!(extra.status, 400, "{}", extra.text());
}

#[test]
fn a_place_is_written_alone_on_the_node_s_clock() {
    let (lab, a, _, _) = lab("place-alone");
    let ana = reader(&lab);
    lab.node.set_clock(Arc::new(|| 1_800_000_000));
    let state_path = format!("/api/v1/items/{}/state", item_ref(&a));
    let place = format!("{state_path}/place");
    let put = lab.send_as(
        "PUT",
        &state_path,
        &ana,
        &json!({ "position_ms": 61000, "played": 2, "favourite": true, "rating": 4,
                 "last_played": "2020-01-01T00:00:00Z" }),
    );
    assert_eq!(put.status, 200, "{}", put.text());
    let moved = lab.send_as("PUT", &place, &ana, &json!({ "position_ms": 5000 }));
    assert_eq!(moved.status, 200, "{}", moved.text());
    let kept = lab.get_as(&state_path, Some(&ana), &[]).json();
    assert_eq!(moved.json(), kept, "the answer is the whole state");
    assert_eq!(kept["position_ms"], 5000, "{kept}");
    assert_eq!(kept["last_played"], "2027-01-15T08:00:00Z", "{kept}");
    assert_eq!(kept["played"], 2, "{kept}");
    assert_eq!(kept["favourite"], true, "{kept}");
    assert_eq!(kept["rating"], 4, "{kept}");
    assert_eq!(kept["hidden"], false, "{kept}");
    let done = lab.send_as("PUT", &place, &ana, &json!({ "finished": true }));
    assert_eq!(done.status, 200, "{}", done.text());
    let done = done.json();
    assert_eq!(done["played"], 3, "{done}");
    assert_eq!(done["position_ms"], Value::Null, "{done}");
    assert_eq!(done["favourite"], true, "{done}");
    let unit = lab.send_as(
        "PUT",
        &place,
        &ana,
        &json!({ "unit": 7, "finished": false }),
    );
    assert_eq!(unit.json()["unit"], 7, "{}", unit.text());
    for refused in [
        json!({ "finished": true, "position_ms": 1 }),
        json!({ "finished": true, "unit": 1 }),
        json!({ "position_ms": 1, "rating": 1 }),
        json!({ "position_ms": 1, "last_played": "2020-01-01T00:00:00Z" }),
    ] {
        let answer = lab.send_as("PUT", &place, &ana, &refused);
        assert_eq!(answer.status, 400, "{refused}: {}", answer.text());
    }
    let unknown = format!("/api/v1/items/{}/state/place", item_ref("lab:lab:none"));
    let answer = lab.send_as("PUT", &unknown, &ana, &json!({ "position_ms": 1 }));
    assert_eq!(answer.status, 404, "{}", answer.text());
}

#[test]
fn a_listener_is_told_an_item_left_their_view_without_its_title() {
    let (lab, a, b, _) = lab("hidden-left");
    let ana = reader(&lab);
    let mut admin = listen(&lab, &lab.admin);
    let mut reader = listen(&lab, &ana);
    let hid = lab.put(&visibility_path(&b), &json!({ "visibility": "hidden" }));
    assert_eq!(hid.status, 200, "{}", hid.text());
    let mine = lab.send_as(
        "PUT",
        &format!("/api/v1/items/{}/state/hidden", item_ref(&a)),
        &ana,
        &json!({ "hidden": true }),
    );
    assert_eq!(mine.status, 200, "{}", mine.text());
    lab.node.send(
        Audience::Everyone,
        &Happening::ItemChanged { item: item_ref(&a) },
    );
    // Added out of view, it was never in it.
    lab.node.send(
        Audience::Everyone,
        &Happening::ItemAdded { item: item_ref(&b) },
    );
    done(&lab);
    let said = |events: Vec<Value>| -> Vec<(String, String)> {
        events
            .iter()
            .map(|e| {
                let mut keys: Vec<&str> = e
                    .as_object()
                    .expect("a map")
                    .keys()
                    .map(String::as_str)
                    .collect();
                keys.sort_unstable();
                assert_eq!(keys, ["item", "seq", "type"], "nothing but the ref: {e}");
                (
                    e["type"].as_str().expect("a type").to_string(),
                    e["item"].as_str().expect("a ref").to_string(),
                )
            })
            .collect()
    };
    let left = |id: &str| ("item.left".to_string(), item_ref(id));
    let changed = |id: &str| ("item.changed".to_string(), item_ref(id));
    assert_eq!(said(heard_until_done(&mut admin)), [left(&b), changed(&a)]);
    assert_eq!(said(heard_until_done(&mut reader)), [left(&b), left(&a)]);
}

#[test]
fn a_thousand_changes_reach_five_listeners_without_falling_behind() {
    const CHANGES: usize = 1000;
    let lab = Lab::with("hidden-many-listeners", &[("a.wav", &wav())]);
    let scanned = lab.ids("kind:track").remove(0);
    let ids: Vec<String> = (0..CHANGES).map(|n| format!("{scanned}.{n:04}")).collect();
    {
        let mut store = lab.node.store();
        let track = store.item(&scanned).expect("read").expect("the track");
        for id in &ids {
            store
                .put_item(&Item {
                    id: id.clone(),
                    ..track.clone()
                })
                .expect("an item");
        }
    }
    let hidden: Vec<String> = ids.iter().step_by(10).map(|id| item_ref(id)).collect();
    let set = lab.put(
        "/api/v1/visibility",
        &json!({ "items": hidden, "visibility": "hidden" }),
    );
    assert_eq!(set.status, 200, "{}", set.text());
    let mut sockets: Vec<_> = (0..5).map(|_| listen(&lab, &lab.admin)).collect();
    let started = std::time::Instant::now();
    // As a scan tells of what it changed: every change at once, from one thread.
    for id in &ids {
        lab.node.send(
            Audience::Everyone,
            &Happening::ItemChanged { item: item_ref(id) },
        );
    }
    done(&lab);
    let heard: Vec<Vec<Value>> = std::thread::scope(|scope| {
        let readers: Vec<_> = sockets
            .iter_mut()
            .map(|socket| scope.spawn(|| heard_until_done(socket)))
            .collect();
        readers
            .into_iter()
            .map(|r| r.join().expect("a listener"))
            .collect()
    });
    eprintln!(
        "{CHANGES} changes to 5 listeners, every event relayed in {:?}",
        started.elapsed()
    );
    for events in heard {
        let kinds = |kind: &str| events.iter().filter(|e| e["type"] == kind).count();
        assert_eq!(kinds("lagged"), 0, "fell behind");
        assert_eq!(kinds("item.changed"), CHANGES - hidden.len());
        assert_eq!(kinds("item.left"), hidden.len());
    }
}
