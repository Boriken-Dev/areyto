//! Queries over the API: a capture by kind and protocol with facet counts, its flow parts by
//! application, the map's clusters and the tiles: the online map by default, a file set up before it, the online map
//! off by one setting, and a tile's statuses and how long a browser keeps it.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_core::Store;
use core::sync::atomic::{AtomicUsize, Ordering};
use serde_json::json;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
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
    // The archive says how long a tile stays good, not a fixed hour.
    assert_eq!(tile.header("cache-control"), Some("private, max-age=86400"));
    assert_eq!(
        lab.get("/api/v1/tiles/areyto_tiles_pmtiles/1/0/0").status,
        404,
        "past the archive's zooms: no tile"
    );
    // The online map is still there, after the file the owner set up.
    let sets = sets["sets"].as_array().expect("sets").clone();
    assert!(
        sets.iter().any(|s| s["set"] == "areyto_tiles_xyz"),
        "{sets:?}"
    );
}

/// A tile service on this machine answering every request with a PNG fresh for ten minutes, and how many it was
/// asked.
fn tile_service() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = format!(
        "http://{}/{{z}}/{{x}}/{{y}}.png",
        listener.local_addr().expect("address")
    );
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                line.clear();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: max-age=600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                PNG.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(PNG);
        }
    });
    (address, asked)
}

#[test]
fn with_nothing_set_up_the_map_is_openstreetmaps() {
    let lab = Lab::empty("online");
    let sets = lab.get("/api/v1/tiles").json();
    let set = &sets["sets"][0];
    assert_eq!(set["set"], "areyto_tiles_xyz", "{sets}");
    assert_eq!(set["title"], "OpenStreetMap");
    assert_eq!(set["attribution"], "© OpenStreetMap contributors");
    assert_eq!(set["copyright"], "https://www.openstreetmap.org/copyright");
    assert_eq!(set["offline"], false);
    assert_eq!(set["max_zoom"], 19);
}

#[test]
fn the_online_map_answers_as_its_service_says_and_one_setting_takes_it_away() {
    let lab = Lab::empty("online-set");
    let (address, asked) = tile_service();
    let kept_in = lab.state.0.join("tiles");
    let put = lab.put(
        "/api/v1/providers/areyto_tiles_xyz/settings",
        &json!({ "address": address, "kept_in": kept_in.to_string_lossy() }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let tile = lab.get("/api/v1/tiles/areyto_tiles_xyz/3/2/1");
    assert_eq!(tile.status, 200, "{}", tile.text());
    assert_eq!(tile.body, PNG);
    let kept = tile.header("cache-control").expect("said");
    let seconds: u64 = kept
        .strip_prefix("private, max-age=")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("{kept}"));
    assert!((590..=600).contains(&seconds), "{kept}");
    assert_eq!(lab.get("/api/v1/tiles/areyto_tiles_xyz/20/0/0").status, 400);
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // A service nobody answers at: 502, and nothing kept is made up.
    let put = lab.put(
        "/api/v1/providers/areyto_tiles_xyz/settings",
        &json!({ "address": "http://127.0.0.1:9/{z}/{x}/{y}.png", "kept_mb": 0 }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    assert_eq!(lab.get("/api/v1/tiles/areyto_tiles_xyz/3/2/1").status, 502);

    // Off: no tile set, and the service is asked nothing more.
    let put = lab.put(
        "/api/v1/providers/areyto_tiles_xyz/settings",
        &json!({ "enabled": false, "address": address }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let sets = lab.get("/api/v1/tiles").json();
    assert!(
        !sets["sets"]
            .as_array()
            .expect("sets")
            .iter()
            .any(|s| s["set"] == "areyto_tiles_xyz"),
        "{sets}"
    );
    assert_eq!(lab.get("/api/v1/tiles/areyto_tiles_xyz/3/2/0").status, 404);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}
