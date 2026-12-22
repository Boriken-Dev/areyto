//! Every model the store keeps is read back as it was written, field for field: once with every optional field filled
//! (text that is not ASCII, numbers at the ends of their range, structured payloads) and once with every one left
//! empty. Runs on the backend the run chose (`AREYTO_TEST_POSTGRES_URL`).
//!
//! What no reader answers whole is checked through what reads it: times through the histogram and `during`, entities
//! and relations through the graph, the leases table through its holder.

mod common;

use core::time::Duration;

use areyto_api::facets::{Anchor, Entity, FacetDef, FacetValue, Part, Relation, Selector};
use areyto_api::guatiao::{List, Map, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::{ArtRef, GroupKey, IconRef, ItemRef, Person, Record};
use areyto_api::names;
use areyto_api::place::{BBox, Geometry, PlaceName, PlaceValue, Point, TrackPoint};
use areyto_api::shape::{
    LiveShape, Position, SequenceShape, SetRef, Shape, StreamShape, TocEntry, Track, UnitFlags,
    clock, direction, layout, spreads, structure, temporality, track, unit,
};
use areyto_api::time::TimeValue;
use areyto_core::collections::Collection;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::model::SourceRef;
use areyto_core::nodes::{Interface, Needs, Node};
use areyto_core::pair::{MetaLink, link_state};
use areyto_core::play::AuditLine;
use areyto_core::playlists::{Playlist, PlaylistEntry};
use areyto_core::profile::DeviceLimit;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::registry::Providers;
use areyto_core::state::UserState;
use areyto_core::store::{AccessChange, EntryRow};
use areyto_core::{DbStore, Error, Item, LayerWrite, PartOf, Store, parts, times};
use common::*;

/// A metadata provider's layer.
const SIDECAR: &str = "metadata:sidecar";

/// Text no ASCII-only or quote-naive column would keep: accents, CJK, an emoji, both quotes, `LIKE`'s wildcards.
const AWKWARD: &str = "Café — 東京 🦊 \"double\" 'single' 50%_off \\ end";

fn float(f: f64) -> Value {
    Value::try_from(f).expect("a finite number")
}

fn map(entries: Vec<(&str, Value)>) -> Map {
    let mut map = Map::new();
    for (key, value) in entries {
        map.set(key, value);
    }
    map
}

/// A value with every kind Guatiao has, nested.
fn payload() -> Value {
    let mut list = List::new();
    list.push("eth/ipv4/tcp");
    list.push(-7_i64);
    list.push(float(2.5));
    list.push(Value::null());
    list.push(map(vec![("deep", Value::from(true))]));
    map(vec![
        ("text", Value::from(AWKWARD)),
        ("empty", Value::from("")),
        ("min", Value::from(i64::MIN)),
        ("max", Value::from(u64::MAX)),
        ("float", float(0.1)),
        ("flag", Value::from(false)),
        ("null", Value::null()),
        ("bytes", Value::from(vec![0_u8, 255, 10, 13])),
        (
            "when",
            at("2026-12-05T10:11:12.5Z").to_value().expect("a time"),
        ),
        ("list", list.into()),
        ("map", map(vec![("k", Value::from("v"))]).into()),
    ])
    .into()
}

fn item_ref() -> ItemRef {
    ItemRef {
        id: "lib:group:mock:mockseries:s".to_string(),
        source: Some("mem".to_string()),
        key: Some("s".to_string()),
        content_type: Some("mock".to_string()),
        item_kind: Some("mockseries".to_string()),
        ..ItemRef::default()
    }
}

fn full_position() -> Position {
    Position {
        set: SetRef {
            item: Some(item_ref()),
            group: Some(GroupKey {
                kind: "mockseries".to_string(),
                key: "red fox".to_string(),
                title: AWKWARD.to_string(),
                index: Some("2".to_string()),
                within: None,
            }),
        },
        axis: names::axis::ISSUE.to_string(),
        index: "12.1".to_string(),
        label: Some("Annual 1".to_string()),
        of: Some(u32::MAX),
    }
}

fn full_shape() -> Shape {
    Shape {
        sequence: Some(SequenceShape {
            unit: unit::PAGE.to_string(),
            count: Some(24),
            layout: layout::REFLOWABLE.to_string(),
            direction: direction::RTL.to_string(),
            spreads: spreads::PAIRS_AFTER_COVER.to_string(),
            units: vec![UnitFlags {
                index: 0,
                double: true,
                cover: true,
                blank: true,
            }],
            start: 1,
        }),
        stream: Some(StreamShape {
            tracks: vec![Track {
                kind: track::PACKETS.to_string(),
                format: Some("pcap".to_string()),
                codec: Some("ethernet".to_string()),
                detail: map(vec![("link", Value::from(1_i64))]),
            }],
            clock: clock::WALL.to_string(),
            start_wall: Some(at("2026-12-05T10:00:00.250000001Z")),
            duration_ms: Some(u64::MAX),
        }),
        live: Some(LiveShape {
            window_ms: Some(60_000),
            latency_ms: Some(0),
        }),
        toc: vec![TocEntry {
            label: AWKWARD.to_string(),
            unit_index: 3,
            selector: Some(Selector::time(u64::MAX - 1, None)),
        }],
        ..Shape::new(temporality::LIVE, structure::SEQUENCE)
    }
}

fn full_icon() -> IconRef {
    IconRef {
        symbol: Some("book".to_string()),
        art: Some(ArtRef {
            kind: names::art::COVER.to_string(),
            key: "cover.jpg".to_string(),
            url: Some("https://example.com/c.jpg?a=1&b=2".to_string()),
            provider: Some("sidecar".to_string()),
            edge: None,
        }),
        svg: Some("<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_string()),
    }
}

/// An item with every field filled, a part of `parent` in `layer`.
fn full_item(id: &str, parent: &str, layer: &str) -> Item {
    Item {
        id: id.to_string(),
        content_type: "mock".to_string(),
        item_kind: "mockbook".to_string(),
        shape: full_shape(),
        title: Some(AWKWARD.to_string()),
        library: Some("lib".to_string()),
        parent: Some(parent.to_string()),
        part_of: Some(PartOf {
            layer: layer.to_string(),
            key: "1".to_string(),
            selector: Selector::units(0, 3),
        }),
        source: Some(SourceRef {
            source: "mem".to_string(),
            key: "books/a b.cbz".to_string(),
            stamp: "2026-12-05T10:00:00Z/123".to_string(),
        }),
        format: Some("application/vnd.comicbook+zip".to_string()),
        hash: Some("sha256:00ff".to_string()),
        icon: Some(full_icon()),
        positions: vec![full_position(), Position::default()],
        art: vec!["poster".to_string(), AWKWARD.to_string()],
    }
}

/// An item with nothing but its id.
fn empty_item(id: &str) -> Item {
    Item {
        id: id.to_string(),
        ..Item::default()
    }
}

fn full_anchor() -> Anchor {
    Anchor {
        kind: names::anchor::TEXT.to_string(),
        unit: Some(u32::MAX),
        x: Some(0.1),
        y: Some(0.2),
        w: Some(0.3),
        h: Some(0.4),
        start_ms: Some(u64::MAX),
        end_ms: Some(0),
        first: Some(1),
        last: Some(u64::MAX - 1),
        key: Some("udp 10.0.0.1:53 10.0.0.2:50000".to_string()),
        start: Some(0),
        end: Some(u32::MAX),
    }
}

fn full_value(facet: &str, value: Value) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value,
        confidence: Some(100),
        // Replaced by the layer's source when written.
        source: "ignored".to_string(),
        node: Some("node-a".to_string()),
        anchor: Some(full_anchor()),
        at: Some(at("2026-12-05T10:11:12.500000001Z")),
        model: Some("mock@1.2.3".to_string()),
    }
}

