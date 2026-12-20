//! Providers' records in columns: a provider's own table made, added to, made again and dropped as its declaration
//! changes; kept, read and cleared with its items when its provider is not loaded; each value in one home; a layer
//! written whole or not at all; an enricher seeing the item's facts and merged record; and a table new to the catalog,
//! or columns added, filling in for the items catalogued before, a catalog written by a build from before providers'
//! tables included. Runs on the backend the run chose (`AREYTO_TEST_POSTGRES_URL`).

extern crate alloc;

mod common;

use alloc::sync::Arc;
use std::sync::Mutex;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, List, Map, Schema, ToValue, Value};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
use areyto_api::kinds::enricher::{EnrichInput, Enricher, EnricherInfo, Enrichment, Job};
use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo};
use areyto_api::kinds::source::SourceAccess;
use areyto_api::models::{IconRef, ItemRecord, ItemRef, OwnRows, Record, RecordDecl};
use areyto_api::place::{Geometry, PlaceValue};
use areyto_api::testing::mocks::{MemorySource, MockEnricher, MockMetadata};
use areyto_api::{ByteStream, ContentType, facets::Part, facets::Selector, names};
use areyto_core::jobs::{Scheduler, priority, state};
use areyto_core::model::SourceRef;
use areyto_core::pair::{AUTO, MetaLink, link_state};
use areyto_core::profile::ComputeProfile;
use areyto_core::registry::Providers;
use areyto_core::scan::ScanReport;
use areyto_core::store::EntryRow;
use areyto_core::{Item, LayerWrite, SqlStore, Store, parts, records};
use common::*;
use coqui_db::Value as Sql;

const TYPE: &str = "type:mock";
const META: &str = "metadata:mock-sidecar";

/// The first shot table: the camera a facet's value, the width a column.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct ShotV1 {
    #[schema(annotate("x-facet", "camera"))]
    camera: Option<String>,
    width: Option<u32>,
}

/// The second: a column that may be empty added.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct ShotV2 {
    #[schema(annotate("x-facet", "camera"))]
    camera: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

/// The third: the width kept otherwise, which only a table made again holds.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct ShotV3 {
    #[schema(annotate("x-facet", "camera"))]
    camera: Option<String>,
    width: Option<String>,
    height: Option<u32>,
}

/// Several rows per item, keyed by their index.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct TrackRow {
    index: u32,
    codec: String,
}

fn decl<T: Schema>(version: u32) -> RecordDecl {
    RecordDecl::of::<T>("shot")
        .expect("a schema")
        .version(version)
}

fn own<T: ToValue>(rows: &[T]) -> Record {
    Record {
        own: vec![OwnRows::of("shot", rows).expect("rows")],
        ..Record::default()
    }
}

fn record_write(record: Record) -> LayerWrite {
    LayerWrite {
        record: Some(record),
        ..LayerWrite::default()
    }
}

/// The rows of `layer`'s shot table for `item`, read as `T`.
fn shots<T: FromValue>(s: &SqlStore, item: &str, layer: &str) -> Vec<T> {
    s.record(item, layer)
        .expect("a record")
        .map(|r| r.own)
        .unwrap_or_default()
        .iter()
        .find(|o| o.record == "shot")
        .map(|o| o.read::<T>().expect("rows of the type"))
        .unwrap_or_default()
}

fn values_of(s: &SqlStore, item: &str, facet: &str) -> Vec<String> {
    s.values(item)
        .expect("values")
        .into_iter()
        .filter(|v| v.facet == facet)
        .map(|v| format!("{}={}", v.source, v.value).replace('"', ""))
        .collect()
}

fn count(db: &coqui_db::Database, sql: &str) -> i64 {
    db.read_one(sql, &[]).expect("a count")[0]
        .int(0)
        .expect("a number")
}

