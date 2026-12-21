//! A catalog written in the layout of schema version 3, by raw SQL with every model as a wire blob, or of version 5,
//! nine of its tables kept as records, opens with the store and reads back whole, takes new rows after its own and
//! lets its items go; and each layout was, row for row, what the store wrote at its version. Runs on the backend the
//! run chose (`AREYTO_TEST_POSTGRES_URL`).

mod common;

extern crate alloc;

use alloc::collections::BTreeMap;
use core::time::Duration;
use std::io::Write as _;

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::Value;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::Node;
use areyto_core::profile::DeviceLimit;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::store::{AccessChange, Dialect};
use areyto_core::{Error, LayerWrite, SqlStore, Store, times, views};
use common::v3::{
    ACCESS_KIND, CUTTER, Catalog, LEASE, PLACE_INDEX, SOURCE, TABLES, VERSION, VERSION_TABLE,
};
use common::*;
use common::{v5, v7};
use coqui_db::{Database, Row, Value as Sql};

/// A catalog of the test's own holding the version 3 fixture, never opened by the store before.
fn fixture(name: &str) -> (TempDb, Catalog) {
    let db = TempDb::new(name);
    let catalog = Catalog::new();
    catalog.write(&db.raw());
    (db, catalog)
}

/// A catalog of the test's own holding the version 5 fixture, never opened by the store before, and the models it
/// reads back: its audit line's time, kept as Unix seconds in a double, to the nearest microsecond.
fn fixture5(name: &str) -> (TempDb, Catalog) {
    let db = TempDb::new(name);
    let mut catalog = Catalog::new();
    v5::write(&catalog, &db.raw());
    catalog.audit.at = at("2026-12-06T21:00:00.123457Z");
    (db, catalog)
}

/// Each instant the upgraded catalog keeps in columns, as whole seconds and the nanoseconds its blob held: the whole's
/// time, its value's `at`, a person's last play and the audit line's `at`.
fn instants_are_exact(db: &TempDb, c: &Catalog) {
    let raw = db.raw();
    let time = &c.layer.times[0];
    let whole = format!("item = '{}'", c.whole.id);
    assert_eq!(kept(&raw, "times", "time_start", &whole), spec(time.start));
    assert_eq!(
        kept(&raw, "times", "time_end", &whole),
        spec(time.end.expect("an end"))
    );
    let value_at = c.layer.facets[0].at.expect("a value's at");
    assert_eq!(
        kept(
            &raw,
            "facet_values",
            "value_at",
            &format!("{whole} AND value_at IS NOT NULL")
        ),
        spec(value_at)
    );
    assert_eq!(
        kept(&raw, "user_state", "last_played", &whole),
        spec(c.user_state.last_played.expect("a last play"))
    );
    assert_eq!(kept(&raw, "audit", "at", "id > 0"), spec(c.audit.at));
}

fn ids(store: &SqlStore, query: Query) -> Vec<String> {
    store.query(&query).expect("a query").ids
}

fn one(term: Term) -> Query {
    Query {
        all: vec![term],
        ..Query::default()
    }
}

/// The whole's values that stand, as `values` orders them: by facet, then value. The record's scalar fields are values
/// of its layer, as the upgrade writes them.
fn standing(c: &Catalog) -> Vec<FacetValue> {
    let mut values: Vec<FacetValue> = c
        .layer
        .facets
        .iter()
        .filter(|v| !(v.facet == c.rejected.0 && v.value == Value::from(c.rejected.1.as_str())))
        .map(|v| FacetValue {
            source: ENRICHER.to_string(),
            ..v.clone()
        })
        .collect();
    let (layer, record) = &c.record;
    values.extend(record.fields.iter().map(|field| FacetValue {
        facet: field.key().to_string(),
        value: field.value().clone(),
        source: layer.clone(),
        ..FacetValue::default()
    }));
    values.sort_by(|a, b| a.facet.cmp(&b.facet));
    values
}

#[test]
fn a_version_3_catalog_opens_and_reads_back_whole() {
    let (db, c) = fixture("v3-reads");
    reads_back_whole(&db.open(), &c);
    instants_are_exact(&db, &c);
}

/// Version 4 is version 3 with SQLite's texts found by `text_rows`; the catalog as a version 4 build left it.
#[test]
fn a_version_4_catalog_opens_and_reads_back_whole() {
    let (db, c) = fixture("v4-reads");
    db.raw()
        .write(|tx| {
            if tx.dialect() == Dialect::Sqlite {
                tx.batch(
                    "CREATE TABLE text_rows (id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL); \
                     CREATE INDEX text_rows_item ON text_rows (item, source); \
                     INSERT INTO text_rows (id, item, source) SELECT rowid, item, source FROM texts;",
                )?;
            }
            tx.execute(&format!("UPDATE {VERSION_TABLE} SET version = 4"), &[])
        })
        .expect("the catalog as version 4 left it");
    reads_back_whole(&db.open(), &c);
    instants_are_exact(&db, &c);
}

#[test]
fn a_version_5_catalog_opens_and_reads_back_whole() {
    let (db, c) = fixture5("v5-reads");
    reads_back_whole(&db.open(), &c);
    instants_are_exact(&db, &c);
}

/// A version 5 audit line's time, kept as Unix seconds in a double, is copied into whole seconds and nanoseconds, to
/// the nearest microsecond.
#[test]
fn a_version_5_audit_time_is_copied_into_seconds_and_nanoseconds() {
    let (db, c) = fixture5("v5-audit-at");
    drop(db.open());
    assert_eq!(kept(&db.raw(), "audit", "at", "id > 0"), spec(c.audit.at));
}