fn full_time() -> TimeValue {
    TimeValue {
        start: at("2026-12-05T10:00:00.500000001Z"),
        end: Some(at("2026-12-06T10:00:00.999999999Z")),
        reason: names::time_reason::CAPTURED.to_string(),
        precision: names::precision::DAY.to_string(),
        tz: Some("America/Puerto_Rico".to_string()),
        source: "ignored".to_string(),
    }
}

fn full_place() -> PlaceValue {
    PlaceValue {
        geometry: Geometry {
            point: Some(Point {
                lat: -33.868_8,
                lon: 151.209_3,
                alt: Some(-12.5),
            }),
            ..Geometry::point(0.0, 0.0)
        },
        reason: names::place_reason::TAKEN_AT.to_string(),
        accuracy_m: Some(3.5),
        name: Some(PlaceName {
            country: Some("AU".to_string()),
            region: Some("NSW".to_string()),
            locality: Some("Sydney".to_string()),
            label: Some(AWKWARD.to_string()),
        }),
        via: "exif".to_string(),
        entity: Some("10.0.0.1".to_string()),
    }
}

fn full_part() -> Part {
    Part {
        key: "3".to_string(),
        title: AWKWARD.to_string(),
        item_kind: "mockscene".to_string(),
        selector: Selector::time(1_000, Some(2_000)),
        positions: vec![full_position()],
        facets: vec![full_value("mood", Value::from("calm"))],
        times: vec![full_time()],
    }
}

fn full_record() -> Record {
    Record {
        fields: map(vec![
            ("title", Value::from(AWKWARD)),
            ("year", Value::from(2026_i64)),
            ("payload", payload()),
        ]),
        ids: map(vec![
            ("isbn", Value::from("978-0")),
            ("tmdb", Value::from(42_i64)),
        ]),
        people: vec![
            Person {
                name: "Ana Núñez".to_string(),
                role: "cast".to_string(),
                character: Some("Zorro".to_string()),
                ids: map(vec![("imdb", Value::from("nm1"))]),
            },
            Person::default(),
        ],
        positions: vec![full_position()],
        times: vec![full_time()],
        places: vec![full_place()],
        parts: vec![full_part(), Part::default()],
        artwork: vec![
            ArtRef {
                kind: names::art::POSTER.to_string(),
                key: "poster.jpg".to_string(),
                url: Some("https://example.com/p.jpg".to_string()),
                provider: Some("online".to_string()),
                edge: None,
            },
            ArtRef::default(),
        ],
        children: vec![map(vec![("title", Value::from("one"))]), Map::new()],
        own: Vec::new(),
    }
}

fn full_needs() -> Needs {
    Needs {
        devices: vec!["npu".to_string(), "gpu:1".to_string()],
        source: Some("mem".to_string()),
        interface: Some("eth0".to_string()),
        network: Some("10.0.0.0/8".to_string()),
        converter: Some("pcap-to-text".to_string()),
        service: Some("tmdb".to_string()),
    }
}

fn full_job(item: &str, job_state: &str) -> Job {
    Job {
        id: 0,
        item: item.to_string(),
        task: "enricher:labels".to_string(),
        device: Some("npu:0".to_string()),
        state: job_state.to_string(),
        priority: priority::PERSON,
        attempts: 7,
        model_version: Some("2026.12".to_string()),
        reason: Some(AWKWARD.to_string()),
        needs: full_needs(),
        requires: vec!["enricher:faces".to_string(), "hash".to_string()],
        node: Some("node-a".to_string()),
        lease_until: Some(1_766_000_000_123),
        not_before: Some(1_766_000_000_456),
    }
}

fn empty_job(item: &str, job_state: &str) -> Job {
    Job {
        item: item.to_string(),
        state: job_state.to_string(),
        ..Job::default()
    }
}

fn full_node(id: &str) -> Node {
    Node {
        id: id.to_string(),
        devices: vec![
            DeviceLimit {
                device: "cpu".to_string(),
                concurrency: 8,
            },
            DeviceLimit {
                device: "npu:0".to_string(),
                concurrency: 1,
            },
        ],
        sources: vec!["mem".to_string(), "s3".to_string()],
        interfaces: vec![
            Interface {
                name: "eth0".to_string(),
                networks: vec!["10.0.0.0/8".to_string(), "fd00::/8".to_string()],
            },
            Interface::default(),
        ],
        networks: vec!["192.168.0.0/16".to_string()],
        converters: vec!["pcap-to-text".to_string()],
        seen: Some(5),
        services: vec!["tmdb".to_string(), "emby".to_string()],
    }
}

fn layer_of(store: &DbStore, item: &str) -> Vec<FacetValue> {
    store.values(item).expect("values")
}

/// What `values` answers for `written` from `source`: the source set, ordered by facet.
fn as_stored(written: &[FacetValue], source: &str) -> Vec<FacetValue> {
    let mut stored: Vec<FacetValue> = written
        .iter()
        .map(|v| FacetValue {
            source: source.to_string(),
            ..v.clone()
        })
        .collect();
    stored.sort_by(|a, b| a.facet.cmp(&b.facet));
    stored
}

fn every(term: Term) -> Query {
    Query {
        all: vec![term],
        ..Query::default()
    }
}

#[test]
fn an_item_keeps_every_field_and_one_with_none_keeps_none() {
    let mut s = store();
    let full = full_item("lib:mem:full", "lib:group:x", ENRICHER);
    let empty = empty_item("lib:mem:empty");
    s.put_item(&full).expect("the full item");
    s.put_item(&empty).expect("the empty item");
    assert_eq!(s.item(&full.id).expect("read"), Some(full.clone()));
    assert_eq!(s.item(&empty.id).expect("read"), Some(empty.clone()));
    assert_eq!(s.item("lib:mem:none").expect("read"), None);

    let replaced = Item {
        title: None,
        positions: Vec::new(),
        ..full.clone()
    };
    s.put_item(&replaced).expect("replaced");
    assert_eq!(s.item(&full.id).expect("read"), Some(replaced));
}

