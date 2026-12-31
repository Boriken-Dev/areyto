//! What every core test builds on: a store, items of the mock type, and layers written as an enricher or a person
//! writes them.
//!
//! The store is SQLite in memory, or, when `AREYTO_TEST_POSTGRES_URL` names a PostgreSQL server whose user may create
//! schemas, a schema of the test's own on that server, dropped when the store is: every suite runs on the backend
//! the run chooses.
#![allow(dead_code)]

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::{Timestamp, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_api::place::{Geometry, PlaceValue};
use areyto_api::shape::{Shape, structure, temporality};
use areyto_api::time::TimeValue;
use areyto_core::nodes::LEADER;
use areyto_core::{DbStore, Item, Settings, Store};

pub const ENRICHER: &str = "enricher:mock";
pub const PERSON: &str = "person:a";

/// The variable naming the PostgreSQL server the suites run on instead of SQLite.
pub const POSTGRES_URL: &str = "AREYTO_TEST_POSTGRES_URL";

/// The PostgreSQL server this run uses, if any.
pub fn postgres_url() -> Option<String> {
    std::env::var(POSTGRES_URL)
        .ok()
        .filter(|url| !url.is_empty())
}

pub fn store() -> DbStore {
    store_with(Settings::default())
}

/// A store of the test's own with `settings`, on the backend this run uses.
pub fn store_with(settings: Settings) -> DbStore {
    match postgres_url() {
        Some(url) => {
            let schema = coqui_db::testing::TestSchema::create(&url).expect("a test schema");
            DbStore::open(schema.location(), settings)
                .expect("a store on PostgreSQL")
                .holding(schema)
        }
        None => DbStore::in_memory(settings).expect("a store in memory"),
    }
}

/// An item of the mock content type.
pub fn item(id: &str) -> Item {
    Item::new(
        id,
        "mock",
        "mockstill",
        Shape::new(temporality::STATIC, structure::SINGLE),
    )
}

/// Whether `holder` holds the `leader` lease after asking for it for `ttl`.
pub fn acquire(store: &DbStore, holder: &str, ttl: core::time::Duration) -> bool {
    store
        .leases(|leases, tx| leases.acquire(tx, LEADER, holder, ttl))
        .expect("a try")
        .is_some()
}

/// Who holds the `leader` lease.
pub fn leader(store: &DbStore) -> Option<String> {
    store
        .leases(|leases, tx| leases.current(tx, LEADER))
        .expect("a read")
        .map(|lease| lease.holder().to_string())
}

/// `holder` lets the `leader` lease go.
pub fn release(store: &DbStore, holder: &str) {
    store
        .leases(|leases, tx| leases.release(tx, LEADER, holder))
        .expect("a release");
}

pub fn add(store: &mut DbStore, ids: &[&str]) {
    for id in ids {
        store.put_item(&item(id)).expect("the item is stored");
    }
}

pub fn text(facet: &str, value: &str) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value: Value::from(value),
        ..FacetValue::default()
    }
}

pub fn number(facet: &str, value: i64) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value: value.to_value().expect("a number"),
        ..FacetValue::default()
    }
}

pub fn facets(values: Vec<FacetValue>) -> Enrichment {
    Enrichment {
        facets: values,
        ..Enrichment::default()
    }
}

pub fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

/// `at` as a catalog keeps it in its two columns, `<name>` and `<name>_nsec`: whole Unix seconds, floored, and the
/// nanoseconds after them.
pub fn spec(at: Timestamp) -> (i64, i64) {
    (at.seconds(), i64::from(at.nanoseconds()))
}

/// The instant `table` keeps in `column` and `column_nsec` of the row `filter` (SQL after `WHERE`) picks, as
/// [`spec`] gives it.
pub fn kept(db: &coqui_db::Database, table: &str, column: &str, filter: &str) -> (i64, i64) {
    let row = db
        .read_one(
            &format!("SELECT {column}, {column}_nsec FROM {table} WHERE {filter}"),
            &[],
        )
        .unwrap_or_else(|e| panic!("{table}.{column}: {e}"))
        .remove(0);
    (
        row.int(0).expect("whole seconds"),
        row.int(1).expect("nanoseconds"),
    )
}