/// The first and last years a catalog keeps copy from a version 5 audit's double: 1600, before 1970, and the last
/// half second of 9999.
#[test]
fn a_version_5_audit_time_of_any_year_kept_is_copied() {
    for (name, seconds, time) in [
        ("v5-at-1600", -11_676_096_000.0, "1600-01-01T00:00:00Z"),
        ("v5-at-9999", 253_402_300_799.5, "9999-12-31T23:59:59.5Z"),
    ] {
        let (db, mut c) = fixture5(name);
        db.raw()
            .write(|tx| tx.execute("UPDATE audit SET at = $1", &[Sql::Real(seconds)]))
            .expect("the time");
        let s = db.open();
        c.audit.at = at(time);
        assert_eq!(
            s.audit(None).expect("the audit"),
            core::slice::from_ref(&c.audit),
            "{time}"
        );
        assert_eq!(kept(&db.raw(), "audit", "at", "id > 0"), spec(c.audit.at));
    }
}

/// A version 5 audit time outside the years a catalog keeps (0000 to 9999) refuses the upgrade naming the table and
/// the field; every row stays, and the catalog opens once the row is mended.
#[test]
fn a_version_5_time_out_of_range_refuses_the_upgrade_and_keeps_every_row() {
    // The years 33658 and -1199.
    for (name, seconds) in [("v5-at-late", 1e12), ("v5-at-early", -1e11)] {
        let (db, c) = fixture5(name);
        let raw = db.raw();
        let good = raw.read_one("SELECT at FROM audit", &[]).expect("the line")[0]
            .real(0)
            .expect("Unix seconds");
        raw.write(|tx| tx.execute("UPDATE audit SET at = $1", &[Sql::Real(seconds)]))
            .expect("a time no catalog keeps");
        let refused = db
            .try_open(areyto_core::Settings::default())
            .expect_err("the upgrade is refused");
        let message = refused.to_string();
        assert!(
            message.contains("audit") && message.contains(" at "),
            "names the table and the field: {message}"
        );
        for (table, _, _) in v5::TABLES {
            let kept = raw
                .read_one(&format!("SELECT COUNT(*) FROM {table}"), &[])
                .unwrap_or_else(|e| panic!("{table} is still there: {e}"))[0]
                .int(0)
                .expect("a count");
            assert!(kept > 0, "{table} keeps its rows");
        }
        raw.write(|tx| tx.execute("UPDATE audit SET at = $1", &[Sql::Real(good)]))
            .expect("the time mended");
        let s = db.open();
        assert_eq!(
            s.audit(None).expect("the audit"),
            core::slice::from_ref(&c.audit)
        );
    }
}

