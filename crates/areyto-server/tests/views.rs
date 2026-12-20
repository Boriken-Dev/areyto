//! What the app draws its views from: the content types loaded (card shapes, list columns, facet titles), the
//! timeline's histogram, the graph of a query's items and the lines between placed hosts on the map. Each answers in
//! JSON and Guatiao's wire encoding alike, answers an empty set as empty, and refuses a person without `list`.

mod support;

use areyto_api::facets::{Entity, Relation};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_api::time::TimeValue;
use areyto_core::Store;
use support::{Lab, both_formats};

/// A key whose groups hold no right.
fn nobody(lab: &Lab) -> String {
    lab.node
        .access
        .add_key("nobody", &["nobody"])
        .expect("a key")
}

fn time(start: &str, end: Option<&str>) -> TimeValue {
    TimeValue {
        start: start.parse().expect("a time"),
        end: end.map(|e| e.parse().expect("a time")),
        reason: names::time_reason::PUBLISHED.to_string(),
        precision: names::precision::SECOND.to_string(),
        tz: None,
        source: String::new(),
    }
}

fn host(id: &str) -> Entity {
    Entity {
        id: id.to_string(),
        kind: names::entity::HOST.to_string(),
        label: id.to_string(),
        ..Entity::default()
    }
}

fn placed(entity: &str, lat: f64, lon: f64) -> PlaceValue {
    PlaceValue {
        reason: names::place_reason::HOST.to_string(),
        geometry: Geometry::point(lat, lon),
        entity: Some(entity.to_string()),
        ..PlaceValue::default()
    }
}

/// Two captures: the first a span over two months between two placed hosts that talked, the second an instant; the
/// times are `published`, apart from the times the captures carry of their own.
fn lab(name: &str) -> (Lab, Vec<String>) {
    let lab = Lab::with(
        name,
        &[
            ("one.pcap", &support::capture(true)),
            ("two.pcap", &support::capture(false)),
        ],
    );
    let ids = lab.ids("kind:capture");
    assert_eq!(ids.len(), 2);
    let first = Enrichment {
        entities: vec![host("host:a"), host("host:b")],
        relations: vec![Relation {
            from: "host:a".to_string(),
            to: "host:b".to_string(),
            kind: names::relation::TALKED_TO.to_string(),
            weight: Some(1500.0),
            ..Relation::default()
        }],
        places: vec![placed("host:a", 18.4, -66.1), placed("host:b", 35.7, 139.7)],
        times: vec![time("2024-11-20T00:00:00Z", Some("2024-12-02T00:00:00Z"))],
        ..Enrichment::default()
    };
    let second = Enrichment {
        times: vec![time("2026-03-01T12:00:00Z", None)],
        ..Enrichment::default()
    };
    for (id, layer) in ids.iter().zip([first, second]) {
        lab.node
            .store()
            .write_layer(id, "person:test", &layer)
            .expect("a layer");
    }
    (lab, ids)
}

#[test]
fn the_types_are_each_content_type_as_it_describes_itself() {
    let lab = Lab::empty("types");
    let body = both_formats(&lab, "/api/v1/types", &lab.admin, 200);
    let types = body["types"].as_array().expect("types");
    let ids: Vec<&str> = types.iter().filter_map(|t| t["id"].as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "by id");
    let pcap = types
        .iter()
        .find(|t| t["id"] == "pcap")
        .unwrap_or_else(|| panic!("the capture type: {body}"));
    let kind = pcap["item_kinds"]
        .as_array()
        .and_then(|k| k.iter().find(|k| k["id"] == "capture"))
        .unwrap_or_else(|| panic!("its capture kind: {pcap}"));
    assert_eq!(
        kind["list_columns"],
        serde_json::json!(["link_type", "packets"]),
        "{kind}"
    );
    assert_eq!(kind["card"], "wide", "{kind}");
    assert!(kind["shape"].is_object(), "{kind}");
    assert!(
        pcap["facets"].as_array().is_some_and(|f| f
            .iter()
            .any(|f| f["id"] == "packets" && f["title"] == "Packets")),
        "{pcap}"
    );
    assert_eq!(
        lab.get_as("/api/v1/types", Some(&nobody(&lab)), &[]).status,
        403
    );
    assert_eq!(lab.get_as("/api/v1/types", None, &[]).status, 401);
}