pub fn time(reason: &str, start: &str, end: Option<&str>) -> TimeValue {
    TimeValue {
        start: at(start),
        end: end.map(at),
        reason: reason.to_string(),
        precision: names::precision::SECOND.to_string(),
        tz: None,
        source: String::new(),
    }
}

pub fn point(lat: f64, lon: f64) -> PlaceValue {
    PlaceValue {
        geometry: Geometry::point(lat, lon),
        reason: names::place_reason::TAKEN_AT.to_string(),
        via: "test".to_string(),
        ..PlaceValue::default()
    }
}

pub mod index {
    //! A library over a memory source, and mocks that count what the core asks of them.

    extern crate alloc;

    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::time::Duration;
    use std::sync::Mutex;
    use std::time::Instant;

    use areyto_api::error;
    use areyto_api::guatiao::library::ProviderError;
    use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
    use areyto_api::kinds::enricher::{
        EnrichInput, Enricher, EnricherInfo, Enrichment, Job, ModelInfo,
    };
    use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo, Written};
    use areyto_api::kinds::source::SourceAccess;
    use areyto_api::models::{IconRef, ItemRef, Record};
    use areyto_api::shape::{self, SequenceShape, Shape};
    use areyto_api::testing::mocks::{MemorySource, MockContentType, MockEnricher, MockMetadata};
    use areyto_api::{ByteStream, ContentType, names};
    use areyto_core::library::Library;
    use areyto_core::registry::Providers;
    use areyto_core::scan::{ScanReport, scan};
    use areyto_core::{DbStore, Store};

    pub const SOURCE: &str = "mem";
    pub const LIBRARY: &str = "lib";

    pub fn library() -> Library {
        Library::new(LIBRARY, &[SOURCE])
    }

    pub fn source(files: &[(&str, &str)]) -> MemorySource {
        MemorySource::with_files(files.iter().map(|(k, v)| (*k, v.as_bytes())))
    }

    /// Providers with the memory source and the mock content type.
    pub fn providers(source: &MemorySource) -> Providers {
        let mut providers = Providers::default();
        providers
            .add_source(SOURCE, Arc::new(source.clone()))
            .expect("the source");
        providers
            .add_content_type(Arc::new(TestType::new("mock")), 0)
            .expect("the type");
        providers
    }

    pub fn run_scan(store: &mut DbStore, providers: &Providers, library: &Library) -> ScanReport {
        scan(store, providers, library).expect("a scan")
    }

    /// The id of the item scanned from `key`.
    pub fn id_of(store: &DbStore, key: &str) -> String {
        store
            .entries(SOURCE)
            .expect("entries")
            .into_iter()
            .find(|e| e.key == key)
            .and_then(|e| e.item)
            .unwrap_or_else(|| panic!("no item for {key}"))
    }

    /// The mock content type under another id, counting `recognise`; it may read books left to right.
    pub struct TestType {
        pub id: &'static str,
        pub calls: Arc<AtomicUsize>,
        pub ltr_books: bool,
        /// The title and the format it reads in a name, for every entry.
        pub says: Option<(&'static str, &'static str)>,
    }

    impl TestType {
        pub fn new(id: &'static str) -> TestType {
            TestType {
                id,
                calls: Arc::default(),
                ltr_books: false,
                says: None,
            }
        }
    }

    impl ContentType for TestType {
        fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
            let mut info = MockContentType.describe()?;
            info.id = self.id.to_string();
            Ok(info)
        }

        fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut recognition = MockContentType.recognise(probe)?;
            if let Some((title, format)) = self.says {
                recognition.hints.set(areyto_api::facets::id::TITLE, title);
                recognition.format = Some(format.to_string());
            }
            if self.ltr_books && recognition.item_kind == "mockbook" {
                recognition.shape = Some(Shape {
                    sequence: Some(SequenceShape {
                        unit: shape::unit::PAGE.to_string(),
                        direction: shape::direction::LTR.to_string(),
                        ..SequenceShape::default()
                    }),
                    ..Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE)
                });
            }
            Ok(recognition)
        }

        fn icon(&self, item: &areyto_api::guatiao::Map) -> Result<IconRef, ProviderError> {
            MockContentType.icon(item)
        }

        fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
            MockContentType.probe(stream)
        }

        fn check_selector(
            &self,
            item_kind: String,
            selector: areyto_api::facets::Selector,
        ) -> Result<areyto_api::facets::Selector, ProviderError> {
            MockContentType.check_selector(item_kind, selector)
        }

        /// A time slice, one byte a second: `0-3000` of "red fox" is "red".
        fn select(
            &self,
            item_kind: String,
            input: areyto_api::guatiao::library::Object<dyn ByteStream>,
            selector: areyto_api::facets::Selector,
        ) -> Result<areyto_api::guatiao::library::Object<dyn ByteStream>, ProviderError> {
            let _ = item_kind;
            if selector.kind != names::selector::TIME {
                return Err(areyto_api::error::unsupported("only time slices"));
            }
            let range = areyto_api::selector::time(&selector.value)?;
            let mut input = input;
            let all = areyto_core::access::read_up_to(&mut *input, 1 << 20)?;
            let at = |ms: u64| {
                usize::try_from(ms / 1000)
                    .unwrap_or(usize::MAX)
                    .min(all.len())
            };
            let end = range.end_ms.map_or(all.len(), at);
            let start = at(range.start_ms).min(end);
            Ok(areyto_api::testing::mocks::MockStream::new(all[start..end].to_vec()).into_object())
        }
    }

    /// A metadata provider wrapping the mock's, answering its candidates at `confidence` and counting `write`.
    pub struct Scored {
        pub inner: MockMetadata,
        pub confidence: u8,
        pub writes: Arc<AtomicUsize>,
        /// Places every record it reads holds, as a photo's embedded metadata would.
        pub places: Vec<areyto_api::place::PlaceValue>,
        /// Parts every record it reads reports, as a cue sheet's tracks would.
        pub parts: Vec<areyto_api::facets::Part>,
    }

    impl Scored {
        pub fn sidecar(confidence: u8) -> Scored {
            Scored {
                inner: MockMetadata::sidecar(),
                confidence,
                writes: Arc::default(),
                places: Vec::new(),
                parts: Vec::new(),
            }
        }
    }

    impl Metadata for Scored {
        fn describe(&self) -> Result<MetadataInfo, ProviderError> {
            self.inner.describe()
        }

        fn find(
            &self,
            item: ItemRef,
            at: &mut dyn SourceAccess,
        ) -> Result<Vec<Candidate>, ProviderError> {
            let mut found = self.inner.find(item, at)?;
            for candidate in &mut found {
                candidate.confidence = self.confidence;
            }
            Ok(found)
        }

        fn read(
            &self,
            item: ItemRef,
            key: &str,
            at: &mut dyn SourceAccess,
        ) -> Result<Record, ProviderError> {
            let mut record = self.inner.read(item, key, at)?;
            record.places.extend(self.places.iter().cloned());
            record.parts.extend(self.parts.iter().cloned());
            Ok(record)
        }

        fn write(
            &self,
            item: ItemRef,
            record: Record,
            at: &mut dyn SourceAccess,
        ) -> Result<Written, ProviderError> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            self.inner.write(item, record, at)
        }
    }

    /// An online service that always has a guess, at 60.
    pub struct Online;

    impl Metadata for Online {
        fn describe(&self) -> Result<MetadataInfo, ProviderError> {
            Ok(MetadataInfo {
                id: "mock-online".to_string(),
                title: "Mock online".to_string(),
                content_types: vec!["mock".to_string()],
                location: names::location::ONLINE.to_string(),
                ..MetadataInfo::default()
            })
        }

        fn find(
            &self,
            item: ItemRef,
            at: &mut dyn SourceAccess,
        ) -> Result<Vec<Candidate>, ProviderError> {
            let _ = (item, at);
            Ok(vec![Candidate {
                key: "online:1".to_string(),
                title: "A guess".to_string(),
                confidence: 60,
                ..Candidate::default()
            }])
        }

        fn read(
            &self,
            item: ItemRef,
            key: &str,
            at: &mut dyn SourceAccess,
        ) -> Result<Record, ProviderError> {
            let _ = (item, key, at);
            Err(error::refused("read only after a person chooses"))
        }
    }

    /// What an enricher saw: how many runs, how many at once at most, and in what order.
    #[derive(Default)]
    pub struct Seen {
        pub runs: AtomicUsize,
        pub now: AtomicUsize,
        pub most: AtomicUsize,
        pub order: Mutex<Vec<String>>,
    }

    /// An enricher for tests: labels like the mock's, under its own id, with a model version, optionally sending
    /// content, requiring others, or waiting at a rendezvous so overlapping runs are seen.
    pub struct TestEnricher {
        pub id: &'static str,
        pub seen: Arc<Seen>,
        pub version: Arc<Mutex<String>>,
        pub sends_content: bool,
        pub requires: Vec<String>,
        /// Hold each run until this many run at once, or a short time passes.
        pub rendezvous: usize,
        /// Places to add to each enrichment.
        pub places: Vec<areyto_api::place::PlaceValue>,
    }

    impl TestEnricher {
        pub fn new(id: &'static str) -> TestEnricher {
            TestEnricher {
                id,
                seen: Arc::default(),
                version: Arc::new(Mutex::new("1".to_string())),
                sends_content: false,
                requires: Vec::new(),
                rendezvous: 0,
                places: Vec::new(),
            }
        }
    }

    impl Enricher for TestEnricher {
        fn describe(&self) -> Result<EnricherInfo, ProviderError> {
            let mut info = MockEnricher.describe()?;
            info.id = self.id.to_string();
            info.sends_content = self.sends_content;
            info.requires = self.requires.clone();
            info.model = Some(ModelInfo {
                name: self.id.to_string(),
                version: self.version.lock().expect("the version").clone(),
                licence: None,
            });
            Ok(info)
        }

        fn enrich(
            &self,
            job: Job,
            input: &mut dyn EnrichInput,
        ) -> Result<Enrichment, ProviderError> {
            self.seen.runs.fetch_add(1, Ordering::SeqCst);
            self.seen
                .order
                .lock()
                .expect("the order")
                .push(self.id.to_string());
            let now = self.seen.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.seen.most.fetch_max(now, Ordering::SeqCst);
            let until = Instant::now() + Duration::from_millis(300);
            while self.seen.now.load(Ordering::SeqCst) < self.rendezvous && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let enrichment = MockEnricher.enrich(job, input).map(|mut e| {
                e.places.extend(self.places.iter().cloned());
                e
            });
            self.seen.now.fetch_sub(1, Ordering::SeqCst);
            enrichment
        }
    }
}