fn reads_back_whole(s: &SqlStore, c: &Catalog) {
    let whole = c.whole.id.as_str();

    assert_eq!(
        s.item(&c.container.id).expect("read"),
        Some(c.container.clone())
    );
    assert_eq!(s.item(whole).expect("read"), Some(c.whole.clone()));
    assert_eq!(s.item(&c.twin.id).expect("read"), Some(c.twin.clone()));
    assert_eq!(s.item(&c.part.id).expect("read"), Some(c.part.clone()));
    assert_eq!(
        s.parts(whole).expect("parts"),
        core::slice::from_ref(&c.part)
    );
    assert_eq!(
        s.duplicates().expect("duplicates"),
        [[c.twin.id.clone(), c.whole.id.clone()]]
    );

    assert_eq!(s.facet_def("labels").expect("read"), Some(c.def.clone()));
    assert_eq!(s.values(whole).expect("values"), standing(c));
    assert_eq!(
        s.values(&c.part.id).expect("values"),
        [FacetValue {
            source: CUTTER.to_string(),
            ..c.part_layer.facets[0].clone()
        }]
    );
    assert_eq!(s.places(whole).expect("places"), c.layer.places);

    let all = s.query(&Query::default()).expect("every item");
    assert_eq!(all.ids.len(), 4);
    let counts: Vec<(String, String, u64)> = all
        .counts
        .iter()
        .map(|n| (n.facet.clone(), n.value.clone(), n.count))
        .collect();
    let expected: Vec<(String, String, u64)> = [
        ("count", "3"),
        ("labels", "red fox"),
        ("mood", "calm"),
        ("title", "Red fox"),
        ("wild", "true"),
        ("year", "2026"),
    ]
    .iter()
    .map(|(f, v)| ((*f).to_string(), (*v).to_string(), 1))
    .collect();
    assert_eq!(counts, expected, "the rejected value is not counted");
    assert_eq!(all.views, views::applicable(true, true, true));

    assert_eq!(ids(s, one(Term::new("labels", op::EQ, "red fox"))), [whole]);
    assert!(ids(s, one(Term::new("labels", op::EQ, "grey wolf"))).is_empty());
    assert_eq!(ids(s, one(Term::new("count", op::GE, "3"))), [whole]);
    assert_eq!(
        ids(s, one(Term::new(field::ANY_TEXT, op::TEXT, "fox"))),
        [whole]
    );
    assert!(ids(s, one(Term::new(field::ANY_TEXT, op::TEXT, "wolf"))).is_empty());
    assert_eq!(
        ids(s, one(Term::new(field::ANY_TEXT, op::TEXT, "calm"))),
        [c.part.id.as_str()]
    );
    assert_eq!(
        ids(
            s,
            one(Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19"))
        ),
        [whole]
    );
    assert_eq!(
        ids(s, one(Term::new(field::ANY_TIME, op::DURING, "2026-12"))),
        [whole]
    );
    assert_eq!(
        ids(s, one(Term::new(field::PART, op::EXISTS, ""))),
        [c.part.id.as_str()]
    );
    let days = s
        .histogram(&Query::default(), times::unit::DAY, None)
        .expect("a histogram");
    assert_eq!(
        days.iter()
            .map(|b| (b.label.as_str(), b.count))
            .collect::<Vec<_>>(),
        [("2026-12-05", 1)]
    );
    let cells = s.clusters(&Query::default(), 0).expect("clusters");
    assert_eq!(cells.iter().map(|c| c.count).collect::<Vec<_>>(), [1]);
    let graph = s.graph(&Query::default()).expect("a graph");
    assert_eq!(graph.nodes, c.layer.entities);
    assert_eq!(graph.edges, c.layer.relations);
    let lines = s.lines(&Query::default()).expect("lines");
    assert_eq!(
        lines
            .iter()
            .map(|l| (l.from.as_str(), l.to.as_str(), l.bytes, l.items))
            .collect::<Vec<_>>(),
        [("10.0.0.1", "10.0.0.2", 1_500, 1)]
    );

    assert_eq!(s.entries(SOURCE).expect("entries"), c.entries);
    assert_eq!(
        s.records(whole).expect("records"),
        core::slice::from_ref(&c.record)
    );
    assert_eq!(
        s.record(whole, &c.record.0).expect("a record"),
        Some(c.record.1.clone()),
        "read back field for field from its tables"
    );
    assert_eq!(
        s.links(whole).expect("links"),
        core::slice::from_ref(&c.link)
    );
    assert_eq!(
        s.stale(whole).expect("stale"),
        core::slice::from_ref(&c.stale)
    );
    assert_eq!(s.jobs(None).expect("jobs"), c.jobs);
    assert_eq!(
        s.jobs(Some(state::QUEUED)).expect("jobs"),
        core::slice::from_ref(&c.jobs[1])
    );
    assert_eq!(s.job(1).expect("a job"), Some(c.jobs[0].clone()));
    assert_eq!(s.nodes().expect("nodes"), core::slice::from_ref(&c.node));
    assert_eq!(
        s.lease_holder(LEASE).expect("a lease"),
        Some(c.lease.0.clone())
    );
    assert_eq!(
        s.playlist(&c.playlist.id).expect("read"),
        Some(c.playlist.clone())
    );
    assert_eq!(
        s.user_state(&c.user_state.person, whole).expect("read"),
        Some(c.user_state.clone())
    );
    assert_eq!(
        s.audit(None).expect("the audit"),
        core::slice::from_ref(&c.audit)
    );
    assert_eq!(
        s.audit(Some(whole)).expect("the audit"),
        core::slice::from_ref(&c.audit)
    );
    let (family, id, value) = &c.setting;
    assert_eq!(s.setting(family, id).expect("read"), Some(value.clone()));
    assert_eq!(
        s.settings(family).expect("read"),
        [(id.clone(), value.clone())]
    );
    let event = s.event(1).expect("read").expect("the event");
    assert_eq!(
        (event.audience, event.event, event.at),
        c.event.clone(),
        "kept as written"
    );
    assert_eq!(s.last_event().expect("the last"), 1);
    let access = s.access_records(ACCESS_KIND).expect("records");
    assert_eq!(access.revision, 1);
    assert_eq!(access.records.len(), 1);
    assert_eq!(
        (access.records[0].key.as_str(), &access.records[0].record),
        ("k1", &c.access)
    );
    assert_eq!(
        s.collection(&c.manual.id).expect("read"),
        Some(c.manual.clone())
    );
    assert_eq!(
        s.collection(&c.smart.id).expect("read"),
        Some(c.smart.clone())
    );
    assert_eq!(
        s.collection_items(&c.manual.id).expect("members"),
        c.members
    );
    assert_eq!(s.collection_items(&c.smart.id).expect("members"), [whole]);
}

#[test]
fn a_version_3_catalog_takes_new_rows_after_its_own_and_lets_its_items_go() {
    let (db, c) = fixture("v3-writes");
    takes_new_rows_and_lets_items_go(&db, &c);
}

#[test]
fn a_version_5_catalog_takes_new_rows_after_its_own_and_lets_its_items_go() {
    let (db, c) = fixture5("v5-writes");
    takes_new_rows_and_lets_items_go(&db, &c);
}

fn takes_new_rows_and_lets_items_go(db: &TempDb, c: &Catalog) {
    let mut s = db.open();
    let whole = c.whole.id.as_str();

    let job = Job {
        item: c.twin.id.clone(),
        task: "hash".to_string(),
        state: state::QUEUED.to_string(),
        priority: priority::INGEST,
        ..Job::default()
    };
    assert_eq!(
        s.put_job(&job).expect("a new job"),
        3,
        "after the catalog's own"
    );
    assert_eq!(s.put_event("everyone", &c.event.1).expect("an event"), 2);
    s.put_audit(&c.audit).expect("a line");
    assert_eq!(s.audit(None).expect("the audit").len(), 2);
    let mut layer = facets(vec![text("labels", "red fox")]);
    layer.places.push(point(18.5, -66.2));
    s.write_layer(&c.twin.id, ENRICHER, &layer)
        .expect("a layer with a place, numbered after the catalog's");
    assert_eq!(s.places(&c.twin.id).expect("places"), layer.places);
    assert_eq!(
        ids(
            &s,
            one(Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19"))
        ),
        [c.twin.id.as_str(), whole]
    );
    s.reject(&c.twin.id, "labels", "red fox", PERSON)
        .expect("a rejection");
    assert_eq!(
        ids(&s, one(Term::new("labels", op::EQ, "red fox"))),
        [whole]
    );
    s.update_access(&[ACCESS_KIND], |_| {
        Ok::<_, Error>((
            vec![AccessChange::Put {
                kind: ACCESS_KIND.to_string(),
                key: "k2".to_string(),
                record: Value::from("made"),
            }],
            (),
        ))
    })
    .expect("a change");
    assert_eq!(s.access_revision(ACCESS_KIND).expect("a revision"), 2);
    assert!(
        !s.hold_lease(LEASE, "n2", Duration::from_secs(60), true)
            .expect("a try"),
        "the catalog's holder keeps its lease"
    );
    let worker = Node {
        id: "n2".to_string(),
        devices: vec![DeviceLimit {
            device: "cpu".to_string(),
            concurrency: 1,
        }],
        sources: vec![SOURCE.to_string()],
        ..Node::default()
    };
    let claimed: Vec<i64> = s
        .claim(&worker, Duration::from_secs(60), 10, false)
        .expect("a claim")
        .iter()
        .map(|j| j.id)
        .collect();
    assert_eq!(claimed, [2, 3]);

    s.remove_item(whole).expect("removed");
    assert_eq!(s.item(whole).expect("read"), None);
    assert_eq!(
        s.item(&c.part.id).expect("read"),
        None,
        "its part goes with it"
    );
    assert!(s.parts(whole).expect("parts").is_empty());
    assert!(s.values(whole).expect("values").is_empty());
    assert!(s.places(whole).expect("places").is_empty());
    assert!(s.records(whole).expect("records").is_empty());
    assert!(s.links(whole).expect("links").is_empty());
    assert!(s.stale(whole).expect("stale").is_empty());
    assert_eq!(
        s.user_state(&c.user_state.person, whole).expect("read"),
        None
    );
    assert_eq!(s.job(1).expect("read"), None);
    assert_eq!(
        s.collection_items(&c.manual.id).expect("members"),
        core::slice::from_ref(&c.twin.id)
    );
    assert!(ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, "fox"))).is_empty());
    assert!(ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, "calm"))).is_empty());
    assert_eq!(
        ids(
            &s,
            one(Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19"))
        ),
        [c.twin.id.as_str()]
    );
    assert!(
        s.graph(&Query::default())
            .expect("a graph")
            .edges
            .is_empty()
    );
    assert_eq!(
        s.audit(Some(whole)).expect("the audit").len(),
        2,
        "lines outlive their item"
    );
    drop(s);
    let s = db.open();
    assert_eq!(
        ids(&s, Query::default()),
        [c.container.id.as_str(), c.twin.id.as_str()]
    );
}

