//! Pairing items to metadata: a confident candidate is linked, a doubtful one waits for a person; records merge in
//! the profile's order with provenance; a person's edit is the top layer and is written back only when allowed.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::Ordering;

use areyto_api::guatiao::Value;
use areyto_api::kinds::source::Source;
use areyto_api::testing::mocks::MockMetadata;
use areyto_core::jobs::priority;
use areyto_core::library::Library;
use areyto_core::lookup::Lookups;
use areyto_core::pair::{self, link_state};
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use common::index::*;
use common::store;

const FILES: [(&str, &str); 2] = [
    ("a.mock", "#title Embedded title\nbody"),
    ("a.mock.meta", "title=Sidecar title\n"),
];

struct Fixture {
    src: areyto_api::testing::mocks::MemorySource,
    providers: Providers,
    library: Library,
    store: DbStore,
    writes: Arc<core::sync::atomic::AtomicUsize>,
}

fn fixture(write_metadata: bool) -> Fixture {
    let src = source(&FILES);
    let mut providers = providers(&src);
    let sidecar = Scored::sidecar(90);
    let writes = sidecar.writes.clone();
    providers
        .add_metadata(Arc::new(sidecar))
        .expect("the sidecar");
    providers
        .add_metadata(Arc::new(MockMetadata::embedded()))
        .expect("the embedded");
    providers
        .add_metadata(Arc::new(Online))
        .expect("the online");
    let mut library = library();
    library.metadata.auto_accept = 80;
    library.settings.write_metadata = write_metadata;
    let mut store = store();
    let report = run_scan(&mut store, &providers, &library);
    // An online provider is asked off the scan, by its lookup jobs.
    areyto_core::lookup::queue(
        &mut store,
        &providers,
        &library,
        &report.new,
        priority::INGEST,
    )
    .expect("lookups queued");
    Lookups::default()
        .run(&mut store, &providers, core::slice::from_ref(&library))
        .expect("lookups run");
    Fixture {
        src,
        providers,
        library,
        store,
        writes,
    }
}

fn title(f: &Fixture, item: &str) -> (Option<String>, Option<String>) {
    let merged = pair::merged(&f.store, &f.providers, &f.library, item).expect("merged");
    let text = merged
        .fields
        .get("title")
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_string);
    (text, merged.source_of("title").map(str::to_string))
}

#[test]
fn a_confident_candidate_is_linked_and_a_doubtful_one_waits() {
    let f = fixture(false);
    let a = id_of(&f.store, "a.mock");
    let links = f.store.links(&a).expect("links");
    let state = |provider: &str| {
        links
            .iter()
            .find(|l| l.provider == provider)
            .map(|l| (l.state.clone(), l.confidence))
    };
    assert_eq!(
        state("mock-sidecar"),
        Some((link_state::LINKED.to_string(), 90)),
        "{links:?}"
    );
    assert_eq!(
        state("mock-online"),
        Some((link_state::PENDING.to_string(), 60)),
        "{links:?}"
    );
    assert_eq!(
        state("mock-embedded"),
        Some((link_state::LINKED.to_string(), 100)),
        "{links:?}"
    );
}

#[test]
fn the_title_comes_from_the_preferred_location_with_its_provenance() {
    let f = fixture(false);
    let a = id_of(&f.store, "a.mock");
    assert_eq!(
        title(&f, &a),
        (
            Some("Sidecar title".to_string()),
            Some("metadata:mock-sidecar".to_string())
        )
    );
    assert_eq!(
        f.store.item(&a).expect("read").expect("a").title.as_deref(),
        Some("Sidecar title")
    );
    let values = f.store.values(&a).expect("values");
    assert!(
        values
            .iter()
            .any(|v| v.facet == "title" && v.source == "metadata:mock-sidecar"),
        "{values:?}"
    );
}

#[test]
fn a_persons_edit_is_on_top_and_survives_a_rescan() {
    let mut f = fixture(false);
    let a = id_of(&f.store, "a.mock");
    pair::edit(
        &mut f.store,
        &f.providers,
        &f.library,
        &a,
        "title",
        Value::from("Mine"),
        "person:a",
    )
    .expect("an edit");
    assert_eq!(
        title(&f, &a),
        (Some("Mine".to_string()), Some("person:a".to_string()))
    );
    f.src
        .write("a.mock", b"#title Changed\nbody")
        .expect("a change");
    let report = run_scan(&mut f.store, &f.providers, &f.library);
    assert_eq!(report.changed, core::slice::from_ref(&a));
    assert_eq!(title(&f, &a).0.as_deref(), Some("Mine"));
    assert_eq!(
        f.store.item(&a).expect("read").expect("a").title.as_deref(),
        Some("Mine")
    );
    assert_eq!(f.writes.load(Ordering::SeqCst), 0, "write_metadata is off");
}

#[test]
fn an_edit_is_written_back_once_per_writer_when_allowed() {
    let mut f = fixture(true);
    let a = id_of(&f.store, "a.mock");
    pair::edit(
        &mut f.store,
        &f.providers,
        &f.library,
        &a,
        "title",
        Value::from("Mine"),
        "person:a",
    )
    .expect("an edit");
    assert_eq!(f.writes.load(Ordering::SeqCst), 1);
    let mut stream = f.src.open("a.mock.meta", 0).expect("the sidecar");
    let text = areyto_api::testing::read_all(&mut *stream).expect("its bytes");
    assert!(String::from_utf8_lossy(&text).contains("title=Mine"));
}