#[test]
fn an_item_in_a_container_keeps_its_parent_and_outlives_it() {
    let mut s = store();
    let container = Item {
        title: Some("Series".to_string()),
        ..item("lib:group:mock:mockseries:s")
    };
    let child = Item {
        parent: Some(container.id.clone()),
        ..item("lib:mem:s1")
    };
    s.put_item(&container).expect("the container");
    s.put_item(&child).expect("the child");
    assert_eq!(s.item(&child.id).expect("read"), Some(child.clone()));
    assert!(
        s.parts(&container.id).expect("parts").is_empty(),
        "a child is not a part"
    );
    s.remove_item(&container.id).expect("removed");
    assert_eq!(s.item(&container.id).expect("read"), None);
    assert_eq!(
        s.item(&child.id).expect("read"),
        Some(child),
        "only parts go with their whole"
    );
}

#[test]
fn a_part_keeps_every_field_its_layer_and_its_values() {
    let mut s = store();
    add(&mut s, &["whole"]);
    let full = full_item("whole#enricher:cutter#1", "whole", "enricher:cutter");
    let empty = Item {
        part_of: Some(PartOf {
            layer: "enricher:cutter".to_string(),
            ..PartOf::default()
        }),
        parent: Some("whole".to_string()),
        ..empty_item("whole#enricher:cutter#")
    };
    let values = vec![
        full_value("mood", Value::from("calm")),
        full_value("bpm", Value::from(120_i64)),
    ];
    let full_layer = Enrichment {
        facets: values.clone(),
        times: vec![full_time()],
        places: vec![full_place()],
        ..Enrichment::default()
    };
    let new = s
        .put_parts(
            "whole",
            "enricher:cutter",
            &[
                (full.clone(), full_layer.clone()),
                (empty.clone(), Enrichment::default()),
            ],
        )
        .expect("the parts");
    assert_eq!(new, [full.id.clone(), empty.id.clone()]);
    let mut parts = s.parts("whole").expect("parts");
    parts.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(parts, [empty.clone(), full.clone()]);
    assert_eq!(s.item(&full.id).expect("read"), Some(full.clone()));
    assert_eq!(
        layer_of(&s, &full.id),
        as_stored(&values, "enricher:cutter")
    );
    assert_eq!(s.places(&full.id).expect("places"), [full_place()]);
    assert!(layer_of(&s, &empty.id).is_empty());
    assert_eq!(
        s.query(&every(Term::new(field::PART, op::EQ, "enricher:cutter")))
            .expect("a query")
            .ids,
        [empty.id.clone(), full.id.clone()]
    );

    let again = s
        .put_parts("whole", "enricher:cutter", &[(full.clone(), full_layer)])
        .expect("the parts again");
    assert!(again.is_empty(), "nothing new: {again:?}");
    assert_eq!(
        s.item(&empty.id).expect("read"),
        None,
        "a part no longer reported goes"
    );
    s.put_parts("whole", "enricher:cutter", &[])
        .expect("no parts");
    assert!(s.parts("whole").expect("parts").is_empty());
    assert!(layer_of(&s, &full.id).is_empty());
    assert!(s.places(&full.id).expect("places").is_empty());
}

#[test]
fn entries_keep_every_field_and_are_replaced_by_key() {
    let mut s = store();
    let full = EntryRow {
        source: "mem".to_string(),
        key: AWKWARD.to_string(),
        stamp: "2026-12-05T10:00:00Z/123".to_string(),
        item: Some("lib:mem:a".to_string()),
        gone: Some(i64::MAX),
    };
    let empty = EntryRow {
        source: "mem".to_string(),
        key: String::new(),
        ..EntryRow::default()
    };
    let elsewhere = EntryRow {
        source: "s3".to_string(),
        key: "a".to_string(),
        ..EntryRow::default()
    };
    for entry in [&full, &empty, &elsewhere] {
        s.put_entry(entry).expect("an entry");
    }
    assert_eq!(
        s.entries("mem").expect("entries"),
        [empty.clone(), full.clone()]
    );
    assert_eq!(s.entries("s3").expect("entries"), [elsewhere]);
    let gone = EntryRow {
        gone: Some(-1),
        item: None,
        ..full.clone()
    };
    s.put_entry(&gone).expect("replaced");
    assert_eq!(s.entries("mem").expect("entries"), [empty, gone]);
}

/// `record` written whole as a layer writes it: its times and places are the layer's, its parts made items.
fn layer_write(record: &Record, whole: &Item, layer: &str) -> LayerWrite {
    LayerWrite {
        record: Some(record.clone()),
        layer: Enrichment {
            times: record.times.clone(),
            places: record.places.clone(),
            ..Enrichment::default()
        },
        parts: Some(
            record
                .parts
                .iter()
                .map(|part| parts::item(&Providers::default(), whole, layer, part))
                .collect(),
        ),
    }
}

#[test]
fn records_keep_every_field_one_per_layer() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    let (a, b) = (item("a"), item("b"));
    s.write_record("a", PERSON, &layer_write(&Record::default(), &a, PERSON))
        .expect("an empty record");
    s.write_record("a", SIDECAR, &layer_write(&full_record(), &a, SIDECAR))
        .expect("a full record");
    s.write_record("b", SIDECAR, &layer_write(&Record::default(), &b, SIDECAR))
        .expect("another item's");
    // Read back from their homes: each time and part value as the layer's, each part as the item it made, in the
    // store's order of parts (the unnumbered one last).
    let full = full_record();
    let as_layer = |time: &TimeValue| TimeValue {
        source: SIDECAR.to_string(),
        ..time.clone()
    };
    let read = Record {
        times: full.times.iter().map(as_layer).collect(),
        parts: [full_part(), Part::default()]
            .into_iter()
            .map(|part| Part {
                facets: part
                    .facets
                    .iter()
                    .map(|v| FacetValue {
                        source: SIDECAR.to_string(),
                        ..v.clone()
                    })
                    .collect(),
                times: part.times.iter().map(as_layer).collect(),
                ..part
            })
            .collect(),
        ..full
    };
    assert_eq!(
        s.records("a").expect("records"),
        [
            (SIDECAR.to_string(), read.clone()),
            (PERSON.to_string(), Record::default()),
        ]
    );
    assert_eq!(s.record("a", SIDECAR).expect("a record"), Some(read));
    assert_eq!(s.record("a", ENRICHER).expect("none"), None);
    let fields: Vec<(String, String)> = s
        .layer_fields("a")
        .expect("fields")
        .into_iter()
        .map(|(layer, field, _)| (layer, field))
        .collect();
    assert_eq!(
        fields,
        [
            (SIDECAR.to_string(), "title".to_string()),
            (SIDECAR.to_string(), "year".to_string()),
            (SIDECAR.to_string(), "payload".to_string()),
        ]
    );
    s.write_record("a", SIDECAR, &layer_write(&Record::default(), &a, SIDECAR))
        .expect("replaced");
    assert_eq!(
        s.records("a").expect("records"),
        [
            (SIDECAR.to_string(), Record::default()),
            (PERSON.to_string(), Record::default()),
        ]
    );
    assert!(
        s.parts("a").expect("parts").is_empty(),
        "its parts went with it"
    );
}