/// Writes the fixture's models through the store, as a catalog of version 3 came to hold them.
fn written_by_the_store(s: &mut SqlStore, c: &Catalog) {
    for item in [&c.container, &c.whole, &c.twin] {
        s.put_item(item).expect("an item");
    }
    s.put_parts(
        &c.whole.id,
        CUTTER,
        &[(c.part.clone(), c.part_layer.clone())],
    )
    .expect("the parts");
    s.declare_facets("mock", core::slice::from_ref(&c.def))
        .expect("the facets");
    s.write_layer(&c.whole.id, ENRICHER, &c.layer)
        .expect("the layer");
    s.reject(&c.whole.id, &c.rejected.0, &c.rejected.1, PERSON)
        .expect("the rejection");
    for entry in &c.entries {
        s.put_entry(entry).expect("an entry");
    }
    s.write_record(
        &c.whole.id,
        &c.record.0,
        &LayerWrite {
            record: Some(c.record.1.clone()),
            ..LayerWrite::default()
        },
    )
    .expect("the record");
    s.put_link(&c.link).expect("the link");
    s.set_stale(&c.whole.id, &c.stale, true).expect("stale");
    for job in &c.jobs {
        let id = s
            .put_job(&Job {
                id: 0,
                ..job.clone()
            })
            .expect("a job");
        assert_eq!(id, job.id);
    }
    s.put_node(&c.node).expect("the node");
    assert!(
        s.hold_lease(LEASE, &c.lease.0, Duration::from_secs(60), true)
            .expect("the lease")
    );
    s.put_playlist(&c.playlist).expect("the playlist");
    s.put_user_state(&c.user_state).expect("the state");
    s.put_audit(&c.audit).expect("the line");
    let (family, id, value) = &c.setting;
    s.put_setting(family, id, value).expect("the setting");
    s.put_event(&c.event.0, &c.event.1).expect("the event");
    s.update_access(&[ACCESS_KIND], |_| {
        Ok::<_, Error>((
            vec![AccessChange::Put {
                kind: ACCESS_KIND.to_string(),
                key: "k1".to_string(),
                record: c.access.clone(),
            }],
            (),
        ))
    })
    .expect("the access record");
    s.put_collection(&c.manual).expect("a collection");
    s.put_collection(&c.smart).expect("a collection");
    s.set_members(&c.manual.id, &c.members)
        .expect("the members");
}