#[test]
fn the_timeline_counts_each_item_once_per_bucket_its_times_touch() {
    let (lab, _) = lab("timeline");
    let years = both_formats(
        &lab,
        "/api/v1/timeline?q=kind:capture&reason=published",
        &lab.admin,
        200,
    );
    assert_eq!(years["unit"], "year");
    assert_eq!(
        years["buckets"],
        serde_json::json!([{"label": "2024", "count": 1}, {"label": "2026", "count": 1}]),
        "{years}"
    );
    let months = lab
        .get("/api/v1/timeline?q=kind:capture&unit=month&reason=published")
        .json();
    assert_eq!(months["unit"], "month");
    assert_eq!(
        months["buckets"],
        serde_json::json!([
            {"label": "2024-11", "count": 1},
            {"label": "2024-12", "count": 1},
            {"label": "2026-03", "count": 1}
        ]),
        "{months}"
    );
    let other = both_formats(&lab, "/api/v1/timeline?reason=aired", &lab.admin, 200);
    assert_eq!(other["buckets"], serde_json::json!([]), "{other}");
    let empty = both_formats(&lab, "/api/v1/timeline?q=kind:nothing", &lab.admin, 200);
    assert_eq!(empty["buckets"], serde_json::json!([]), "{empty}");
    assert_eq!(lab.get("/api/v1/timeline?unit=fortnight").status, 400);
    assert_eq!(
        lab.get_as("/api/v1/timeline", Some(&nobody(&lab)), &[])
            .status,
        403
    );
}

#[test]
fn the_graph_is_the_relations_of_the_querys_items_and_the_entities_they_name() {
    let (lab, _) = lab("graph");
    let graph = both_formats(&lab, "/api/v1/graph?q=kind:capture", &lab.admin, 200);
    let edges = graph["edges"].as_array().expect("edges");
    assert!(
        edges.iter().any(|e| e["from"] == "host:a"
            && e["to"] == "host:b"
            && e["kind"] == "talked_to"
            && e["weight"] == 1500.0),
        "{graph}"
    );
    let nodes = graph["nodes"].as_array().expect("nodes");
    for id in ["host:a", "host:b"] {
        assert!(
            nodes.iter().any(|n| n["id"] == id && n["type"] == "host"),
            "{id}: {graph}"
        );
    }
    let empty = both_formats(&lab, "/api/v1/graph?q=kind:nothing", &lab.admin, 200);
    assert_eq!(empty, serde_json::json!({"nodes": [], "edges": []}));
    assert_eq!(
        lab.get_as("/api/v1/graph", Some(&nobody(&lab)), &[]).status,
        403
    );
}

#[test]
fn the_map_answers_lines_between_placed_hosts_beside_its_clusters() {
    let (lab, _) = lab("lines");
    let map = both_formats(&lab, "/api/v1/map?zoom=2", &lab.admin, 200);
    assert!(map["clusters"].is_array(), "{map}");
    let lines = map["lines"].as_array().expect("lines");
    assert_eq!(lines.len(), 1, "{map}");
    let line = &lines[0];
    assert_eq!(line["from"], "host:a");
    assert_eq!(line["to"], "host:b");
    assert_eq!(line["bytes"], 1500);
    assert_eq!(line["items"], 1);
    assert_eq!(line["from_point"]["lat"], 18.4);
    assert_eq!(line["to_point"]["lon"], 139.7);
    // A box holding one of the hosts keeps the item, so its line too; one holding neither has none.
    let near = lab.get("/api/v1/map?zoom=2&box=-70,15,-60,20").json();
    assert_eq!(near["lines"].as_array().map(Vec::len), Some(1), "{near}");
    let far = both_formats(&lab, "/api/v1/map?zoom=2&box=0,0,10,10", &lab.admin, 200);
    assert_eq!(far["lines"], serde_json::json!([]), "{far}");
    assert_eq!(far["clusters"], serde_json::json!([]), "{far}");
    assert_eq!(
        lab.get_as("/api/v1/map?zoom=2", Some(&nobody(&lab)), &[])
            .status,
        403
    );
}