#[test]
fn a_providers_table_is_made_added_to_and_made_again_as_its_declaration_changes() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.put_entry(&EntryRow {
        source: "mem".to_string(),
        key: "a.mock".to_string(),
        stamp: "s1".to_string(),
        item: Some("a".to_string()),
        gone: None,
    })
    .expect("its entry");

    let made = s.declare_records(TYPE, &[decl::<ShotV1>(1)]).expect("made");
    assert!(made.notices.is_empty(), "{:?}", made.notices);
    let tables = s.record_tables().expect("the registry");
    assert_eq!(tables.len(), 1);
    assert_eq!(
        (
            tables[0].name.as_str(),
            tables[0].table.as_str(),
            tables[0].version,
            tables[0].generation,
            tables[0].declared
        ),
        ("areyto:type:mock/shot", "r_type_mock_shot", 1, 1, 1)
    );
    let first = ShotV1 {
        camera: Some("Pentax K-1".to_string()),
        width: Some(7360),
    };
    s.write_record("a", TYPE, &record_write(own(core::slice::from_ref(&first))))
        .expect("written");
    assert_eq!(
        shots::<ShotV1>(&s, "a", TYPE),
        core::slice::from_ref(&first)
    );
    assert_eq!(values_of(&s, "a", "camera"), ["type:mock=Pentax K-1"]);
    assert!(
        s.declare_records(TYPE, &[decl::<ShotV1>(1)])
            .expect("the same")
            .rebuilt
            .is_empty()
    );

    let added = s
        .declare_records(TYPE, &[decl::<ShotV2>(2)])
        .expect("added");
    assert_eq!(
        added.rebuilt,
        ["a"],
        "a column added keeps every row, its new column to fill in"
    );
    let tables = s.record_tables().expect("the registry");
    assert_eq!(
        (tables[0].version, tables[0].generation, tables[0].declared),
        (2, 1, 2)
    );
    assert_eq!(
        shots::<ShotV2>(&s, "a", TYPE),
        [ShotV2 {
            camera: first.camera.clone(),
            width: first.width,
            height: None,
        }]
    );

    let again = s
        .declare_records(TYPE, &[decl::<ShotV3>(3)])
        .expect("made again");
    assert_eq!(again.rebuilt, ["a"], "the items whose rows went");
    let tables = s.record_tables().expect("the registry");
    assert_eq!(
        (tables[0].version, tables[0].generation, tables[0].declared),
        (3, 2, 3)
    );
    assert!(shots::<ShotV3>(&s, "a", TYPE).is_empty());
    assert!(
        values_of(&s, "a", "camera").is_empty(),
        "its facet values went with its rows"
    );
    assert_eq!(
        s.entries("mem").expect("entries")[0].stamp,
        "",
        "a type's item is read again by the next scan"
    );
    let third = ShotV3 {
        camera: Some("Pentax K-1".to_string()),
        width: Some("7360 px".to_string()),
        height: Some(4912),
    };
    s.write_record("a", TYPE, &record_write(own(core::slice::from_ref(&third))))
        .expect("written again");
    assert_eq!(shots::<ShotV3>(&s, "a", TYPE), [third]);
}

#[test]
fn an_older_provider_writes_into_the_newer_table_or_reads_it_only() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.declare_records(TYPE, &[decl::<ShotV2>(2)]).expect("made");
    let older = s
        .declare_records(TYPE, &[decl::<ShotV1>(1)])
        .expect("older");
    assert!(older.notices.is_empty(), "{:?}", older.notices);
    assert_eq!(
        s.record_tables().expect("the registry")[0].declared,
        2,
        "the table stays"
    );
    let shot = ShotV1 {
        camera: Some("K-1".to_string()),
        width: Some(10),
    };
    let (_, notices) = s
        .write_record("a", TYPE, &record_write(own(&[shot])))
        .expect("written");
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(
        shots::<ShotV2>(&s, "a", TYPE),
        [ShotV2 {
            camera: Some("K-1".to_string()),
            width: Some(10),
            height: None,
        }],
        "the column it does not know is left empty"
    );

    let unfit = s
        .declare_records(TYPE, &[decl::<ShotV3>(1)])
        .expect("unfit");
    assert_eq!(
        unfit.notices.len(),
        1,
        "read-only, said so: {:?}",
        unfit.notices
    );
    let (_, notices) = s
        .write_record(
            "a",
            TYPE,
            &record_write(own(&[ShotV3 {
                width: Some("wide".to_string()),
                ..ShotV3::default()
            }])),
        )
        .expect("written without its rows");
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(
        shots::<ShotV2>(&s, "a", TYPE)[0].width,
        Some(10),
        "its rows stay"
    );
}

#[test]
fn a_table_without_its_provider_is_read_and_cleared_with_its_items() {
    let db = TempDb::new("records-kept");
    let mut s = db.open();
    add(&mut s, &["a", "b"]);
    let tracks = RecordDecl::of::<TrackRow>("tracks")
        .expect("a schema")
        .key(&["index"]);
    s.declare_records(TYPE, &[decl::<ShotV1>(1), tracks])
        .expect("made");
    let rows = vec![
        TrackRow {
            index: 0,
            codec: "h264".to_string(),
        },
        TrackRow {
            index: 1,
            codec: "aac".to_string(),
        },
    ];
    for item in ["a", "b"] {
        let mut record = own(&[ShotV1 {
            camera: Some(format!("camera of {item}")),
            width: Some(1),
        }]);
        record.own.push(OwnRows::of("tracks", &rows).expect("rows"));
        s.write_record(item, TYPE, &record_write(record))
            .expect("written");
    }
    drop(s);

    // Opened again with no provider declaring anything: the tables stand.
    let mut s = db.open();
    let record = s.record("a", TYPE).expect("read").expect("a record");
    let names: Vec<&str> = record.own.iter().map(|o| o.record.as_str()).collect();
    assert_eq!(names, ["shot", "tracks"]);
    assert_eq!(record.own[1].read::<TrackRow>().expect("tracks"), rows);
    assert_eq!(values_of(&s, "a", "camera"), ["type:mock=camera of a"]);

    s.remove_item("a").expect("removed");
    let raw = db.raw();
    assert_eq!(
        count(
            &raw,
            "SELECT COUNT(*) FROM r_type_mock_shot WHERE item = 'a'"
        ),
        0
    );
    assert_eq!(
        count(
            &raw,
            "SELECT COUNT(*) FROM r_type_mock_tracks WHERE item = 'a'"
        ),
        0
    );
    assert_eq!(
        count(
            &raw,
            "SELECT COUNT(*) FROM r_type_mock_tracks WHERE item = 'b'"
        ),
        2
    );
    assert_eq!(s.record("a", TYPE).expect("read"), None);
}