/// Every object of the database's schema with its columns and their types, by name.
fn layout(db: &Database) -> BTreeMap<String, Vec<String>> {
    let (objects, columns) = if db.dialect() == Dialect::Sqlite {
        (
            "SELECT name, type FROM sqlite_master",
            "SELECT m.name, c.name || ' ' || c.type FROM sqlite_master m, pragma_table_xinfo(m.name) c \
             WHERE m.type IN ('table', 'view') ORDER BY m.name, c.cid",
        )
    } else {
        (
            "SELECT c.relname::text, c.relkind::text FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = current_schema()",
            "SELECT c.relname::text, a.attname::text || ' ' || format_type(a.atttypid, a.atttypmod) \
             || ' ' || a.attidentity::text || a.attgenerated::text \
             FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'v') AND a.attnum > 0 \
             AND NOT a.attisdropped ORDER BY c.relname, a.attnum",
        )
    };
    let mut layout = BTreeMap::<String, Vec<String>>::new();
    for row in db.read_one(objects, &[]).expect("the objects") {
        layout
            .entry(row.text(0).expect("a name"))
            .or_default()
            .push(row.text(1).expect("a kind"));
    }
    for row in db.read_one(columns, &[]).expect("the columns") {
        layout
            .entry(row.text(0).expect("a name"))
            .or_default()
            .push(row.text(1).expect("a column"));
    }
    layout
}

fn rows(db: &Database, (table, columns, order): (&str, &str, &str)) -> Vec<Row> {
    db.read_one(
        &format!("SELECT {columns} FROM {table} ORDER BY {order}"),
        &[],
    )
    .unwrap_or_else(|e| panic!("the rows of {table}: {e}"))
}

/// The store's tables at version 3 are the fixture's, and the store writes the fixture's models as the same rows:
/// checked while the store is at version 3. Nodes, leases and events are left out, the store writing its own clock
/// into them.
#[test]
fn the_fixture_is_the_layout_and_the_rows_the_store_writes_today() {
    let (fixture, c) = fixture("v3-fixture");
    is_what_the_store_writes(&fixture, &c, VERSION, TABLES, "v3-made");
}

/// As for version 3, the version 5 fixture while the store is at version 5.
#[test]
fn the_version_5_fixture_is_the_layout_and_the_rows_the_store_writes_today() {
    let (fixture, c) = fixture5("v5-fixture");
    is_what_the_store_writes(&fixture, &c, v5::VERSION, v5::TABLES, "v5-made");
}

/// Whether `fixture`, of `version`, has the layout of a catalog the store makes today and, in `tables`, the rows the
/// store writes of `c`; checked only while the store is at `version`.
fn is_what_the_store_writes(
    fixture: &TempDb,
    c: &Catalog,
    version: i64,
    tables: &[(&str, &str, &str)],
    made: &str,
) {
    let made = TempDb::new(made);
    written_by_the_store(&mut made.open(), c);
    let (fixture, made) = (fixture.raw(), made.raw());
    let at = version;
    let version = made
        .read_one(&format!("SELECT max(version) FROM {VERSION_TABLE}"), &[])
        .expect("the version")[0]
        .int(0)
        .expect("a version");
    if version != at {
        // Written past the test harness's capture, which hides a passing test's output.
        let _ = writeln!(
            std::io::stderr(),
            "the store is at version {version}: the version {at} fixture is checked by opening it"
        );
        return;
    }
    assert_eq!(layout(&fixture), layout(&made));
    let mut tables: Vec<(&str, &str, &str)> = tables
        .iter()
        .copied()
        .filter(|(table, _, _)| !["nodes", "leases", "events"].contains(table))
        .collect();
    if fixture.dialect() == Dialect::Sqlite {
        tables.push(PLACE_INDEX);
    }
    for table in tables {
        let (expected, found) = (rows(&made, table), rows(&fixture, table));
        assert!(
            !found.is_empty(),
            "{}: the fixture fills every table",
            table.0
        );
        assert_eq!(found, expected, "{}", table.0);
    }
    for (table, column) in [("nodes", "id"), ("leases", "holder"), ("events", "event")] {
        let count = |db: &Database| {
            db.read_one(&format!("SELECT {column} FROM {table}"), &[])
                .expect("the rows")
                .len()
        };
        assert_eq!(count(&fixture), count(&made), "{table}");
    }
}

/// The layout without the names a database gives a key's own index, which follow the name a table was made under.
fn comparable(db: &Database) -> BTreeMap<String, Vec<String>> {
    layout(db)
        .into_iter()
        .filter(|(name, _)| !name.starts_with("sqlite_autoindex_") && !name.ends_with("_pkey"))
        .map(|(name, mut parts)| {
            parts.sort();
            (name, parts)
        })
        .collect()
}

/// The columns of `table`'s indexes other than its key's.
fn indexed(db: &Database, table: &str) -> Vec<String> {
    let sql = if db.dialect() == Dialect::Sqlite {
        "SELECT ii.name FROM pragma_index_list($1) il, pragma_index_info(il.name) ii WHERE il.origin = 'c' \
         ORDER BY ii.name"
    } else {
        "SELECT a.attname::text FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid = i.indrelid \
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum = ANY (i.indkey) \
         WHERE c.relname::text = $1 AND n.nspname = current_schema() AND NOT i.indisprimary ORDER BY 1"
    };
    db.read_one(sql, &[table.into()])
        .expect("the indexes")
        .iter()
        .map(|row| row.text(0).expect("a column"))
        .collect()
}

