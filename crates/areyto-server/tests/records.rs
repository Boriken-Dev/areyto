//! Providers' own tables as the loaded plug-ins declare them: every built-in table made in the catalog with its
//! key, and a capture's rows, from the plug-ins' probe and dissector, read back from theirs.
//!
//! The catalog is a SQLite file, or a schema of the test's own on the PostgreSQL server
//! `AREYTO_TEST_POSTGRES_URL` names (with the `postgres` feature).

mod support;

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::path::PathBuf;

use areyto_api::guatiao::{FromValue, Map};
use areyto_api::testing::mocks::MemorySource;
use areyto_core::jobs::Scheduler;
use areyto_core::library::Library;
use areyto_core::profile::ComputeProfile;
use areyto_core::{Settings, SqlStore, Store, records};
use areyto_server::plugins::PluginHost;
use coqui_db::testing::TestSchema;

/// A catalog for one test: a schema of its own on PostgreSQL when the run names a server, else a file.
struct Catalog {
    file: PathBuf,
    // Dropped after the store: its connections go before the schema does.
    schema: Option<TestSchema>,
}

impl Catalog {
    fn new(name: &str) -> Catalog {
        let file =
            std::env::temp_dir().join(format!("areyto-records-{}-{name}.db", std::process::id()));
        let schema = std::env::var("AREYTO_TEST_POSTGRES_URL")
            .ok()
            .filter(|url| !url.is_empty())
            .map(|url| TestSchema::create(&url).expect("a test schema"));
        let catalog = Catalog { file, schema };
        catalog.remove();
        catalog
    }

    fn open(&self) -> SqlStore {
        match &self.schema {
            Some(schema) => SqlStore::connect(schema.location().as_str(), Settings::default())
                .expect("a catalog on PostgreSQL"),
            None => SqlStore::open(&self.file, Settings::default()).expect("a catalog file"),
        }
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.file.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.remove();
    }
}

/// The rows of `record` in `layer`'s record of `item`, each as its map.
fn rows(store: &SqlStore, item: &str, layer: &str, record: &str) -> Vec<Map> {
    store
        .record(item, layer)
        .expect("a read")
        .unwrap_or_else(|| panic!("{layer} wrote no record of {item}"))
        .own
        .iter()
        .find(|o| o.record == record)
        .unwrap_or_else(|| panic!("{layer} wrote no rows of {record}"))
        .read::<Map>()
        .expect("rows")
}

fn text(row: &Map, field: &str) -> String {
    row.get(field)
        .and_then(|v| String::from_value(v).ok())
        .unwrap_or_else(|| panic!("{field} of {row:?}"))
}

fn number(row: &Map, field: &str) -> u64 {
    row.get(field)
        .and_then(|v| u64::from_value(v).ok())
        .unwrap_or_else(|| panic!("{field} of {row:?}"))
}

#[test]
fn the_plugins_tables_are_made_and_a_captures_rows_read_back() {
    let folder = support::plugins("records");
    let host = PluginHost::scan(core::slice::from_ref(&folder.0));
    let mut assembled = host.assemble(&BTreeMap::new());
    let capture = support::capture(true);
    assembled
        .providers
        .add_source(
            "lab",
            Arc::new(MemorySource::with_files([("c.pcap", capture.as_slice())])),
        )
        .expect("the source");
    let providers = &assembled.providers;
    let catalog = Catalog::new("plugins");
    let mut store = catalog.open();
    let notices = records::register(&mut store, providers).expect("the tables");
    assert!(notices.is_empty(), "{notices:?}");
    let tables: Vec<(String, Vec<String>)> = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .map(|t| (t.name, t.key))
        .collect();
    let expected: Vec<(String, Vec<String>)> = [
        ("areyto:enricher:labels/score", &["label"][..]),
        ("areyto:enricher:pcap-dissect/flow", &["flow"]),
        ("areyto:enricher:pcap-dissect/protocol", &["path"]),
        ("areyto:type:audio/file", &[]),
        ("areyto:type:books/file", &[]),
        ("areyto:type:games/file", &[]),
        ("areyto:type:pcap/file", &[]),
        ("areyto:type:pictures/photo", &[]),
        ("areyto:type:video/file", &[]),
    ]
    .iter()
    .map(|(name, key)| {
        (
            name.to_string(),
            key.iter().map(ToString::to_string).collect(),
        )
    })
    .collect();
    assert_eq!(tables, expected);

    let report = areyto_core::scan::scan(&mut store, providers, &Library::new("lab", &["lab"]))
        .expect("a scan");
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut store, providers, &report.new)
        .expect("queued");
    scheduler.run(&mut store, providers, false).expect("ran");
    let item = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("c.pcap"))
        .expect("the capture");
    let file = rows(&store, &item, "type:pcap", "file");
    assert_eq!(file.len(), 1);
    assert_eq!(text(&file[0], "format"), "pcap");
    assert_eq!(number(&file[0], "packets"), 3, "a facet field put back");
    let protocols = rows(&store, &item, "enricher:pcap-dissect", "protocol");
    let frames: u64 = protocols.iter().map(|r| number(r, "frames")).sum();
    assert_eq!(frames, 3, "every frame under one path");
    let flows = rows(&store, &item, "enricher:pcap-dissect", "flow");
    let mut opened: Vec<String> = flows.iter().map(|r| text(r, "client")).collect();
    opened.sort();
    assert_eq!(opened, ["10.0.0.2:40000", "10.0.0.2:50000"]);
}
