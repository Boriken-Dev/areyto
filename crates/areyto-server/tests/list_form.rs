//! A list says what a list shows: its items leave out their chapters and their stream's tracks, unless it is asked
//! for them whole (`full=true`); an item's own page has all of it. What a person is going on with is a query of their
//! own state, latest first, however far down the catalog it is.

mod support;

use areyto_api::facets::{FacetValue, Selector};
use areyto_api::guatiao::{Timestamp, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::shape::{self, Shape, StreamShape, TocEntry, Track};
use areyto_core::state::UserState;
use areyto_core::{Item, Store as _};
use support::Lab;

fn film(id: &str) -> Item {
    Item::new(
        id,
        "video",
        "movie",
        Shape {
            stream: Some(StreamShape {
                tracks: vec![Track {
                    kind: shape::track::VIDEO.to_string(),
                    codec: Some("h264".to_string()),
                    ..Track::default()
                }],
                clock: shape::clock::MEDIA.to_string(),
                duration_ms: Some(7_200_000),
                ..StreamShape::default()
            }),
            toc: vec![TocEntry {
                label: "Opening".to_string(),
                selector: Some(Selector::time(0, Some(60_000))),
                ..TocEntry::default()
            }],
            ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
        },
    )
}

fn person(lab: &Lab) -> String {
    let who = lab
        .node
        .access
        .by_key(&lab.admin)
        .expect("people")
        .expect("the admin");
    format!("person:{}", who.person)
}

#[test]
fn a_list_leaves_out_chapters_and_tracks_and_a_page_has_them() {
    let lab = Lab::empty("list-form");
    lab.node.store().put_item(&film("f1")).expect("an item");
    for path in ["/api/v1/items", "/api/v1/items?q=type:video"] {
        let listed = lab.get(path).json();
        let item = &listed["items"][0];
        assert_eq!(item["id"], "f1", "{listed}");
        let toc = &item["shape"]["toc"];
        assert!(toc.is_null() || toc == &serde_json::json!([]), "{item}");
        let tracks = &item["shape"]["stream"]["tracks"];
        assert!(
            tracks.is_null() || tracks == &serde_json::json!([]),
            "{item}"
        );
        assert_eq!(item["shape"]["stream"]["duration_ms"], 7_200_000, "{item}");
    }
    let whole = lab.get("/api/v1/items?full=true").json();
    assert_eq!(whole["items"][0]["shape"]["toc"][0]["label"], "Opening");
    assert_eq!(
        whole["items"][0]["shape"]["stream"]["tracks"][0]["codec"],
        "h264"
    );
    let reference = support::item_ref("f1");
    let page = lab.get(&format!("/api/v1/items/{reference}")).json();
    assert_eq!(
        page["item"]["shape"]["toc"][0]["label"], "Opening",
        "{page}"
    );
    assert_eq!(
        page["item"]["shape"]["stream"]["tracks"][0]["codec"],
        "h264"
    );
    assert_eq!(page["chapters"][0]["title"], "Opening");
}

#[test]
fn going_on_is_a_query_of_the_persons_state_latest_first() {
    let lab = Lab::empty("list-going");
    let me = person(&lab);
    {
        let mut store = lab.node.store();
        for n in 0..250 {
            store.put_item(&film(&format!("f{n:03}"))).expect("an item");
        }
        for (id, at) in [("f240", 300), ("f003", 100), ("f120", 200)] {
            store
                .put_user_state(&UserState {
                    person: me.clone(),
                    item: id.to_string(),
                    position_ms: Some(1_000),
                    last_played: Some(Timestamp::from_unix(1_800_000_000 + at, 0).expect("a time")),
                    ..UserState::default()
                })
                .expect("a state");
        }
    }
    let going = lab
        .get("/api/v1/items?q=state:going&sort=played&limit=24")
        .json();
    let ids: Vec<&str> = going["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["id"].as_str().expect("an id"))
        .collect();
    assert_eq!(ids, ["f240", "f120", "f003"], "{going}");
    assert_eq!(going["items"][0]["state"]["position_ms"], 1_000);
    let hidden = lab.request(
        "PUT",
        &format!("/api/v1/items/{}/state/hidden", support::item_ref("f120")),
        Some(&lab.admin),
        &[],
        &serde_json::json!({"hidden": true}),
    );
    assert_eq!(hidden.status, 200, "{}", hidden.text());
    let going = lab.get("/api/v1/items?q=state:going&sort=played").json();
    assert_eq!(going["total"], 2, "{going}");
    assert_eq!(lab.get("/api/v1/items?sort=newest").status, 400);
}

/// The values a page offers to filter by come when asked for, the commonest of each facet and none that is a text to
/// read: a catalog of titles and summaries would otherwise send every one of them with every page.
#[test]
fn filter_values_come_when_asked_the_commonest_first_and_no_long_texts() {
    let lab = Lab::empty("list-counts");
    let long = "A film about a long journey. ".repeat(20);
    {
        let mut store = lab.node.store();
        for n in 0..260 {
            let id = format!("f{n:03}");
            store.put_item(&film(&id)).expect("an item");
            let value = |facet: &str, value: &str| FacetValue {
                facet: facet.to_string(),
                value: Value::from(value),
                ..FacetValue::default()
            };
            store
                .write_layer(
                    &id,
                    "enricher:test",
                    &Enrichment {
                        facets: vec![
                            value("genre", if n % 3 == 0 { "drama" } else { "comedy" }),
                            value("name", &format!("Film {n:03}")),
                            value("about", &format!("{long}{n}")),
                        ],
                        ..Enrichment::default()
                    },
                )
                .expect("a layer");
        }
    }
    let plain = lab.get("/api/v1/items?limit=1").json();
    assert_eq!(plain["counts"], serde_json::json!([]), "{plain}");
    let asked = lab.get("/api/v1/items?limit=1&counts=true").json();
    let of = |facet: &str| -> Vec<(String, u64)> {
        asked["counts"]
            .as_array()
            .expect("counts")
            .iter()
            .filter(|c| c["facet"] == facet)
            .map(|c| {
                (
                    c["value"].as_str().expect("a value").to_string(),
                    c["count"].as_u64().expect("a count"),
                )
            })
            .collect()
    };
    assert_eq!(
        of("genre"),
        [("comedy".to_string(), 173), ("drama".to_string(), 87)]
    );
    assert_eq!(of("name").len(), 200, "the most values of a facet");
    assert!(of("about").is_empty(), "a text is not a filter");
}