/// A catalog brought up from version 3 holds what a new one is made with: the same tables, columns and indexes,
/// those of the tables copied into columns made again as declared.
#[test]
fn an_upgraded_catalog_has_the_layout_of_a_new_one() {
    let (old, _) = fixture("v3-layout");
    has_the_layout_of_a_new_one(&old, "new-layout");
}

/// As for version 3, a catalog brought up from version 5.
#[test]
fn a_catalog_upgraded_from_version_5_has_the_layout_of_a_new_one() {
    let (old, _) = fixture5("v5-layout");
    has_the_layout_of_a_new_one(&old, "new-layout-5");
}

/// The layer [`fixture7`] gives the twin: one title, its accents decomposed.
const ACCENTS: &str = "accents";

/// A catalog as version 7 left it, from the fixture's models and an accented title of the twin's: its full-text rows lack the part's text and hold one of
/// a value long gone, so a text found or missed after the upgrade shows the index was built from the facet values.
fn fixture7(name: &str) -> (TempDb, Catalog) {
    let db = TempDb::new(name);
    let catalog = Catalog::new();
    let mut s = db.open();
    written_by_the_store(&mut s, &catalog);
    s.write_layer(
        &catalog.twin.id,
        ACCENTS,
        &facets(vec![text("title", "Cafe\u{301} Zu\u{308}rich")]),
    )
    .expect("an accented title");
    drop(s);
    let raw = db.raw();
    v7::downgrade(&raw);
    raw.write(|tx| {
        if tx.dialect() == Dialect::Sqlite {
            tx.batch(
                "DELETE FROM texts WHERE body = 'calm'; DELETE FROM text_rows WHERE id NOT IN (SELECT rowid FROM texts);",
            )?;
        } else {
            tx.batch("DELETE FROM texts WHERE body = 'calm'")?;
        }
        tx.execute(
            "INSERT INTO texts (item, facet, source, body) VALUES ($1, 'labels', $2, 'lone heron')",
            &[Sql::from(catalog.whole.id.as_str()), Sql::from(ENRICHER)],
        )
    })
    .expect("the stale texts");
    (db, catalog)
}

/// The OID of `index` on PostgreSQL; none on SQLite or when there is no such index.
fn index_oid(db: &Database, index: &str) -> Option<i64> {
    if db.dialect() != Dialect::Postgres {
        return None;
    }
    db.read_one(
        "SELECT c.oid::bigint FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() AND c.relname::text = $1",
        &[index.into()],
    )
    .expect("the index")
    .first()
    .map(|row| row.int(0).expect("an oid"))
}

/// A version 7 catalog opens and reads back whole, each text found through the text index built from the facet
/// values rather than the full-text rows it had, each place through the bounds index; the full-text table, SQLite's
/// R*Tree, the index by text and the view are gone with their records as objects, PostgreSQL's GiST of the places'
/// box taken over as it was (its OID kept), and the layout is a new catalog's.
#[test]
fn a_version_7_catalog_hands_its_texts_and_places_to_the_declared_indexes() {
    let (db, c) = fixture7("v7-takeover");
    let gist = index_oid(&db.raw(), "places_bounds");
    assert_eq!(gist.is_some(), db.raw().dialect() == Dialect::Postgres);
    let s = db.open();
    let whole = c.whole.id.as_str();
    assert_eq!(s.values(whole).expect("values"), standing(&c));
    assert_eq!(s.places(whole).expect("places"), c.layer.places);
    let text = |value: &str| ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, value)));
    assert_eq!(text("fox"), [whole]);
    assert_eq!(text("calm"), [c.part.id.as_str()], "built from the values");
    assert!(text("heron").is_empty(), "not from the full-text rows");
    assert_eq!(text("café zurich"), [c.twin.id.as_str()], "folded");
    assert!(text("wolf").is_empty(), "rejected");
    assert_eq!(text("Red FOX"), [whole]);
    assert_eq!(
        ids(&s, one(Term::new("labels", op::EQ, "red fox"))),
        [whole]
    );
    assert_eq!(
        ids(
            &s,
            one(Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19"))
        ),
        [whole]
    );
    drop(s);
    let raw = db.raw();
    for (table, version) in [
        (
            format!("SELECT max(version) FROM {VERSION_TABLE}"),
            v7::VERSION,
        ),
        (
            "SELECT version FROM coqui_db_schema WHERE name = 'areyto-catalog'".to_string(),
            4,
        ),
    ] {
        let found = raw.read_one(&table, &[]).expect("the version")[0]
            .int(0)
            .expect("a version");
        assert_eq!(found, version, "{table}");
    }
    let objects = raw
        .read_one("SELECT name FROM coqui_db_objects", &[])
        .expect("the objects");
    assert!(objects.is_empty(), "no object is left recorded");
    let mut old = comparable(&raw);
    assert!(
        old.remove("coqui_db_objects").is_some(),
        "coqui-db's table of objects stays"
    );
    for gone in [
        "texts",
        "text_rows",
        "place_index",
        "facet_values_text",
        "effective",
        "places_bounds",
    ] {
        assert!(!old.contains_key(gone), "{gone} is gone");
    }
    // Opened twice, as the upgraded catalog was: a file catalog opened again gains what `add_missing` adds.
    let new = TempDb::new("v7-takeover-new");
    drop(new.open());
    drop(new.open());
    let new = comparable(&new.raw());
    let differing: Vec<&String> = old
        .keys()
        .chain(new.keys())
        .filter(|name| old.get(*name) != new.get(*name))
        .collect();
    assert!(
        differing.is_empty(),
        "differ from a new catalog: {differing:?}"
    );
    if let Some(gist) = gist {
        let taken: Vec<String> = raw
            .read_one(
                "SELECT c.relname::text FROM pg_catalog.pg_class c \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = current_schema() AND c.oid = $1::bigint::oid",
                &[Sql::from(gist)],
            )
            .expect("the index")
            .iter()
            .map(|row| row.text(0).expect("a name"))
            .collect();
        assert_eq!(taken.len(), 1, "the GiST is kept");
        assert!(taken[0].starts_with("coqui_ix_"), "{taken:?}");
    }
}