#[test]
fn links_keep_every_field_one_per_provider() {
    let mut s = store();
    let full = MetaLink {
        item: "a".to_string(),
        provider: "online".to_string(),
        key: AWKWARD.to_string(),
        confidence: u8::MAX,
        chosen_by: PERSON.to_string(),
        locked: true,
        state: link_state::PENDING.to_string(),
        version: Some(u32::MAX),
        candidates: vec![areyto_api::kinds::metadata::Candidate {
            key: AWKWARD.to_string(),
            title: AWKWARD.to_string(),
            year: Some(-1),
            confidence: 7,
            artwork: vec![ArtRef {
                kind: names::art::STILL.to_string(),
                key: AWKWARD.to_string(),
                edge: Some(320),
                ..ArtRef::default()
            }],
            ..areyto_api::kinds::metadata::Candidate::default()
        }],
    };
    let empty = MetaLink {
        item: "a".to_string(),
        provider: "embedded".to_string(),
        ..MetaLink::default()
    };
    s.put_link(&full).expect("a link");
    s.put_link(&empty).expect("a link");
    assert_eq!(s.links("a").expect("links"), [empty.clone(), full.clone()]);
    let relinked = MetaLink {
        locked: false,
        state: link_state::LINKED.to_string(),
        ..full
    };
    s.put_link(&relinked).expect("replaced");
    assert_eq!(s.links("a").expect("links"), [empty, relinked]);
    assert!(s.links("b").expect("links").is_empty());
}

#[test]
fn jobs_keep_every_field_in_every_state() {
    let mut s = store();
    let states = [
        state::QUEUED,
        state::RUNNING,
        state::DONE,
        state::FAILED,
        state::STALE,
        state::BLOCKED,
    ];
    let mut kept = Vec::new();
    for job_state in states {
        for job in [full_job("a", job_state), empty_job("b", job_state)] {
            let id = s.put_job(&job).expect("a job");
            assert!(id > 0);
            let job = Job { id, ..job };
            assert_eq!(s.job(id).expect("read"), Some(job.clone()), "{job_state}");
            kept.push(job);
        }
    }
    for job_state in states {
        let expected: Vec<Job> = kept
            .iter()
            .filter(|j| j.state == job_state)
            .cloned()
            .collect();
        assert_eq!(
            s.jobs(Some(job_state)).expect("jobs"),
            expected,
            "the person's priority first"
        );
    }
    let mut all = kept.clone();
    all.sort_by_key(|j| (-j.priority, j.id));
    assert_eq!(s.jobs(None).expect("jobs"), all);
    assert_eq!(s.job(i64::MAX).expect("read"), None);

    let replaced = Job {
        state: state::DONE.to_string(),
        reason: None,
        node: None,
        lease_until: None,
        ..kept[0].clone()
    };
    assert_eq!(s.put_job(&replaced).expect("replaced"), replaced.id);
    assert_eq!(s.job(replaced.id).expect("read"), Some(replaced));
}

/// A job is a column per field, the claim's and the lease's among them; what nests (what it needs of a device, the
/// tasks it waits on) is one column in Guatiao's wire encoding.
#[test]
fn a_job_is_kept_a_column_per_field() {
    let db = TempDb::new("job-columns");
    let mut s = db.open();
    let job = full_job("a", state::RUNNING);
    let id = s.put_job(&job).expect("a job");
    let row = db
        .raw()
        .read_one(
            "SELECT item, task, device, state, priority, attempts, model_version, reason, needs_devices, \
             needs_source, needs_interface, needs_network, needs_converter, requires, node, lease_until \
             FROM jobs WHERE id = $1",
            &[coqui_db::Value::from(id)],
        )
        .expect("its columns")
        .pop()
        .expect("its row");
    let needs = &job.needs;
    assert_eq!(row.text(0).expect("item"), job.item);
    assert_eq!(row.text(1).expect("task"), job.task);
    assert_eq!(row.opt_text(2).expect("device"), job.device);
    assert_eq!(row.text(3).expect("state"), job.state);
    assert_eq!(row.int(4).expect("priority"), i64::from(job.priority));
    assert_eq!(row.int(5).expect("attempts"), i64::from(job.attempts));
    assert_eq!(row.opt_text(6).expect("model version"), job.model_version);
    assert_eq!(row.opt_text(7).expect("reason"), job.reason);
    let devices: Vec<String> =
        areyto_core::wire::decode(&row.bytes(8).expect("devices")).expect("a list");
    assert_eq!(devices, needs.devices);
    assert_eq!(row.opt_text(9).expect("source"), needs.source);
    assert_eq!(row.opt_text(10).expect("interface"), needs.interface);
    assert_eq!(row.opt_text(11).expect("network"), needs.network);
    assert_eq!(row.opt_text(12).expect("converter"), needs.converter);
    let requires: Vec<String> =
        areyto_core::wire::decode(&row.bytes(13).expect("requires")).expect("a list");
    assert_eq!(requires, job.requires);
    assert_eq!(row.opt_text(14).expect("node"), job.node);
    assert_eq!(row.opt_int(15).expect("lease"), job.lease_until);
    assert_eq!(s.job(id).expect("read"), Some(Job { id, ..job }));
}

/// The id of a job that is gone, the largest among them, is never given to another.
#[test]
fn a_removed_job_s_id_is_never_given_again() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    s.put_job(&empty_job("a", state::QUEUED)).expect("a job");
    let last = s.put_job(&empty_job("b", state::QUEUED)).expect("a job");
    s.remove_item("b").expect("removed, with its job");
    assert_eq!(s.job(last).expect("read"), None);
    let next = s.put_job(&empty_job("a", state::QUEUED)).expect("a job");
    assert!(next > last, "{next} follows the removed {last}");
}