#[test]
fn a_dropped_table_loses_its_rows_at_once_and_its_table_when_opened_again() {
    let db = TempDb::new("records-dropped");
    let mut s = db.open();
    add(&mut s, &["a"]);
    s.declare_records(TYPE, &[decl::<ShotV1>(1)]).expect("made");
    s.write_record(
        "a",
        TYPE,
        &record_write(own(&[ShotV1 {
            camera: Some("K-1".to_string()),
            width: Some(1),
        }])),
    )
    .expect("written");
    assert!(s.drop_records(TYPE, "shot").expect("dropped"));
    assert!(!s.drop_records(TYPE, "nothing").expect("none"));
    assert!(s.record_tables().expect("the registry")[0].dropped);
    assert!(values_of(&s, "a", "camera").is_empty());
    assert!(shots::<ShotV1>(&s, "a", TYPE).is_empty());
    drop(s);
    let s = db.open();
    assert!(s.record_tables().expect("the registry").is_empty());
    assert!(
        db.raw()
            .read_one("SELECT COUNT(*) FROM r_type_mock_shot", &[])
            .is_err(),
        "the table is gone"
    );
    assert_eq!(
        s.item("a").expect("read").map(|i| i.id),
        Some("a".to_string())
    );
}

#[test]
fn each_value_has_one_home() {
    let db = TempDb::new("records-one-home");
    let mut s = db.open();
    add(&mut s, &["a"]);
    s.declare_records(META, &[decl::<ShotV1>(1)]).expect("made");
    let mut fields = Map::new();
    fields.set("title", "Red fox");
    fields.set("tags", ["wild", "fox"].into_iter().collect::<List>());
    let mut payload = Map::new();
    payload.set("deep", true);
    fields.set("payload", payload);
    let record = Record {
        fields,
        own: vec![
            OwnRows::of(
                "shot",
                &[ShotV1 {
                    camera: Some("K-1".to_string()),
                    width: Some(7360),
                }],
            )
            .expect("rows"),
        ],
        ..Record::default()
    };
    s.write_record("a", META, &record_write(record.clone()))
        .expect("written");
    assert_eq!(s.record("a", META).expect("read"), Some(record));

    let raw = db.raw();
    let placed: Vec<String> = raw
        .read_one(
            "SELECT value_facet, position, own FROM facet_values WHERE value_source = 'metadata:mock-sidecar' \
             ORDER BY value_facet, position",
            &[],
        )
        .expect("the values")
        .iter()
        .map(|row| {
            format!(
                "{}@{}{}",
                row.text(0).expect("a facet"),
                row.int(1).expect("a place"),
                row.opt_text(2).expect("its table").map(|o| format!(" in {o}")).unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(placed, ["camera@0 in shot", "tags@0", "tags@1", "title@0"]);
    let kept: Vec<String> = raw
        .read_one(
            "SELECT field FROM layer_fields WHERE value IS NOT NULL ORDER BY field",
            &[],
        )
        .expect("the fields")
        .iter()
        .map(|row| row.text(0).expect("a field"))
        .collect();
    assert_eq!(
        kept,
        ["payload"],
        "a scalar field is kept only as facet values"
    );
    assert_eq!(count(&raw, "SELECT COUNT(*) FROM layer_fields"), 3);
    assert_eq!(
        count(
            &raw,
            "SELECT COUNT(width) FROM r_metadata_mock_sidecar_shot"
        ),
        1
    );
    assert!(
        raw.read_one("SELECT camera FROM r_metadata_mock_sidecar_shot", &[])
            .is_err(),
        "a facet field is no column of its table"
    );
    assert!(
        raw.read_one("SELECT COUNT(*) FROM records", &[]).is_err(),
        "no record is kept whole"
    );
}

fn bad_place() -> PlaceValue {
    PlaceValue {
        geometry: Geometry {
            kind: "nowhere".to_string(),
            ..Geometry::default()
        },
        reason: names::place_reason::TAKEN_AT.to_string(),
        via: "test".to_string(),
        ..PlaceValue::default()
    }
}

#[test]
fn a_layer_is_written_whole_or_not_at_all() {
    let mut s = store();
    add(&mut s, &["a"]);
    s.declare_records(META, &[decl::<ShotV1>(1)]).expect("made");
    let whole = item("a");
    let write = |title: &str, camera: &str, key: &str, places: Vec<PlaceValue>| {
        let mut record = own(&[ShotV1 {
            camera: Some(camera.to_string()),
            width: Some(1),
        }]);
        record.fields.set("title", title);
        let part = Part {
            key: key.to_string(),
            title: key.to_string(),
            item_kind: "mockstill".to_string(),
            selector: Selector::time(0, Some(1_000)),
            ..Part::default()
        };
        LayerWrite {
            record: Some(record),
            layer: Enrichment {
                places,
                ..Enrichment::default()
            },
            parts: Some(vec![parts::item(
                &Providers::default(),
                &whole,
                META,
                &part,
            )]),
        }
    };
    s.write_record("a", META, &write("One", "K-1", "1", Vec::new()))
        .expect("the first");
    let before = s.record("a", META).expect("read");
    let values = s.values("a").expect("values");
    let parts_before = s.parts("a").expect("parts");
    assert!(
        s.write_record("a", META, &write("Two", "K-2", "2", vec![bad_place()]))
            .is_err(),
        "a place with no geometry fails the write"
    );
    assert_eq!(
        s.record("a", META).expect("read"),
        before,
        "the record as it was"
    );
    assert_eq!(
        s.values("a").expect("values"),
        values,
        "its values as they were"
    );
    assert_eq!(
        s.parts("a").expect("parts"),
        parts_before,
        "its parts as they were"
    );
}

/// An enricher that keeps the record each run sees.
struct Recorder {
    seen: Arc<Mutex<Vec<Map>>>,
}

impl Enricher for Recorder {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        let mut info = MockEnricher.describe()?;
        info.id = "recorder".to_string();
        Ok(info)
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = job;
        self.seen.lock().expect("seen").push(input.record()?);
        Ok(Enrichment::default())
    }
}

#[test]
fn an_enricher_sees_the_items_facts_and_merged_record() {
    let src = index::source(&[
        ("a.mock", "#title A fox\nbody"),
        ("a.mock.meta", "title = Red fox\nyear = 2026"),
    ]);
    let mut providers = index::providers(&src);
    providers
        .add_metadata(Arc::new(index::Scored::sidecar(100)))
        .expect("the sidecar");
    let seen = Arc::new(Mutex::new(Vec::new()));
    providers
        .add_enricher(Arc::new(Recorder {
            seen: Arc::clone(&seen),
        }))
        .expect("the recorder");
    let mut s = store();
    let report = index::run_scan(&mut s, &providers, &index::library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 1);
    let record = ItemRecord::from_map(&seen[0]).expect("an item record");
    assert_eq!(
        record.facts.get("title"),
        Some(&Value::from("A fox")),
        "the probe's facts"
    );
    assert!(record.facts.get("bytes").is_some());
    assert_eq!(
        record.record.fields.get("title"),
        Some(&Value::from("Red fox")),
        "the merged record"
    );
    assert_eq!(record.record.fields.get("year"), Some(&Value::from("2026")));
}

#[test]
fn a_table_made_again_queues_its_enrichers_jobs_again() {
    let src = index::source(&[("a.mock", "red fox")]);
    let mut providers = index::providers(&src);
    providers
        .add_enricher(Arc::new(Declaring { version: 1 }))
        .expect("the enricher");
    let mut s = store();
    records::register(&mut s, &providers).expect("registered");
    let report = index::run_scan(&mut s, &providers, &index::library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    let item = report.new[0].clone();
    assert_eq!(
        shots::<ShotV1>(&s, &item, "enricher:declaring")[0].width,
        Some(7)
    );

    let mut providers = index::providers(&src);
    providers
        .add_enricher(Arc::new(Declaring { version: 3 }))
        .expect("the enricher, changed");
    records::register(&mut s, &providers).expect("registered again");
    let idle: Vec<(String, String, i32)> = s
        .jobs(Some(state::QUEUED))
        .expect("jobs")
        .into_iter()
        .map(|j| (j.item, j.task, j.priority))
        .collect();
    assert_eq!(
        idle,
        [(
            item.clone(),
            "enricher:declaring".to_string(),
            priority::IDLE
        )]
    );
    assert_eq!(s.stale(&item).expect("stale"), ["enricher:declaring"]);
}

/// An enricher whose table is the first shot table at version 1 and the third at version 3.
struct Declaring {
    version: u32,
}

impl Enricher for Declaring {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        let mut info = MockEnricher.describe()?;
        info.id = "declaring".to_string();
        info.records = vec![if self.version == 1 {
            decl::<ShotV1>(1)
        } else {
            decl::<ShotV3>(self.version)
        }];
        Ok(info)
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = (job, input);
        Ok(Enrichment {
            own: vec![
                OwnRows::of(
                    "shot",
                    &[ShotV1 {
                        camera: None,
                        width: Some(7),
                    }],
                )
                .expect("rows"),
            ],
            ..Enrichment::default()
        })
    }
}

/// The mock content type sending a shot row per probe: none at version 0, the first shot table at 1, the second at
/// 2, and the second with an index on the width at 3.
struct Tabled {
    version: u32,
}

impl ContentType for Tabled {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut info = index::TestType::new("mock").describe()?;
        info.records = shot_decls(self.version);
        Ok(info)
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        index::TestType::new("mock").recognise(probe)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        index::TestType::new("mock").icon(item)
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let mut probed = index::TestType::new("mock").probe(stream)?;
        probed.own = shot_rows(self.version);
        Ok(probed)
    }
}

/// An enricher sending a shot row per run, versioned as [`Tabled`].
struct Filling {
    version: u32,
}

impl Enricher for Filling {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        let mut info = MockEnricher.describe()?;
        info.id = "filling".to_string();
        info.records = shot_decls(self.version);
        Ok(info)
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = (job, input);
        Ok(Enrichment {
            own: shot_rows(self.version),
            ..Enrichment::default()
        })
    }
}