fn has_the_layout_of_a_new_one(old: &TempDb, new: &str) {
    drop(old.open());
    let new = TempDb::new(new);
    drop(new.open());
    let (old, new) = (old.raw(), new.raw());
    assert_eq!(comparable(&old), comparable(&new));
    for db in [&old, &new] {
        assert_eq!(indexed(db, "audit"), ["item"], "the audit by item");
        assert_eq!(indexed(db, "items"), ["hash", "parent"]);
    }
}

/// A blob that does not hold its model refuses the upgrade, naming the table and the field; every row stays, and the
/// catalog opens once the row is mended.
#[test]
fn a_row_that_does_not_convert_refuses_the_upgrade_and_keeps_every_row() {
    let (db, c) = fixture("v3-refused");
    let raw = db.raw();
    let good = raw
        .read_one("SELECT node FROM nodes", &[])
        .expect("the node")[0]
        .bytes(0)
        .expect("its blob");
    raw.write(|tx| {
        tx.execute(
            "UPDATE nodes SET node = $1",
            &[Sql::Bytes(vec![0xff, 0, 7])],
        )
    })
    .expect("a blob that is no node");
    let refused = db
        .try_open(areyto_core::Settings::default())
        .expect_err("the upgrade is refused");
    let message = refused.to_string();
    assert!(
        message.contains("nodes") && message.contains("node"),
        "names the table and the field: {message}"
    );
    for (table, _, _) in TABLES {
        let kept = raw
            .read_one(&format!("SELECT COUNT(*) FROM {table}"), &[])
            .unwrap_or_else(|e| panic!("{table} is still there: {e}"))[0]
            .int(0)
            .expect("a count");
        assert!(kept > 0, "{table} keeps its rows");
    }
    raw.write(|tx| tx.execute("UPDATE nodes SET node = $1", &[Sql::Bytes(good)]))
        .expect("the blob mended");
    let s = db.open();
    assert_eq!(s.nodes().expect("nodes"), core::slice::from_ref(&c.node));
}

/// A version 5 catalog whose item does not decode refuses the upgrade naming the table and the field; every row stays,
/// and the catalog opens once the row is mended.
#[test]
fn a_version_5_item_that_does_not_convert_refuses_the_upgrade_and_keeps_every_row() {
    let (db, c) = fixture5("v5-refused");
    let raw = db.raw();
    let id = [Sql::from(c.whole.id.as_str())];
    let good = raw
        .read_one("SELECT item FROM items WHERE id = $1", &id)
        .expect("the item")[0]
        .bytes(0)
        .expect("its blob");
    raw.write(|tx| {
        tx.execute(
            "UPDATE items SET item = $2 WHERE id = $1",
            &[id[0].clone(), Sql::Bytes(vec![0xff, 0, 7])],
        )
    })
    .expect("a blob that is no item");
    let refused = db
        .try_open(areyto_core::Settings::default())
        .expect_err("the upgrade is refused");
    let message = refused.to_string();
    assert!(
        message.contains("items") && message.contains("item"),
        "names the table and the field: {message}"
    );
    for (table, _, _) in v5::TABLES {
        let kept = raw
            .read_one(&format!("SELECT COUNT(*) FROM {table}"), &[])
            .unwrap_or_else(|e| panic!("{table} is still there: {e}"))[0]
            .int(0)
            .expect("a count");
        assert!(kept > 0, "{table} keeps its rows");
    }
    raw.write(|tx| {
        tx.execute(
            "UPDATE items SET item = $2 WHERE id = $1",
            &[id[0].clone(), Sql::Bytes(good)],
        )
    })
    .expect("the blob mended");
    let s = db.open();
    assert_eq!(s.item(&c.whole.id).expect("read"), Some(c.whole.clone()));
}

/// Every job of a version 5 catalog keeps its id through the copy into columns, past a gap removing a job left, and
/// the next job is numbered after the largest.
#[test]
fn a_version_5_catalog_keeps_every_job_id() {
    let (db, c) = fixture5("v5-job-ids");
    db.raw()
        .write(|tx| tx.execute("UPDATE jobs SET id = 9 WHERE id = 2", &[]))
        .expect("a gap below the largest id");
    let mut s = db.open();
    let ninth = Job {
        id: 9,
        ..c.jobs[1].clone()
    };
    assert_eq!(
        s.jobs(None).expect("jobs"),
        [c.jobs[0].clone(), ninth.clone()]
    );
    assert_eq!(s.job(9).expect("read"), Some(ninth));
    assert_eq!(s.job(2).expect("read"), None);
    let state_of_ninth = db
        .raw()
        .read_one("SELECT state FROM jobs WHERE id = 9", &[])
        .expect("its state, a column of its own")[0]
        .text(0)
        .expect("text");
    assert_eq!(state_of_ninth, state::QUEUED);
    let next = Job {
        item: c.twin.id.clone(),
        task: "hash".to_string(),
        state: state::QUEUED.to_string(),
        priority: priority::INGEST,
        ..Job::default()
    };
    assert_eq!(
        s.put_job(&next).expect("a new job"),
        10,
        "after the largest"
    );
}