#[test]
fn a_claim_finish_and_renewal_keep_the_job_as_answered() {
    let mut s = store();
    let job = Job {
        needs: Needs::default(),
        requires: Vec::new(),
        node: None,
        lease_until: None,
        ..full_job("a", state::QUEUED)
    };
    let id = s.put_job(&job).expect("a job");
    let worker = Node {
        id: "node-a".to_string(),
        ..Node::default()
    };
    let lease = Duration::from_secs(60);
    let claimed = s.claim(&worker, lease, 1, false).expect("a claim");
    assert_eq!(claimed.len(), 1);
    let running = claimed[0].clone();
    assert_eq!(
        Job {
            node: None,
            lease_until: None,
            ..running.clone()
        },
        Job {
            id,
            state: state::RUNNING.to_string(),
            attempts: job.attempts + 1,
            ..job.clone()
        }
    );
    assert_eq!(running.node.as_deref(), Some("node-a"));
    assert!(running.lease_until.is_some());
    assert_eq!(s.job(id).expect("read"), Some(running.clone()));
    assert!(s.renew(id, "node-a", lease * 2).expect("renewed"));
    let renewed = s.job(id).expect("read").expect("the job");
    assert!(renewed.lease_until > running.lease_until);
    assert_eq!(
        Job {
            lease_until: None,
            ..renewed
        },
        Job {
            lease_until: None,
            ..running.clone()
        }
    );
    let done = Job {
        state: state::DONE.to_string(),
        reason: Some("ok".to_string()),
        ..running
    };
    assert!(s.finish(&done, "node-a").expect("finished"));
    assert_eq!(
        s.job(id).expect("read"),
        Some(Job {
            lease_until: None,
            ..done
        })
    );
}

/// A job put under an id the database did not give it leaves the ids the database gives next free.
#[test]
fn a_job_put_under_its_own_id_leaves_new_ids_free() {
    let mut s = store();
    let own = Job {
        id: 3,
        ..empty_job("a", state::QUEUED)
    };
    assert_eq!(s.put_job(&own).expect("under its own id"), 3);
    let mut ids = vec![3];
    for _ in 0..4 {
        ids.push(
            s.put_job(&empty_job("b", state::QUEUED))
                .expect("a new job"),
        );
    }
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 5, "{ids:?}");
    assert_eq!(s.job(3).expect("read"), Some(own));
}

#[test]
fn nodes_keep_every_field_with_seen_set_by_the_store() {
    let mut s = store();
    let before = areyto_core::nodes::now_ms();
    let full = full_node("node-b");
    let empty = Node {
        id: "node-a".to_string(),
        ..Node::default()
    };
    s.put_node(&full).expect("a node");
    s.put_node(&empty).expect("a node");
    let nodes = s.nodes().expect("nodes");
    assert_eq!(nodes.len(), 2);
    for (read, written) in nodes.iter().zip([&empty, &full]) {
        let seen = read.seen.expect("seen");
        assert!((seen - before).abs() < 60_000, "{seen} vs {before}");
        assert_eq!(
            Node {
                seen: None,
                ..read.clone()
            },
            Node {
                seen: None,
                ..written.clone()
            }
        );
    }
    let replaced = Node {
        devices: Vec::new(),
        ..full.clone()
    };
    s.put_node(&replaced).expect("replaced");
    let nodes = s.nodes().expect("nodes");
    assert_eq!(nodes[1].devices, Vec::new(), "the last record wins");
}

#[test]
fn a_lease_is_held_taken_only_when_free_and_let_go() {
    let mut s = store();
    let ttl = Duration::from_secs(60);
    assert_eq!(s.lease_holder("leader").expect("read"), None);
    assert!(
        !s.hold_lease("leader", AWKWARD, ttl, false)
            .expect("a renewal")
    );
    assert!(s.hold_lease("leader", AWKWARD, ttl, true).expect("taken"));
    assert_eq!(
        s.lease_holder("leader").expect("read").as_deref(),
        Some(AWKWARD)
    );
    assert!(!s.hold_lease("leader", "other", ttl, true).expect("held"));
    s.release_lease("leader", "other").expect("not theirs");
    assert_eq!(
        s.lease_holder("leader").expect("read").as_deref(),
        Some(AWKWARD)
    );
    s.release_lease("leader", AWKWARD).expect("released");
    assert_eq!(s.lease_holder("leader").expect("read"), None);
}

#[test]
fn playlists_keep_every_field() {
    let mut s = store();
    let full = Playlist {
        id: "pl-full".to_string(),
        owner: Some(PERSON.to_string()),
        name: AWKWARD.to_string(),
        entries: vec![
            PlaylistEntry {
                item: "b".to_string(),
                start_ms: Some(0),
                end_ms: Some(u64::MAX),
            },
            PlaylistEntry {
                item: "a".to_string(),
                ..PlaylistEntry::default()
            },
            PlaylistEntry {
                item: "b".to_string(),
                ..PlaylistEntry::default()
            },
        ],
    };
    let empty = Playlist {
        id: "pl-empty".to_string(),
        ..Playlist::default()
    };
    s.put_playlist(&full).expect("a playlist");
    s.put_playlist(&empty).expect("a playlist");
    assert_eq!(s.playlist(&full.id).expect("read"), Some(full.clone()));
    assert_eq!(s.playlist(&empty.id).expect("read"), Some(empty));
    assert_eq!(s.playlist("none").expect("read"), None);
    let replaced = Playlist {
        entries: Vec::new(),
        ..full
    };
    s.put_playlist(&replaced).expect("replaced");
    assert_eq!(s.playlist(&replaced.id).expect("read"), Some(replaced));
}

#[test]
fn collections_keep_every_field_and_their_members_in_order() {
    let mut s = store();
    add(&mut s, &["a", "b", "c"]);
    s.write_layer("b", ENRICHER, &facets(vec![text("labels", "fox")]))
        .expect("a layer");
    let smart = Collection {
        ordered: true,
        ..Collection::smart(
            "smart",
            AWKWARD,
            Query {
                all: vec![Term::new("labels", op::EQ, "fox")],
                any: vec![
                    Term::new(field::TYPE, op::EQ, "mock"),
                    Term::new("year", op::GE, "1990"),
                ],
                not: vec![Term::new(field::PART, op::EXISTS, "")],
            },
        )
    };
    let ordered = Collection::manual("ordered", "Ordered", true);
    let unordered = Collection::manual("unordered", "", false);
    let empty = Collection {
        id: "empty".to_string(),
        ..Collection::default()
    };
    for c in [&smart, &ordered, &unordered, &empty] {
        s.put_collection(c).expect("a collection");
        assert_eq!(s.collection(&c.id).expect("read").as_ref(), Some(c));
    }
    let members = ["c".to_string(), "a".to_string(), "b".to_string()];
    s.set_members(&ordered.id, &members).expect("members");
    s.set_members(&unordered.id, &members).expect("members");
    assert_eq!(s.collection_items(&ordered.id).expect("items"), members);
    assert_eq!(
        s.collection_items(&unordered.id).expect("items"),
        ["a", "b", "c"]
    );
    assert!(s.collection_items(&empty.id).expect("items").is_empty());
    assert_eq!(s.collection_items(&smart.id).expect("items"), ["b"]);
    assert!(matches!(
        s.set_members(&smart.id, &members),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.collection_items("none"),
        Err(Error::NotFound(_))
    ));
    assert_eq!(s.collection("none").expect("read"), None);
    s.set_members(&ordered.id, &["b".to_string()])
        .expect("replaced");
    assert_eq!(s.collection_items(&ordered.id).expect("items"), ["b"]);
}