const FILLING: &str = "enricher:filling";

fn shot_decls(version: u32) -> Vec<RecordDecl> {
    match version {
        0 => Vec::new(),
        1 => vec![decl::<ShotV1>(1)],
        2 => vec![decl::<ShotV2>(2)],
        _ => vec![decl::<ShotV2>(version).index(&["width"])],
    }
}

fn shot_rows(version: u32) -> Vec<OwnRows> {
    match version {
        0 => Vec::new(),
        1 => vec![OwnRows::of("shot", &[filled_v1()]).expect("rows")],
        _ => vec![OwnRows::of("shot", &[filled_v2()]).expect("rows")],
    }
}

fn filled_v1() -> ShotV1 {
    ShotV1 {
        camera: None,
        width: Some(7),
    }
}

fn filled_v2() -> ShotV2 {
    ShotV2 {
        camera: None,
        width: Some(7),
        height: Some(5),
    }
}

/// The memory source, the shot-sending type at `type_version` and the enricher at `enricher_version`.
fn tabled(src: &MemorySource, type_version: u32, enricher_version: u32) -> Providers {
    let mut providers = Providers::default();
    providers
        .add_source(index::SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers
        .add_content_type(
            Arc::new(Tabled {
                version: type_version,
            }),
            0,
        )
        .expect("the type");
    providers
        .add_enricher(Arc::new(Filling {
            version: enricher_version,
        }))
        .expect("the enricher");
    providers
}

/// `task`'s queued jobs: item and priority.
fn queued(s: &SqlStore, task: &str) -> Vec<(String, i32)> {
    s.jobs(Some(state::QUEUED))
        .expect("jobs")
        .into_iter()
        .filter(|j| j.task == task)
        .map(|j| (j.item, j.priority))
        .collect()
}

/// Scans `src` with `providers` and runs every job, idle ones included; answers the scan.
fn scan_and_run(s: &mut SqlStore, providers: &Providers) -> ScanReport {
    let report = index::run_scan(s, providers, &index::library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(s, providers, &report.new)
        .expect("queued");
    scheduler.run(s, providers, true).expect("ran");
    report
}

#[test]
fn a_types_table_new_to_the_catalog_fills_in_for_the_items_scanned_before() {
    let src = index::source(&[("a.mock", "red fox")]);
    let db = TempDb::new("records-new-type-table");
    let mut s = db.open();
    let before = tabled(&src, 0, 0);
    records::register(&mut s, &before).expect("registered");
    scan_and_run(&mut s, &before);
    let item = index::id_of(&s, "a.mock");
    assert!(shots::<ShotV1>(&s, &item, TYPE).is_empty());

    let after = tabled(&src, 1, 0);
    records::register(&mut s, &after).expect("registered with the table");
    let rescan = scan_and_run(&mut s, &after);
    assert_eq!(
        rescan.changed,
        core::slice::from_ref(&item),
        "its entry is read again"
    );
    assert_eq!(shots::<ShotV1>(&s, &item, TYPE), [filled_v1()]);
    drop(s);

    let mut s = db.open();
    records::register(&mut s, &after).expect("opened again");
    let again = index::run_scan(&mut s, &after, &index::library());
    assert!(
        again.changed.is_empty(),
        "the same declaration reads nothing again"
    );
    assert_eq!(again.unchanged, 1);
}

#[test]
fn an_enrichers_table_new_to_the_catalog_queues_its_done_jobs_again() {
    let src = index::source(&[("a.mock", "red fox")]);
    let db = TempDb::new("records-new-enricher-table");
    let mut s = db.open();
    let before = tabled(&src, 0, 0);
    records::register(&mut s, &before).expect("registered");
    scan_and_run(&mut s, &before);
    let item = index::id_of(&s, "a.mock");
    assert!(shots::<ShotV1>(&s, &item, FILLING).is_empty());

    let after = tabled(&src, 0, 1);
    records::register(&mut s, &after).expect("registered with the table");
    assert_eq!(queued(&s, FILLING), [(item.clone(), priority::IDLE)]);
    Scheduler::new(ComputeProfile::default())
        .run(&mut s, &after, true)
        .expect("ran");
    assert_eq!(shots::<ShotV1>(&s, &item, FILLING), [filled_v1()]);
    drop(s);

    let mut s = db.open();
    records::register(&mut s, &after).expect("opened again");
    assert!(
        queued(&s, FILLING).is_empty(),
        "the same declaration queues nothing"
    );
}

#[test]
fn columns_added_fill_in_for_the_rows_kept_and_an_index_alone_recomputes_nothing() {
    let src = index::source(&[("a.mock", "red fox")]);
    let mut s = store();
    let first = tabled(&src, 1, 1);
    records::register(&mut s, &first).expect("registered");
    scan_and_run(&mut s, &first);
    let item = index::id_of(&s, "a.mock");
    assert_eq!(shots::<ShotV1>(&s, &item, TYPE), [filled_v1()]);

    let grown = tabled(&src, 2, 2);
    records::register(&mut s, &grown).expect("registered with a column added");
    assert_eq!(queued(&s, FILLING), [(item.clone(), priority::IDLE)]);
    let rescan = scan_and_run(&mut s, &grown);
    assert_eq!(
        rescan.changed,
        core::slice::from_ref(&item),
        "its entry is read again"
    );
    assert_eq!(shots::<ShotV2>(&s, &item, TYPE), [filled_v2()]);
    assert_eq!(shots::<ShotV2>(&s, &item, FILLING), [filled_v2()]);

    let indexed = tabled(&src, 3, 3);
    records::register(&mut s, &indexed).expect("registered with an index added");
    assert!(queued(&s, FILLING).is_empty(), "an index changes no answer");
    let again = index::run_scan(&mut s, &indexed, &index::library());
    assert!(again.changed.is_empty(), "{:?}", again.changed);
    assert!(
        s.record_tables()
            .expect("the registry")
            .iter()
            .all(|t| t.declared == 3),
        "each table is the third declaration's"
    );
}

#[test]
fn only_the_node_declaring_the_higher_version_recomputes() {
    let src = index::source(&[("a.mock", "red fox")]);
    let db = TempDb::new("records-older-node");
    let mut s = db.open();
    let before = tabled(&src, 0, 0);
    records::register(&mut s, &before).expect("registered");
    scan_and_run(&mut s, &before);
    let item = index::id_of(&s, "a.mock");

    let newer = tabled(&src, 2, 2);
    records::register(&mut s, &newer).expect("the newer node");
    assert_eq!(queued(&s, FILLING), [(item.clone(), priority::IDLE)]);
    let rescan = scan_and_run(&mut s, &newer);
    assert_eq!(rescan.changed, core::slice::from_ref(&item));
    assert_eq!(shots::<ShotV2>(&s, &item, TYPE), [filled_v2()]);
    assert_eq!(shots::<ShotV2>(&s, &item, FILLING), [filled_v2()]);

    let mut older_node = db.open();
    let older = tabled(&src, 1, 1);
    let notices = records::register(&mut older_node, &older).expect("the older node");
    assert!(notices.is_empty(), "{notices:?}");
    assert!(queued(&older_node, FILLING).is_empty());
    assert!(older_node.stale(&item).expect("stale").is_empty());
    let again = index::run_scan(&mut older_node, &older, &index::library());
    assert!(again.changed.is_empty(), "{:?}", again.changed);
    assert_eq!(
        shots::<ShotV2>(&older_node, &item, TYPE),
        [filled_v2()],
        "the newer node's rows stand"
    );
}

/// The mock sidecar with the shot table, sending a shot row with every record it reads.
struct Paired;

impl Metadata for Paired {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        let mut info = MockMetadata::sidecar().describe()?;
        info.records = shot_decls(1);
        Ok(info)
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        MockMetadata::sidecar().find(item, at)
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let mut record = MockMetadata::sidecar().read(item, key, at)?;
        record.own = shot_rows(1);
        Ok(record)
    }
}

/// The stamp the memory source gives a file never changed.
const UNCHANGED: &str = "v1";

/// Writes into `db`, never opened by the store, a catalog as a build from before providers' tables left it: schema
/// version 3's layout, with an item of the mock type for each of `keys`, its entry at the stamp the memory source
/// still gives it. Each is linked to the mock sidecar, and those of `recorded` hold the sidecar's record, with a title;
/// each has a done hash job, and a done [`FILLING`] job with that enricher's values. No layer of the type holds a
/// record and no job's task is the type. Answers the items.
fn written_before_tables(db: &TempDb, keys: &[&str], recorded: &[&str]) -> Vec<String> {
    let mut ids = Vec::new();
    db.raw()
        .write(|tx| {
            old_layout(tx)?;
            let owned: Vec<String> = keys.iter().map(|k| (*k).to_string()).collect();
            ids = scanned_before_tables(tx, &owned)?;
            for (key, id) in keys.iter().zip(ids.clone()) {
                let link = MetaLink {
                    item: id.clone(),
                    provider: "mock-sidecar".to_string(),
                    key: format!("{key}.meta"),
                    confidence: 100,
                    chosen_by: AUTO.to_string(),
                    locked: false,
                    state: link_state::LINKED.to_string(),
                };
                tx.execute(
                    "INSERT INTO links (item, provider, link) VALUES ($1, $2, $3)",
                    &[
                        Sql::from(id.as_str()),
                        Sql::from(link.provider.as_str()),
                        v3::bytes(&link),
                    ],
                )?;
                if recorded.contains(key) {
                    let mut fields = Map::new();
                    fields.set("title", *key);
                    let record = Record {
                        fields,
                        ..Record::default()
                    };
                    tx.execute(
                        "INSERT INTO records (item, layer, record) VALUES ($1, $2, $3)",
                        &[Sql::from(id.as_str()), Sql::from(META), v3::bytes(&record)],
                    )?;
                }
                v3::layer_rows(tx, &id, FILLING, &facets(vec![text("labels", "red fox")]))?;
                for task in ["hash", FILLING] {
                    // As the store added a job: a row for the database to number, then the job under that number.
                    let number = tx
                        .query_opt(
                            "INSERT INTO jobs (item, task, state, priority, job) VALUES ($1, $2, $3, $4, $5) \
                             RETURNING id",
                            &[
                                Sql::from(id.as_str()),
                                Sql::from(task),
                                Sql::from(state::DONE),
                                Sql::from(priority::INGEST),
                                Sql::Bytes(Vec::new()),
                            ],
                        )?
                        .expect("a job's id")
                        .int(0)?;
                    let job = areyto_core::jobs::Job {
                        id: number,
                        item: id.clone(),
                        task: task.to_string(),
                        state: state::DONE.to_string(),
                        priority: priority::INGEST,
                        attempts: 1,
                        ..areyto_core::jobs::Job::default()
                    };
                    tx.execute(
                        "UPDATE jobs SET job = $2 WHERE id = $1",
                        &[Sql::from(number), v3::bytes(&job)],
                    )?;
                }
            }
            Ok::<_, coqui_db::Error>(())
        })
        .expect("the old catalog is written");
    ids
}

/// Schema version 3's tables, recording that version alone.
fn old_layout(tx: &mut coqui_db::Transaction<'_>) -> coqui_db::Result<()> {
    let sqlite = tx.dialect() == coqui_db::Dialect::Sqlite;
    tx.batch(if sqlite { v3::SQLITE } else { v3::POSTGRES })?;
    tx.execute(
        &format!("INSERT INTO {} (version) VALUES ($1)", v3::VERSION_TABLE),
        &[Sql::Int(v3::VERSION)],
    )?;
    Ok(())
}

/// The items of the mock type scanned from `keys` of the memory source, and their entries at [`UNCHANGED`], as schema
/// version 3 keeps them, a few hundred to a statement; answers their ids.
fn scanned_before_tables(
    tx: &mut coqui_db::Transaction<'_>,
    keys: &[String],
) -> coqui_db::Result<Vec<String>> {
    let mut ids = Vec::new();
    for some in keys.chunks(500) {
        let (mut items, mut item_values) = (Vec::new(), Vec::new());
        let (mut entries, mut entry_values) = (Vec::new(), Vec::new());
        for key in some {
            let id = format!("{}:{}:{key}", index::LIBRARY, index::SOURCE);
            let scanned = Item {
                library: Some(index::LIBRARY.to_string()),
                source: Some(SourceRef {
                    source: index::SOURCE.to_string(),
                    key: key.clone(),
                    stamp: UNCHANGED.to_string(),
                }),
                format: Some("application/x-mock".to_string()),
                ..item(&id)
            };
            // The columns `v3::item_row` writes, in its order.
            let row = [
                Sql::from(id.as_str()),
                Sql::from(scanned.content_type.as_str()),
                Sql::from(scanned.item_kind.as_str()),
                Sql::from(scanned.shape.temporality.as_str()),
                Sql::from(scanned.shape.structure.as_str()),
                Sql::Null,
                Sql::from(index::LIBRARY),
                Sql::Null,
                Sql::Null,
                Sql::Null,
                v3::bytes(&scanned),
            ];
            items.push(places(item_values.len(), row.len()));
            item_values.extend(row);
            let row = [
                Sql::from(index::SOURCE),
                Sql::from(key.as_str()),
                Sql::from(UNCHANGED),
                Sql::from(id.as_str()),
            ];
            entries.push(places(entry_values.len(), row.len()));
            entry_values.extend(row);
            ids.push(id);
        }
        tx.execute(
            &format!(
                "INSERT INTO items (id, content_type, item_kind, temporality, structure, title, library, parent, \
                 hash, part_layer, item) VALUES {}",
                items.join(", ")
            ),
            &item_values,
        )?;
        tx.execute(
            &format!(
                "INSERT INTO entries (source, key, stamp, item) VALUES {}",
                entries.join(", ")
            ),
            &entry_values,
        )?;
    }
    Ok(ids)
}

/// `($n, ...)` for `count` parameters after the first `before`.
fn places(before: usize, count: usize) -> String {
    let numbers: Vec<String> = (before + 1..=before + count)
        .map(|n| format!("${n}"))
        .collect();
    format!("({})", numbers.join(", "))
}

/// The stamps of `items`' entries, in their order.
fn stamps(s: &SqlStore, items: &[String]) -> Vec<String> {
    let entries = s.entries(index::SOURCE).expect("entries");
    items
        .iter()
        .map(|id| {
            entries
                .iter()
                .find(|e| e.item.as_deref() == Some(id.as_str()))
                .map(|e| e.stamp.clone())
                .unwrap_or_else(|| panic!("no entry of {id}"))
        })
        .collect()
}

#[test]
fn a_catalog_written_before_providers_tables_fills_in_its_types_table() {
    let src = index::source(&[("a.mock", "red fox"), ("b.mock", "grey wolf")]);
    let db = TempDb::new("records-before-tables-type");
    let items = written_before_tables(&db, &["a.mock", "b.mock"], &["a.mock"]);
    let mut s = db.open();
    assert!(
        items
            .iter()
            .all(|id| s.record(id, TYPE).expect("a record").is_none()),
        "no layer of the type holds a record"
    );
    assert!(
        values_of(&s, &items[0], "title").contains(&format!("{META}=a.mock")),
        "the sidecar's values stand: {:?}",
        values_of(&s, &items[0], "title")
    );

    let providers = tabled(&src, 1, 1);
    records::register(&mut s, &providers).expect("registered with the tables");
    assert_eq!(
        stamps(&s, &items),
        ["", ""],
        "every item of the type is read again"
    );
    assert_eq!(
        queued(&s, FILLING),
        items
            .iter()
            .map(|id| (id.clone(), priority::IDLE))
            .collect::<Vec<_>>(),
        "the enricher's done jobs are queued again"
    );
    let rescan = scan_and_run(&mut s, &providers);
    assert_eq!(rescan.changed, items);
    for id in &items {
        assert_eq!(shots::<ShotV1>(&s, id, TYPE), [filled_v1()], "{id}");
        assert_eq!(shots::<ShotV1>(&s, id, FILLING), [filled_v1()], "{id}");
    }
    drop(s);

    let mut s = db.open();
    records::register(&mut s, &providers).expect("opened again");
    assert!(
        queued(&s, FILLING).is_empty(),
        "the same declaration queues nothing"
    );
    let again = index::run_scan(&mut s, &providers, &index::library());
    assert!(again.changed.is_empty(), "{:?}", again.changed);
    assert_eq!(again.unchanged, 2);
}

#[test]
fn a_metadata_providers_new_table_fills_in_for_every_item_linked_to_it() {
    let src = index::source(&[
        ("a.mock", "red fox"),
        ("b.mock", "grey wolf"),
        ("a.mock.meta", "title=Red fox"),
        ("b.mock.meta", "title=Grey wolf"),
    ]);
    let db = TempDb::new("records-before-tables-metadata");
    // b's link stands though its record was never written: the read failed, or the catalog lost it.
    let items = written_before_tables(&db, &["a.mock", "b.mock"], &["a.mock"]);
    let mut s = db.open();
    let mut providers = index::providers(&src);
    providers
        .add_metadata(Arc::new(Paired))
        .expect("the metadata provider");
    records::register(&mut s, &providers).expect("registered with the table");
    assert_eq!(
        stamps(&s, &items),
        ["", ""],
        "every item linked to the provider is read again"
    );
    let rescan = index::run_scan(&mut s, &providers, &index::library());
    assert_eq!(rescan.changed, items);
    for id in &items {
        assert_eq!(shots::<ShotV1>(&s, id, META), [filled_v1()], "{id}");
    }
}

/// More items of one type than one statement may carry as parameters on SQLite (32 766); PostgreSQL allows twice
/// that, and the same batches serve it.
const MANY: usize = 33_000;

#[test]
fn every_item_of_a_type_larger_than_a_statements_parameters_is_read_again() {
    let db = TempDb::new("records-before-tables-many");
    db.raw()
        .write(|tx| {
            old_layout(tx)?;
            let keys: Vec<String> = (0..MANY).map(|n| format!("{n}.mock")).collect();
            scanned_before_tables(tx, &keys)?;
            Ok::<_, coqui_db::Error>(())
        })
        .expect("the old catalog is written");
    let mut s = db.open();
    records::register(&mut s, &tabled(&index::source(&[]), 1, 0))
        .expect("registered with the table");
    assert_eq!(
        count(&db.raw(), "SELECT COUNT(*) FROM entries WHERE stamp = ''"),
        i64::try_from(MANY).expect("a count")
    );
}