/// A version 5 catalog whose job does not decode refuses the upgrade naming the table and the field; every row stays,
/// and the catalog opens once the row is mended.
#[test]
fn a_version_5_job_that_does_not_convert_refuses_the_upgrade_and_keeps_every_row() {
    let (db, c) = fixture5("v5-job-refused");
    let raw = db.raw();
    let good = raw
        .read_one("SELECT job FROM jobs WHERE id = 1", &[])
        .expect("the job")[0]
        .bytes(0)
        .expect("its blob");
    raw.write(|tx| {
        tx.execute(
            "UPDATE jobs SET job = $1 WHERE id = 1",
            &[Sql::Bytes(vec![0xff, 0, 7])],
        )
    })
    .expect("a blob that is no job");
    let refused = db
        .try_open(areyto_core::Settings::default())
        .expect_err("the upgrade is refused");
    let message = refused.to_string();
    assert!(
        message.contains("jobs") && message.contains("job"),
        "names the table and the field: {message}"
    );
    for (table, _, _) in v5::TABLES {
        let kept = raw
            .read_one(&format!("SELECT COUNT(*) FROM {table}"), &[])
            .unwrap_or_else(|e| panic!("{table} is still there: {e}"))[0]
            .int(0)
            .expect("a count");
        assert!(kept > 0, "{table} keeps its rows");
    }
    raw.write(|tx| tx.execute("UPDATE jobs SET job = $1 WHERE id = 1", &[Sql::Bytes(good)]))
        .expect("the blob mended");
    let s = db.open();
    assert_eq!(s.jobs(None).expect("jobs"), c.jobs);
}

/// Every column of bytes a new catalog holds, by table: a nested field of a record, kept in the wire encoding, or one
/// of the two models still kept whole, an event and a provider's record.
const BYTES_COLUMNS: &[(&str, &str)] = &[
    ("access_records", "record"),
    ("collections", "query"),
    ("entities", "merged_from"),
    ("entities", "properties"),
    // An event is kept for an hour at most, whole as it was sent.
    ("events", "event"),
    // An id that is not text, as it was given.
    ("external_ids", "value"),
    ("facet_defs", "applies_to"),
    ("facet_defs", "use_for"),
    ("facet_values", "value_anchor"),
    // The value itself, of the kind its facet declares.
    ("facet_values", "value_value"),
    ("items", "icon"),
    ("items", "positions"),
    ("items", "shape_live"),
    ("items", "shape_sequence"),
    ("items", "shape_stream"),
    ("items", "shape_toc"),
    ("jobs", "needs_devices"),
    ("jobs", "requires"),
    // A record of a part, whose fields the core does not know.
    ("layer_children", "child"),
    // A field of a record that is neither text, a number, a bool nor a list of them.
    ("layer_fields", "value"),
    ("layer_positions", "at_set"),
    ("nodes", "converters"),
    ("nodes", "devices"),
    ("nodes", "interfaces"),
    ("nodes", "networks"),
    ("nodes", "sources"),
    ("people", "person_ids"),
    ("places", "place_geometry"),
    ("places", "place_name"),
    ("playlists", "entries"),
    // A provider's table as declared, kept so the table is read without its provider.
    ("record_tables", "indexes"),
    ("record_tables", "key"),
    ("record_tables", "schema"),
    ("relations", "relation_anchor"),
    ("relations", "relation_facets"),
    ("settings", "value"),
];

/// Every column of bytes in `db`'s tables, past those SQLite's text and bounds indexes keep for themselves.
fn bytes_columns(db: &Database) -> Vec<(String, String)> {
    let sql = if db.dialect() == Dialect::Sqlite {
        "SELECT m.name, c.name FROM sqlite_master m, pragma_table_xinfo(m.name) c WHERE m.type = 'table' \
         AND m.name NOT LIKE 'coqui\\_db\\_text\\_%' ESCAPE '\\' \
         AND m.name NOT LIKE 'coqui\\_db\\_bounds\\_%' ESCAPE '\\' \
         AND upper(c.type) = 'BLOB' ORDER BY 1, 2"
    } else {
        "SELECT table_name::text, column_name::text FROM information_schema.columns \
         WHERE table_schema = current_schema() AND data_type = 'bytea' AND table_name IN (\
         SELECT table_name FROM information_schema.tables WHERE table_schema = current_schema() \
         AND table_type = 'BASE TABLE') ORDER BY 1, 2"
    };
    db.read_one(sql, &[])
        .expect("the columns")
        .iter()
        .map(|row| {
            (
                row.text(0).expect("a table"),
                row.text(1).expect("a column"),
            )
        })
        .collect()
}

/// No column of a new catalog, nor of one upgraded from version 5, keeps a model whole but an event: each other model, a
/// job and a provider's record included, is a column per field.
#[test]
fn a_catalog_keeps_its_models_as_columns() {
    let new = TempDb::new("columns-new");
    drop(new.open());
    let (old, _) = fixture5("columns-v5");
    drop(old.open());
    let expected: Vec<(String, String)> = BYTES_COLUMNS
        .iter()
        .map(|(table, column)| ((*table).to_string(), (*column).to_string()))
        .collect();
    assert_eq!(bytes_columns(&new.raw()), expected, "a new catalog");
    assert_eq!(bytes_columns(&old.raw()), expected, "an upgraded catalog");
}