#[test]
fn a_persons_state_keeps_every_field() {
    let mut s = store();
    let full = UserState {
        person: PERSON.to_string(),
        item: "a".to_string(),
        // The largest a column of 64-bit whole numbers holds.
        position_ms: Some(i64::MAX.unsigned_abs()),
        unit: Some(u32::MAX),
        played: u32::MAX,
        last_played: Some(at("2026-12-05T10:11:12.500000001Z")),
        favourite: true,
        rating: Some(u8::MAX),
        hidden: true,
    };
    let empty = UserState {
        person: "person:b".to_string(),
        item: "a".to_string(),
        ..UserState::default()
    };
    let past = UserState {
        position_ms: Some(u64::MAX),
        ..full.clone()
    };
    assert!(
        matches!(s.put_user_state(&past), Err(Error::Database(_))),
        "a position past the column's range is refused"
    );
    assert_eq!(
        s.user_state(PERSON, "a").expect("read"),
        None,
        "and nothing is written"
    );
    s.put_user_state(&full).expect("a state");
    s.put_user_state(&empty).expect("a state");
    assert_eq!(s.user_state(PERSON, "a").expect("read"), Some(full.clone()));
    assert_eq!(s.user_state("person:b", "a").expect("read"), Some(empty));
    assert_eq!(s.user_state(PERSON, "b").expect("read"), None);
    let replaced = UserState {
        hidden: false,
        ..full
    };
    s.put_user_state(&replaced).expect("replaced");
    assert_eq!(s.user_state(PERSON, "a").expect("read"), Some(replaced));
}

#[test]
fn audit_lines_keep_every_field_oldest_first() {
    let mut s = store();
    let line = |item: &str, at_text: &str| AuditLine {
        at: at(at_text),
        person: PERSON.to_string(),
        item: item.to_string(),
        target: "replay".to_string(),
        mode: names::mode::REPLAY.to_string(),
        destination: AWKWARD.to_string(),
    };
    let lines = [
        line("b", "2026-12-05T10:00:00.500000001Z"),
        line("a", "2026-12-04T10:00:00Z"),
        line("b", "2026-12-06T10:00:00Z"),
    ];
    for l in &lines {
        s.put_audit(l).expect("a line");
    }
    assert_eq!(s.audit(None).expect("the audit"), lines);
    assert_eq!(
        s.audit(Some("b")).expect("the audit"),
        [lines[0].clone(), lines[2].clone()]
    );
    assert!(s.audit(Some("c")).expect("the audit").is_empty());
}

#[test]
fn settings_keep_any_value_one_per_family_and_id() {
    let mut s = store();
    let empty: Value = Map::new().into();
    s.put_setting("source", "media", &payload())
        .expect("a setting");
    s.put_setting("source", AWKWARD, &Value::from("plain"))
        .expect("a setting");
    s.put_setting("source", "empty", &empty).expect("a setting");
    s.put_setting("library", "media", &Value::null())
        .expect("a setting");
    assert_eq!(s.setting("source", "media").expect("read"), Some(payload()));
    assert_eq!(
        s.setting("library", "media").expect("read"),
        Some(Value::null())
    );
    assert_eq!(
        s.settings("source").expect("settings"),
        [
            (AWKWARD.to_string(), Value::from("plain")),
            ("empty".to_string(), empty.clone()),
            ("media".to_string(), payload()),
        ]
    );
    assert!(!s.add_setting("source", "media", &empty).expect("kept"));
    assert_eq!(s.setting("source", "media").expect("read"), Some(payload()));
    assert!(
        s.add_setting("profile", "media", &payload())
            .expect("added")
    );
    assert_eq!(
        s.setting("profile", "media").expect("read"),
        Some(payload())
    );
    s.put_setting("source", "media", &empty).expect("replaced");
    assert_eq!(s.setting("source", "media").expect("read"), Some(empty));
    assert!(s.remove_setting("source", "media").expect("removed"));
    assert!(!s.remove_setting("source", "media").expect("gone"));
    assert_eq!(s.setting("source", "media").expect("read"), None);
}

#[test]
fn facet_definitions_keep_every_field() {
    let mut s = store();
    let full = FacetDef {
        id: "protocols".to_string(),
        title: AWKWARD.to_string(),
        value: names::value::TERM.to_string(),
        multi: true,
        vocabulary: Some("iana".to_string()),
        hierarchical: true,
        unit: Some("bytes".to_string()),
        applies_to: vec!["capture".to_string(), "flow".to_string()],
        use_for: vec![
            names::use_for::FILTER.to_string(),
            names::use_for::GRAPH.to_string(),
        ],
        sensitive: true,
    };
    let empty = FacetDef {
        id: "plain".to_string(),
        value: names::value::TEXT.to_string(),
        ..FacetDef::default()
    };
    let notices = s
        .declare_facets("mock", &[full.clone(), empty.clone()])
        .expect("declared");
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(s.facet_def(&full.id).expect("read"), Some(full.clone()));
    assert_eq!(s.facet_def(&empty.id).expect("read"), Some(empty.clone()));
    assert_eq!(s.facet_def("none").expect("read"), None);
    let other = FacetDef {
        value: names::value::NUMBER.to_string(),
        ..full.clone()
    };
    let notices = s
        .declare_facets("other", core::slice::from_ref(&other))
        .expect("declared");
    assert_eq!(notices.len(), 1);
    assert_eq!(
        s.facet_def("other.protocols").expect("read"),
        Some(FacetDef {
            id: "other.protocols".to_string(),
            ..other
        })
    );
    assert_eq!(s.facet_def(&full.id).expect("read"), Some(full));
}

#[test]
fn facet_values_keep_every_field_with_the_layers_source() {
    let mut s = store();
    add(&mut s, &["a"]);
    let written = vec![
        full_value("labels", Value::from(AWKWARD)),
        full_value("bytes", Value::from(-9_007_199_254_740_993_i64)),
        full_value("ratio", float(2.5)),
        full_value("wild", Value::from(false)),
        FacetValue {
            facet: "plain".to_string(),
            value: Value::from(""),
            ..FacetValue::default()
        },
    ];
    s.write_layer("a", ENRICHER, &facets(written.clone()))
        .expect("a layer");
    assert_eq!(layer_of(&s, "a"), as_stored(&written, ENRICHER));
    let counts: Vec<(String, String)> = s
        .query(&Query::default())
        .expect("a query")
        .counts
        .into_iter()
        .map(|c| (c.facet, c.value))
        .collect();
    assert_eq!(
        counts,
        [
            ("bytes", "-9007199254740993"),
            ("labels", AWKWARD),
            ("plain", ""),
            ("ratio", "2.5"),
            ("wild", "false"),
        ]
        .map(|(f, v)| (f.to_string(), v.to_string()))
    );
    for (term, why) in [
        (Term::new("labels", op::EQ, AWKWARD), "text, as written"),
        (Term::new("ratio", op::GT, "2.4"), "a number, compared"),
        (
            Term::new("bytes", op::LT, "-9007199254740000"),
            "a large negative number",
        ),
        (Term::new("wild", op::EQ, "false"), "a bool, as text"),
        (
            Term::new(field::ANY_TEXT, op::TEXT, "東京"),
            "text that is not ASCII",
        ),
    ] {
        assert_eq!(s.query(&every(term)).expect("a query").ids, ["a"], "{why}");
    }
}