/// A catalog of a test's own that several connections open: a SQLite file, or a schema on the PostgreSQL server this
/// run uses. Removed when the test ends, pass or fail.
pub struct TempDb {
    path: std::path::PathBuf,
    schema: Option<coqui_db::testing::TestSchema>,
}

impl TempDb {
    pub fn new(name: &str) -> TempDb {
        let path =
            std::env::temp_dir().join(format!("areyto-core-{name}-{}.sqlite", std::process::id()));
        let schema = postgres_url()
            .map(|url| coqui_db::testing::TestSchema::create(&url).expect("a test schema"));
        let db = TempDb { path, schema };
        db.remove();
        db
    }

    /// Another connection to the same catalog.
    pub fn open(&self) -> DbStore {
        self.open_with(Settings::default())
    }

    /// Another connection to the same catalog, with `settings`.
    pub fn open_with(&self, settings: Settings) -> DbStore {
        self.try_open(settings).expect("a store")
    }

    /// Another connection to the same catalog, or why the store refused it.
    pub fn try_open(&self, settings: Settings) -> areyto_core::Result<DbStore> {
        match &self.schema {
            Some(schema) => DbStore::open(schema.location(), settings),
            None => DbStore::open(coqui_db::Location::file(&self.path), settings),
        }
    }

    /// The same database through coqui-db alone, with no schema of the store's: what changes it behind the store's
    /// back.
    pub fn raw(&self) -> coqui_db::Database {
        let location = match &self.schema {
            Some(schema) => schema.location(),
            None => coqui_db::Location::file(&self.path),
        };
        coqui_db::Database::builder(location)
            .open()
            .expect("a database")
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.path.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}
