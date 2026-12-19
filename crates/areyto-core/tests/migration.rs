//! A catalog written in the layout of schema version 3, by raw SQL with every model as a wire blob, opens with the
//! store and reads back whole, takes new rows after its own and lets its items go; and that layout is, row for row,
//! what the store writes today. Runs on the backend the run chose (`AREYTO_TEST_POSTGRES_URL`).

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
use areyto_core::{Error, SqlStore, Store, times, views};
use common::v3::{
    ACCESS_KIND, CUTTER, Catalog, LEASE, PLACE_INDEX, SOURCE, TABLES, VERSION, VERSION_TABLE,
};
use common::*;
use coqui_db::{Database, Row};

/// A catalog of the test's own holding the version 3 fixture, never opened by the store before.
fn fixture(name: &str) -> (TempDb, Catalog) {
    let db = TempDb::new(name);
    let catalog = Catalog::new();
    catalog.write(&db.raw());
    (db, catalog)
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

/// The whole's values that stand, as `values` orders them: by facet, then value.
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
    values.sort_by(|a, b| a.facet.cmp(&b.facet));
    values
}

#[test]
fn a_version_3_catalog_opens_and_reads_back_whole() {
    let (db, c) = fixture("v3-reads");
    let s = db.open();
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
    assert_eq!(s.values(whole).expect("values"), standing(&c));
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
        ("wild", "true"),
    ]
    .iter()
    .map(|(f, v)| ((*f).to_string(), (*v).to_string(), 1))
    .collect();
    assert_eq!(counts, expected, "the rejected value is not counted");
    assert_eq!(all.views, views::applicable(true, true, true));

    assert_eq!(
        ids(&s, one(Term::new("labels", op::EQ, "red fox"))),
        [whole]
    );
    assert!(ids(&s, one(Term::new("labels", op::EQ, "grey wolf"))).is_empty());
    assert_eq!(ids(&s, one(Term::new("count", op::GE, "3"))), [whole]);
    assert_eq!(
        ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, "fox"))),
        [whole]
    );
    assert!(ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, "wolf"))).is_empty());
    assert_eq!(
        ids(&s, one(Term::new(field::ANY_TEXT, op::TEXT, "calm"))),
        [c.part.id.as_str()]
    );
    assert_eq!(
        ids(
            &s,
            one(Term::new(field::ANY_PLACE, op::WITHIN, "-67,18,-66,19"))
        ),
        [whole]
    );
    assert_eq!(
        ids(&s, one(Term::new(field::ANY_TIME, op::DURING, "2026-12"))),
        [whole]
    );
    assert_eq!(
        ids(&s, one(Term::new(field::PART, op::EXISTS, ""))),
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
    s.put_record(&c.whole.id, &c.record.0, &c.record.1)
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
    let made = TempDb::new("v3-made");
    written_by_the_store(&mut made.open(), &c);
    let (fixture, made) = (fixture.raw(), made.raw());
    let version = made
        .read_one(&format!("SELECT max(version) FROM {VERSION_TABLE}"), &[])
        .expect("the version")[0]
        .int(0)
        .expect("a version");
    if version != VERSION {
        // Written past the test harness's capture, which hides a passing test's output.
        let _ = writeln!(
            std::io::stderr(),
            "the store is at version {version}: the version {VERSION} fixture is checked by opening it"
        );
        return;
    }
    assert_eq!(layout(&fixture), layout(&made));
    let mut tables: Vec<(&str, &str, &str)> = TABLES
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
    for (table, column) in [("nodes", "node"), ("leases", "holder"), ("events", "event")] {
        let count = |db: &Database| {
            db.read_one(&format!("SELECT {column} FROM {table}"), &[])
                .expect("the rows")
                .len()
        };
        assert_eq!(count(&fixture), count(&made), "{table}");
    }
}