/// A value that is a map or a list has no text to index: the layer is refused whole, and the one before stands.
#[test]
fn a_structured_facet_value_is_refused_and_writes_nothing() {
    let mut s = store();
    add(&mut s, &["a"]);
    let before = vec![text("labels", "fox")];
    s.write_layer("a", ENRICHER, &facets(before.clone()))
        .expect("a layer");
    let mut list = List::new();
    list.push("a");
    for structured in [payload(), list.into()] {
        let layer = facets(vec![
            text("labels", "wolf"),
            FacetValue {
                facet: "payload".to_string(),
                value: structured,
                ..FacetValue::default()
            },
        ]);
        assert!(matches!(
            s.write_layer("a", ENRICHER, &layer),
            Err(Error::Invalid(_))
        ));
        assert_eq!(layer_of(&s, "a"), as_stored(&before, ENRICHER));
    }
}

#[test]
fn a_rejection_hides_a_value_whoever_wrote_it_through_a_rerun() {
    let mut s = store();
    add(&mut s, &["a"]);
    let written = vec![text("labels", "fox"), text("labels", "wolf")];
    s.write_layer("a", ENRICHER, &facets(written.clone()))
        .expect("a layer");
    s.write_layer("a", PERSON, &facets(vec![text("labels", "wolf")]))
        .expect("a person's layer");
    s.reject("a", "labels", "wolf", PERSON).expect("rejected");
    assert_eq!(layer_of(&s, "a"), as_stored(&written[..1], ENRICHER));
    s.write_layer("a", ENRICHER, &facets(written))
        .expect("a rerun");
    assert_eq!(
        layer_of(&s, "a"),
        as_stored(&[text("labels", "fox")], ENRICHER)
    );
}

