//! Queries over the API: a capture by kind and protocol with facet counts, its flow parts by
//! application, the map's clusters and the tiles.

mod support;

use areyto_api::kinds::enricher::Enrichment;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_core::Store;
use serde_json::json;
use support::Lab;

#[test]
fn a_capture_answers_by_kind_and_protocol_with_facet_counts() {
    let lab = Lab::with("protocol", &[("one.pcap", &support::capture(true))]);
    let answer = lab.get(&format!(
        "/api/v1/items?counts=true&q={}",
        support::escape("kind:capture protocol:under:eth/ipv4/tcp")
    ));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    let ids: Vec<&str> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert_eq!(ids.len(), 1, "{body}");
    assert!(ids[0].ends_with("one.pcap"), "{body}");
    assert!(
        body["counts"]
            .as_array()
            .expect("counts")
            .iter()
            .any(|c| c["facet"] == "protocol" && c["count"].as_u64() >= Some(1)),
        "{body}"
    );
}

#[test]
fn flow_parts_answer_by_application_and_a_rerun_removes_a_flow_that_went() {
    let lab = Lab::with("flows", &[("one.pcap", &support::capture(true))]);
    let parts = lab.ids("part:exists");
    assert_eq!(parts.len(), 2, "one part per flow: {parts:?}");
    // The whole carries every flow's application; among the parts only the DNS flow's.
    let dns = lab.ids("application:dns part:exists");
    assert_eq!(dns.len(), 1, "{dns:?}");
    assert!(parts.contains(&dns[0]));
    let whole = lab.ids("kind:capture");
    assert!(lab.ids("application:dns").contains(&whole[0]));
    let item = lab
        .get(&format!("/api/v1/items/{}", support::item_ref(&dns[0])))
        .json();
    assert_eq!(item["item"]["parent"], whole[0].as_str(), "{item}");
    // The same file without the DNS query: its flow part goes, the other stays.
    lab.media.file("one.pcap", &support::capture(false));
    std::thread::sleep(core::time::Duration::from_millis(1100));
    lab.media.file("one.pcap", &support::capture(false));
    lab.scan();
    let after = lab.ids("part:exists");
    assert_eq!(after.len(), 1, "{after:?}");
    assert!(!after.contains(&dns[0]));
    assert!(lab.ids("application:dns part:exists").is_empty());
}

#[test]
fn the_map_answers_clusters_for_a_box_and_zoom() {
    let lab = Lab::with(
        "map",
        &[
            ("one.pcap", &support::capture(true)),
            ("two.pcap", &support::capture(false)),
        ],
    );
    let ids = lab.ids("kind:capture");
    assert_eq!(ids.len(), 2);
    // One capture seen in Puerto Rico, the other in Tokyo: different cells at zoom 2.
    for (id, places) in ids
        .iter()
        .zip([vec![(18.4, -66.1), (18.5, -66.0)], vec![(35.7, 139.7)]])
    {
        let mut layer = Enrichment::default();
        for (lat, lon) in places {
            layer.places.push(PlaceValue {
                reason: "host".to_string(),
                geometry: Geometry::point(lat, lon),
                ..PlaceValue::default()
            });
        }
        lab.node
            .store()
            .write_layer(id, "person:test", &layer)
            .expect("places");
    }
    let answer = lab.get("/api/v1/map?zoom=2&box=-70,15,-60,20");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let clusters = answer.json()["clusters"]
        .as_array()
        .expect("clusters")
        .clone();
    assert_eq!(clusters.len(), 1, "{clusters:?}");
    assert_eq!(clusters[0]["count"], 1, "one item, however many places");
    let everywhere = lab.get("/api/v1/map?zoom=2").json();
    assert_eq!(
        everywhere["clusters"].as_array().map(Vec::len),
        Some(2),
        "{everywhere}"
    );
    assert_eq!(lab.get("/api/v1/map?zoom=99").status, 400);
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe world at zoom 0";

#[test]
fn tile_zero_is_the_archives_tile() {
    let lab = Lab::empty("tiles");
    let tile = "/api/v1/tiles/areyto_tiles_pmtiles/0/0/0";
    assert_eq!(lab.get(tile).status, 404);
    let path = lab.media.0.join("world.pmtiles");
    let mut writer = pmtiles::PmTilesWriter::new(pmtiles::TileType::Png)
        .min_zoom(0)
        .max_zoom(0)
        .create(std::fs::File::create(&path).expect("a file"))
        .expect("a writer");
    writer
        .add_tile(pmtiles::TileCoord::new(0, 0, 0).expect("a coordinate"), PNG)
        .expect("a tile");
    writer.finalize().expect("an archive");
    let put = lab.put(
        "/api/v1/providers/areyto_tiles_pmtiles/settings",
        &json!({ "path": path.to_string_lossy() }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let sets = lab.get("/api/v1/tiles").json();
    assert_eq!(sets["sets"][0]["set"], "areyto_tiles_pmtiles", "{sets}");
    assert!(sets["sets"][0]["attribution"].is_string(), "{sets}");
    let tile = lab.get(tile);
    assert_eq!(tile.status, 200, "{}", tile.text());
    assert_eq!(tile.body, PNG);
    assert_eq!(tile.header("content-type"), Some("image/png"));
}