#[test]
fn places_keep_every_field_in_the_order_written() {
    let mut s = store();
    add(&mut s, &["a"]);
    let region = PlaceValue {
        geometry: Geometry {
            kind: names::geometry::REGION.to_string(),
            bbox: Some(BBox {
                west: -67.3,
                south: 17.9,
                east: -65.2,
                north: 18.6,
            }),
            polygon: Some("{\"type\":\"Polygon\",\"coordinates\":[]}".to_string()),
            ..Geometry::default()
        },
        reason: names::place_reason::SUBJECT.to_string(),
        via: "person:a".to_string(),
        ..PlaceValue::default()
    };
    let track_place = PlaceValue {
        geometry: Geometry {
            kind: names::geometry::TRACK.to_string(),
            track: vec![
                TrackPoint {
                    lat: 18.4,
                    lon: -66.1,
                    t: at("2026-12-05T10:00:00Z"),
                },
                TrackPoint {
                    lat: 18.5,
                    lon: -66.0,
                    t: at("2026-12-05T10:00:01.500000001Z"),
                },
            ],
            ..Geometry::default()
        },
        reason: names::place_reason::RECORDED_AT.to_string(),
        ..PlaceValue::default()
    };
    let bare = PlaceValue {
        geometry: Geometry::point(90.0, 180.0),
        ..PlaceValue::default()
    };
    let written = vec![full_place(), region, track_place, bare];
    let layer = Enrichment {
        places: written.clone(),
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a layer");
    assert_eq!(s.places("a").expect("places"), written);
    assert_eq!(
        s.query(&every(Term::new(
            field::ANY_PLACE,
            op::WITHIN,
            "151,-34,152,-33"
        )))
        .expect("a query")
        .ids,
        ["a"]
    );
    let nowhere = Enrichment {
        places: vec![PlaceValue {
            geometry: Geometry {
                kind: names::geometry::REGION.to_string(),
                polygon: Some("{}".to_string()),
                ..Geometry::default()
            },
            ..PlaceValue::default()
        }],
        ..Enrichment::default()
    };
    assert!(matches!(
        s.write_layer("a", PERSON, &nowhere),
        Err(Error::Invalid(_))
    ));
    assert_eq!(s.places("a").expect("places"), written);
}

/// No reader answers a time whole: what is kept of one is read through the histogram and `during`.
#[test]
fn times_are_kept_for_the_histogram_and_during() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    let bare = TimeValue {
        start: at("2025-01-01T00:00:00Z"),
        end: None,
        reason: names::time_reason::RELEASED.to_string(),
        precision: names::precision::SECOND.to_string(),
        tz: None,
        source: String::new(),
    };
    let layer = Enrichment {
        times: vec![full_time(), bare],
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a layer");
    let years = s
        .histogram(&Query::default(), times::unit::YEAR, None)
        .expect("a histogram");
    assert_eq!(
        years
            .iter()
            .map(|b| (b.label.as_str(), b.count))
            .collect::<Vec<_>>(),
        [("2025", 1), ("2026", 1)]
    );
    let days = s
        .histogram(
            &Query::default(),
            times::unit::DAY,
            Some(names::time_reason::CAPTURED),
        )
        .expect("a histogram");
    assert_eq!(
        days.iter()
            .map(|b| (b.label.as_str(), b.count))
            .collect::<Vec<_>>(),
        [("2026-12-05", 1), ("2026-12-06", 1)],
        "a span counts in each day it covers"
    );
    for (term, found) in [
        (
            Term::new(names::time_reason::RELEASED, op::DURING, "2025"),
            true,
        ),
        (
            Term::new(names::time_reason::RELEASED, op::DURING, "2026"),
            false,
        ),
        (Term::new(field::ANY_TIME, op::DURING, "2026-12-06"), true),
        (Term::new(field::ANY_TIME, op::DURING, "2026-12-07"), false),
    ] {
        let ids = s.query(&every(term.clone())).expect("a query").ids;
        assert_eq!(!ids.is_empty(), found, "{term:?}");
    }
}

/// The first and last years a catalog keeps read back to the nanosecond, before 1970 as after it: a time's start and
/// end, a value's `at`, a person's last play and an audit line's `at`.
#[test]
fn instants_of_the_first_and_last_years_kept_read_back_exactly() {
    let db = TempDb::new("time-years");
    let mut s = db.open();
    add(&mut s, &["a"]);
    let (old, late) = (
        at("1600-01-01T00:00:00.000000001Z"),
        at("9999-12-31T23:59:59.999999999Z"),
    );
    let value = FacetValue {
        at: Some(old),
        ..text("labels", "fox")
    };
    let layer = Enrichment {
        facets: vec![value.clone()],
        times: vec![TimeValue {
            start: old,
            end: Some(late),
            ..full_time()
        }],
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a layer");
    assert_eq!(
        s.values("a").expect("values"),
        [FacetValue {
            source: ENRICHER.to_string(),
            ..value
        }]
    );
    let raw = db.raw();
    assert_eq!(kept(&raw, "times", "time_start", "id > 0"), spec(old));
    assert_eq!(kept(&raw, "times", "time_end", "id > 0"), spec(late));
    let state = UserState {
        person: PERSON.to_string(),
        item: "a".to_string(),
        last_played: Some(late),
        ..UserState::default()
    };
    s.put_user_state(&state).expect("a state");
    assert_eq!(s.user_state(PERSON, "a").expect("read"), Some(state));
    let lines: Vec<AuditLine> = [old, late]
        .into_iter()
        .map(|at| AuditLine {
            at,
            person: PERSON.to_string(),
            item: "a".to_string(),
            target: "replay".to_string(),
            mode: names::mode::REPLAY.to_string(),
            destination: "eth0".to_string(),
        })
        .collect();
    for line in &lines {
        s.put_audit(line).expect("a line");
    }
    assert_eq!(s.audit(None).expect("the audit"), lines);
}

/// A time's start and end are kept to the nanosecond: whole Unix seconds in their columns, the nanoseconds after them
/// beside each.
#[test]
fn a_time_is_kept_to_the_nanosecond() {
    let db = TempDb::new("time-nanos");
    let mut s = db.open();
    add(&mut s, &["a"]);
    let time = full_time();
    let layer = Enrichment {
        times: vec![time.clone()],
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a layer");
    let raw = db.raw();
    assert_eq!(
        kept(&raw, "times", "time_start", "id > 0"),
        spec(time.start)
    );
    assert_eq!(
        kept(&raw, "times", "time_end", "id > 0"),
        spec(time.end.expect("an end"))
    );
}

/// Entities are read through the relations that name them.
#[test]
fn entities_and_relations_keep_every_field_through_the_graph() {
    let mut s = store();
    add(&mut s, &["a", "b"]);
    let full = Entity {
        id: "10.0.0.1".to_string(),
        kind: names::entity::HOST.to_string(),
        label: AWKWARD.to_string(),
        properties: Map::try_from(payload()).expect("a map"),
        merged_from: vec!["10.0.0.9".to_string()],
    };
    let bare = Entity {
        id: "10.0.0.2".to_string(),
        ..Entity::default()
    };
    let unnamed = Entity {
        id: "10.0.0.3".to_string(),
        kind: names::entity::HOST.to_string(),
        ..Entity::default()
    };
    let rich = Relation {
        from: full.id.clone(),
        to: bare.id.clone(),
        kind: names::relation::TALKED_TO.to_string(),
        weight: Some(1e12),
        facets: map(vec![("packets", Value::from(u64::MAX))]),
        anchor: Some(full_anchor()),
    };
    let plain = Relation {
        from: bare.id.clone(),
        to: "b".to_string(),
        kind: names::relation::APPEARS_WITH.to_string(),
        ..Relation::default()
    };
    let layer = Enrichment {
        entities: vec![full.clone(), bare.clone(), unnamed],
        relations: vec![rich.clone(), plain.clone()],
        ..Enrichment::default()
    };
    s.write_layer("a", ENRICHER, &layer).expect("a layer");
    let graph = s.graph(&Query::default()).expect("a graph");
    assert_eq!(graph.edges, [rich.clone(), plain.clone()]);
    assert_eq!(
        graph.nodes,
        [full.clone(), bare.clone()],
        "named ones, by id"
    );

    let renamed = Entity {
        label: "renamed".to_string(),
        ..bare.clone()
    };
    let other = Enrichment {
        entities: vec![renamed.clone()],
        relations: vec![plain.clone()],
        ..Enrichment::default()
    };
    s.write_layer("b", ENRICHER, &other)
        .expect("another item's layer");
    let graph = s.graph(&Query::default()).expect("a graph");
    assert_eq!(
        graph.nodes,
        [full, renamed],
        "an entity is shared, replaced by id"
    );
    assert_eq!(graph.edges, [rich, plain.clone(), plain]);
}

#[test]
fn stale_marks_are_kept_per_layer_until_it_is_written() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.set_stale("a", ENRICHER, true).expect("marked");
    s.set_stale("a", "enricher:b", true).expect("marked");
    s.set_stale("a", "enricher:b", true).expect("marked again");
    assert_eq!(s.stale("a").expect("stale"), ["enricher:b", ENRICHER]);
    s.set_stale("a", "enricher:b", false).expect("cleared");
    assert_eq!(s.stale("a").expect("stale"), [ENRICHER]);
    s.write_layer("a", ENRICHER, &Enrichment::default())
        .expect("written");
    assert!(s.stale("a").expect("stale").is_empty());
}

#[test]
fn access_records_keep_any_value() {
    let mut s = store();
    let put = |key: &str, record: Value| AccessChange::Put {
        kind: "account".to_string(),
        key: key.to_string(),
        record,
    };
    s.update_access(&["account"], |_| {
        Ok::<_, Error>((
            vec![
                put(AWKWARD, payload()),
                put("", Value::null()),
                put("plain", Value::from("x")),
            ],
            (),
        ))
    })
    .expect("put");
    let read = s.access_records("account").expect("records");
    let records: Vec<(&str, &Value)> = read
        .records
        .iter()
        .map(|r| (r.key.as_str(), &r.record))
        .collect();
    assert_eq!(
        records,
        [
            ("", &Value::null()),
            (AWKWARD, &payload()),
            ("plain", &Value::from("x")),
        ]
    );
    assert_eq!(
        s.access_record("account", AWKWARD).expect("read"),
        Some(payload())
    );
    assert_eq!(s.access_record("account", "none").expect("read"), None);
}

#[test]
fn events_keep_any_value() {
    let mut s = store();
    let id = s.put_event(AWKWARD, &payload()).expect("an event");
    let read = s.event(id).expect("read").expect("kept");
    assert_eq!((read.id, read.audience.as_str()), (id, AWKWARD));
    assert_eq!(read.event, payload());
    let empty = s.put_event("", &Value::null()).expect("an event");
    let read = s.event(empty).expect("read").expect("kept");
    assert_eq!((read.audience.as_str(), read.event), ("", Value::null()));
}
