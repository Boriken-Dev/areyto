//! A library taken out of the catalog, or a source out of a library: only what came through it goes, a batch at a
//! time, and asking again finds nothing more. What a source says of all it holds: a layer of its own on every item
//! read from it, on a container all of whose items agree, changed without reading a file, and outlasted by a
//! person's rejection.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};

use areyto_api::ByteStream;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Map, Value};
use areyto_api::kinds::source::{Entry, EntryPage, Source, SourceInfo};
use areyto_api::models::{ArtRef, Record};
use areyto_api::testing::mocks::MemorySource;
use areyto_core::jobs::Job;
use areyto_core::library::{self, Forgotten, Gone, Library, SourceValue};
use areyto_core::query::{Query, Term, field, op, visibility};
use areyto_core::registry::Providers;
use areyto_core::scan::{ScanOptions, scan_with};
use areyto_core::state::UserState;
use areyto_core::store::LayerWrite;
use areyto_core::{DbStore, Store};
use common::index::*;
use common::{facets, store, text};

const OTHER: &str = "mem2";
const KIDS: (&str, &str) = ("genre", "kids");

/// A memory source counting what it is asked: any listing, opening or reading of a file.
#[derive(Debug, Clone)]
struct Counted {
    inner: MemorySource,
    asked: Arc<AtomicUsize>,
}

impl Counted {
    fn new(files: &[(&str, &str)]) -> Counted {
        Counted {
            inner: source(files),
            asked: Arc::default(),
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn count(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }
}

impl Source for Counted {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        self.inner.describe()
    }

    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        self.count();
        self.inner.list(cursor)
    }

    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.count();
        self.inner.open(key, offset)
    }

    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        self.count();
        self.inner.stat(key)
    }

    fn xattr(&self, key: &str) -> Result<Map, ProviderError> {
        self.count();
        self.inner.xattr(key)
    }
}

/// Providers over the source `mem` and `mem2`, with the mock type.
fn two(first: &Counted, second: &Counted) -> Providers {
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(first.clone()))
        .expect("the first source");
    providers
        .add_source(OTHER, Arc::new(second.clone()))
        .expect("the second source");
    providers
        .add_content_type(Arc::new(TestType::new("mock")), 0)
        .expect("the type");
    providers
}

fn says(providers: &mut Providers, source: &str, values: &[(&str, &str)]) {
    providers.said.insert(
        source.to_string(),
        values
            .iter()
            .map(|(facet, value)| SourceValue {
                facet: facet.to_string(),
                value: value.to_string(),
            })
            .collect(),
    );
}

fn library_of(id: &str, sources: &[&str]) -> Library {
    Library::new(id, sources)
}

/// The ids of every item `library` holds, in view or not.
fn held(store: &DbStore, library: &str) -> Vec<String> {
    store
        .query(&Query {
            all: vec![
                Term::new(field::LIBRARY, op::EQ, library),
                Term::new(field::VISIBILITY, op::EQ, visibility::ANY),
            ],
            ..Query::default()
        })
        .expect("a query")
        .ids
}

/// The id of the item read from `key` of `source`.
fn read(store: &DbStore, source: &str, key: &str) -> String {
    store
        .entries(source)
        .expect("entries")
        .into_iter()
        .find(|e| e.key == key)
        .and_then(|e| e.item)
        .unwrap_or_else(|| panic!("no item for {source}/{key}"))
}

/// Whether `item` carries `value` for `facet` as it stands, from `layer`.
fn carries(store: &DbStore, item: &str, (facet, value): (&str, &str), layer: &str) -> bool {
    store
        .values(item)
        .expect("values")
        .iter()
        .any(|v| v.facet == facet && v.value == Value::from(value) && v.source == layer)
}

/// Whether `item` carries `value` for `facet` from any layer.
fn has(store: &DbStore, item: &str, (facet, value): (&str, &str)) -> bool {
    store
        .values(item)
        .expect("values")
        .iter()
        .any(|v| v.facet == facet && v.value == Value::from(value))
}

/// Plants on `item` a value, a job, a person's state and a picture.
fn plant(store: &mut DbStore, item: &str) {
    store
        .write_layer(item, common::ENRICHER, &facets(vec![text("labels", "cat")]))
        .expect("a value");
    store
        .put_job(&Job {
            item: item.to_string(),
            task: common::ENRICHER.to_string(),
            state: "queued".to_string(),
            ..Job::default()
        })
        .expect("a job");
    store
        .put_user_state(&UserState {
            person: common::PERSON.to_string(),
            item: item.to_string(),
            favourite: true,
            ..UserState::default()
        })
        .expect("a state");
    let record = Record {
        artwork: vec![ArtRef {
            kind: "poster".to_string(),
            key: "poster.jpg".to_string(),
            ..ArtRef::default()
        }],
        ..Record::default()
    };
    store
        .write_record(
            item,
            "metadata:mock",
            &LayerWrite {
                record: Some(record),
                ..LayerWrite::default()
            },
        )
        .expect("a picture");
}

/// Whether anything planted on `item` is still there.
fn planted(store: &DbStore, item: &str) -> [bool; 4] {
    [
        !store.values(item).expect("values").is_empty(),
        store
            .jobs(None)
            .expect("jobs")
            .iter()
            .any(|j| j.item == item),
        store
            .user_state(common::PERSON, item)
            .expect("a state")
            .is_some(),
        store
            .record(item, "metadata:mock")
            .expect("a record")
            .is_some_and(|r| !r.artwork.is_empty()),
    ]
}

#[test]
fn a_library_forgotten_takes_only_its_own_and_a_library_sharing_its_source_reads_it_again() {
    let first = Counted::new(&[("a.mock", "#title A"), ("show/s01e01.mock", "#title P")]);
    let second = Counted::new(&[("b.mock", "#title B")]);
    let providers = two(&first, &second);
    let mut s = store();
    let a = library_of("a", &[SOURCE]);
    // `b` reads the same source as `a`, and one of its own.
    let b = library_of("b", &[OTHER, SOURCE]);
    scan(&mut s, &providers, &a);
    scan(&mut s, &providers, &b);
    let a_item = read(&s, SOURCE, "a.mock");
    let b_item = read(&s, OTHER, "b.mock");
    plant(&mut s, &a_item);
    plant(&mut s, &b_item);
    assert_eq!(held(&s, "a").len(), 3, "two items and a container");

    let forgotten = library::forget(&mut s, &providers, &a, Gone::Library, &[SOURCE.to_string()])
        .expect("forgotten");
    assert_eq!(forgotten.items, 3, "{forgotten:?}");
    assert_eq!(forgotten.cleared, 2, "{forgotten:?}");
    assert!(held(&s, "a").is_empty());
    assert_eq!(planted(&s, &a_item), [false; 4], "nothing about it is left");
    assert_eq!(
        planted(&s, &b_item),
        [true; 4],
        "the other library's item keeps all"
    );
    assert_eq!(held(&s, "b"), core::slice::from_ref(&b_item));
    // The shared source's entries stay for `b`, cleared: its next scan reads them as its own.
    let entries = s.entries(SOURCE).expect("entries");
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.item.is_none()), "{entries:?}");
    let again = scan(&mut s, &providers, &b);
    assert_eq!(again.new.len(), 2, "{again:?}");
    assert!(held(&s, "b").iter().all(|id| id.starts_with("b:")));
    assert_eq!(
        held(&s, "b").len(),
        4,
        "its own, the shared source's two and their container"
    );

    // Asked again, there is nothing more to take.
    let twice = library::forget(&mut s, &providers, &a, Gone::Library, &[SOURCE.to_string()])
        .expect("forgotten again");
    assert_eq!(twice, Forgotten::default());
}

#[test]
fn a_removal_cut_off_before_the_entries_is_finished_by_asking_again() {
    let first = Counted::new(&[("a.mock", "#title A")]);
    let second = Counted::new(&[("b.mock", "#title B")]);
    let providers = two(&first, &second);
    let mut s = store();
    let a = library_of("a", &[SOURCE]);
    let b = library_of("b", &[OTHER, SOURCE]);
    scan(&mut s, &providers, &a);
    let gone = held(&s, "a");
    // The items went, and the process with them: the shared source's entry still leads to one.
    s.remove_items(&gone).expect("removed");
    assert_eq!(
        read(&s, SOURCE, "a.mock"),
        gone[0],
        "an entry of an item gone"
    );

    let forgotten = library::forget(&mut s, &providers, &a, Gone::Library, &[SOURCE.to_string()])
        .expect("forgotten");
    assert_eq!(
        (forgotten.items, forgotten.cleared),
        (0, 1),
        "{forgotten:?}"
    );
    let read_again = scan(&mut s, &providers, &b);
    assert_eq!(read_again.new.len(), 2, "{read_again:?}");
    assert_eq!(held(&s, "b").len(), 2, "the shared file is `b`'s now");
}

#[test]
fn a_job_running_while_its_library_goes_does_not_put_its_item_back() {
    let first = Counted::new(&[("a.mock", "#title A")]);
    let providers = two(&first, &Counted::new(&[]));
    let mut s = store();
    let a = library_of("a", &[SOURCE]);
    scan(&mut s, &providers, &a);
    let item = read(&s, SOURCE, "a.mock");
    s.put_job(&Job {
        item: item.clone(),
        task: "hash".to_string(),
        state: "queued".to_string(),
        priority: areyto_core::jobs::priority::INGEST,
        ..Job::default()
    })
    .expect("a job");
    let me = areyto_core::nodes::Node {
        id: "worker".to_string(),
        ..areyto_core::nodes::Node::default()
    };
    let claimed = s
        .claim(&me, core::time::Duration::from_secs(60), 1, false)
        .expect("a claim");
    assert_eq!(claimed.len(), 1);
    library::forget(&mut s, &providers, &a, Gone::Library, &[]).expect("forgotten");
    let answered = areyto_core::jobs::Scheduler::default()
        .accept(
            &mut s,
            &providers,
            "worker",
            claimed[0].id,
            areyto_core::jobs::Outcome::Hashed("abc".to_string()),
        )
        .expect("an answer");
    assert_eq!(answered, None, "its claim went with the item");
    assert!(s.item(&item).expect("a read").is_none());
    assert!(held(&s, "a").is_empty());
}

#[test]
fn a_source_no_other_library_names_loses_its_entries_with_the_library() {
    let first = Counted::new(&[("a.mock", "#title A")]);
    let second = Counted::new(&[]);
    let providers = two(&first, &second);
    let mut s = store();
    let a = library_of("a", &[SOURCE]);
    scan(&mut s, &providers, &a);
    let forgotten = library::forget(&mut s, &providers, &a, Gone::Library, &[]).expect("forgotten");
    assert_eq!(forgotten.entries, 1, "{forgotten:?}");
    assert!(s.entries(SOURCE).expect("entries").is_empty());
    // A library over it later reads it as new.
    let later = scan(&mut s, &providers, &library_of("c", &[SOURCE]));
    assert_eq!(later.new.len(), 1, "{later:?}");
}

#[test]
fn a_library_removed_in_batches_leaves_nothing() {
    let files: Vec<(String, String)> = (0..450)
        .map(|n| (format!("{n:03}.mock"), format!("#title {n}")))
        .collect();
    let named: Vec<(&str, &str)> = files
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let first = Counted::new(&named);
    let providers = two(&first, &Counted::new(&[]));
    let mut s = store();
    let a = library_of("a", &[SOURCE]);
    scan(&mut s, &providers, &a);
    assert_eq!(held(&s, "a").len(), 450);
    let forgotten = library::forget(&mut s, &providers, &a, Gone::Library, &[]).expect("forgotten");
    assert_eq!(forgotten.items, 450);
    assert!(held(&s, "a").is_empty());
}

#[test]
fn a_source_dropped_from_a_library_takes_its_items_and_the_containers_left_empty() {
    let first = Counted::new(&[("a.mock", "#title A"), ("gone/s01e01.mock", "#title G")]);
    let second = Counted::new(&[("b.mock", "#title B"), ("kept/s01e01.mock", "#title K")]);
    let providers = two(&first, &second);
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE, OTHER]);
    scan(&mut s, &providers, &lib);
    assert_eq!(held(&s, LIBRARY).len(), 6);
    let dropped = [SOURCE.to_string()];
    let forgotten =
        library::forget(&mut s, &providers, &lib, Gone::Sources(&dropped), &[]).expect("forgotten");
    assert_eq!(
        forgotten.items, 3,
        "two items and the container left empty: {forgotten:?}"
    );
    let left = held(&s, LIBRARY);
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(
        left.iter()
            .all(|id| !id.contains(":mem:") && !id.contains(":gone")),
        "{left:?}"
    );
    assert!(s.entries(SOURCE).expect("entries").is_empty());
    assert_eq!(s.entries(OTHER).expect("entries").len(), 2);
}

#[test]
fn a_missing_item_goes_when_cleared_and_one_that_comes_back_before_stays() {
    let files = [
        ("a.mock", "#title A"),
        ("back.mock", "#title B"),
        ("gone/s01e01.mock", "#title G"),
    ];
    let second = Counted::new(&[]);
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE]);
    let whole = two(&Counted::new(&files), &second);
    let few = two(&Counted::new(&files[..1]), &second);
    scan(&mut s, &whole, &lib);
    let all = held(&s, LIBRARY).len();
    let back = read(&s, SOURCE, "back.mock");
    let episode = read(&s, SOURCE, "gone/s01e01.mock");
    assert!(library::missing(&s, &lib).expect("missing").is_empty());

    scan(&mut s, &few, &lib);
    assert_eq!(held(&s, LIBRARY).len(), all, "nothing goes by itself");
    let missing = library::missing(&s, &lib).expect("missing");
    let ids: Vec<&str> = missing.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [back.as_str(), episode.as_str()]);
    assert_eq!(missing[0].key, "back.mock");
    let entry = s.entry(SOURCE, "back.mock").expect("read").expect("kept");
    assert_eq!(entry.gone, Some(missing[0].gone));
    assert!(s.entry(SOURCE, "never.mock").expect("read").is_none());

    // Back before anybody cleared it: the same item.
    let two_of = two(&Counted::new(&files[..2]), &second);
    scan(&mut s, &two_of, &lib);
    assert_eq!(read(&s, SOURCE, "back.mock"), back);
    let forgotten = library::forget(&mut s, &two_of, &lib, Gone::Missing, &[]).expect("forgotten");
    assert!(
        forgotten.items >= 2,
        "the episode and its containers: {forgotten:?}"
    );
    assert_eq!((forgotten.entries, forgotten.cleared), (0, 1));
    let left = held(&s, LIBRARY);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&back), "{left:?}");
    assert_eq!(
        library::forget(&mut s, &two_of, &lib, Gone::Missing, &[]).expect("again"),
        Forgotten::default()
    );

    // Back after: read as new.
    scan(&mut s, &whole, &lib);
    assert_eq!(held(&s, LIBRARY).len(), all);
}

#[test]
fn an_item_no_type_reads_any_more_is_missing_until_one_does() {
    let providers = two(&Counted::new(&[("a.mock", "#title A")]), &Counted::new(&[]));
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE]);
    scan(&mut s, &providers, &lib);
    let item = read(&s, SOURCE, "a.mock");

    let none = Library {
        content_types: vec!["none".to_string()],
        ..lib.clone()
    };
    let full = ScanOptions { full: true };
    for newly in [1, 0] {
        let report = scan_with(&mut s, &providers, &none, &full).expect("scanned");
        assert_eq!((report.unrecognised, report.gone), (1, newly), "{report:?}");
        let missing = library::missing(&s, &lib).expect("missing");
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(missing[0].id, item);
    }

    // Unchanged, and read again all the same.
    scan(&mut s, &providers, &lib);
    assert_eq!(read(&s, SOURCE, "a.mock"), item);
    assert!(library::missing(&s, &lib).expect("missing").is_empty());

    // Cleared, it leaves nothing to clear again.
    scan_with(&mut s, &providers, &none, &full).expect("scanned");
    library::forget(&mut s, &providers, &none, Gone::Missing, &[]).expect("forgotten");
    let report = scan(&mut s, &providers, &none);
    assert_eq!((report.unrecognised, report.gone), (1, 0), "{report:?}");
    assert!(held(&s, LIBRARY).is_empty());
}

#[test]
fn every_item_read_from_a_source_carries_what_it_says_in_its_own_layer() {
    let first = Counted::new(&[("a.mock", "#title A"), ("show/s01e01.mock", "#title P")]);
    let second = Counted::new(&[("b.mock", "#title B")]);
    let mut providers = two(&first, &second);
    says(&mut providers, SOURCE, &[KIDS]);
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE, OTHER]);
    scan(&mut s, &providers, &lib);
    let layer = library::layer(SOURCE);
    let a = read(&s, SOURCE, "a.mock");
    let episode = read(&s, SOURCE, "show/s01e01.mock");
    let b = read(&s, OTHER, "b.mock");
    assert!(carries(&s, &a, KIDS, &layer));
    assert!(carries(&s, &episode, KIDS, &layer));
    assert!(!has(&s, &b, KIDS));
    let show = s
        .item(&episode)
        .expect("the episode")
        .and_then(|e| e.parent)
        .expect("its container");
    assert!(
        carries(&s, &show, KIDS, &layer),
        "all its items' sources say it"
    );

    // A query filters and counts by it.
    let query = Query {
        all: vec![Term::new(KIDS.0, op::EQ, KIDS.1)],
        ..Query::default()
    };
    let found = s.query_sorted(&query, "id", true).expect("a query");
    assert_eq!(found.ids.len(), 3, "{found:?}");
    let counted = s
        .query_sorted(&Query::default(), "id", true)
        .expect("a query");
    let kids = counted
        .counts
        .iter()
        .find(|c| c.facet == KIDS.0 && c.value == KIDS.1)
        .expect("a count");
    assert_eq!(kids.count, 3);
}

#[test]
fn a_container_whose_items_disagree_carries_nothing() {
    let first = Counted::new(&[
        ("show/s01e01.mock", "#title P"),
        ("deep/one/s01e01.mock", "x"),
    ]);
    let second = Counted::new(&[
        ("show/s01e02.mock", "#title Q"),
        ("deep/one/s01e02.mock", "y"),
    ]);
    let mut providers = two(&first, &second);
    says(&mut providers, SOURCE, &[KIDS, ("labels", "mine")]);
    says(&mut providers, OTHER, &[KIDS]);
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE, OTHER]);
    scan(&mut s, &providers, &lib);
    let parent = |s: &DbStore, id: &str| s.item(id).expect("an item").and_then(|i| i.parent);
    let show = parent(&s, &read(&s, SOURCE, "show/s01e01.mock")).expect("a container");
    assert_eq!(
        parent(&s, &read(&s, OTHER, "show/s01e02.mock")),
        Some(show.clone())
    );
    assert!(has(&s, &show, KIDS), "both say it");
    assert!(!has(&s, &show, ("labels", "mine")), "one says it");
    // A container within one: both get what all below them say.
    let season = parent(&s, &read(&s, SOURCE, "deep/one/s01e01.mock")).expect("a season");
    let series = parent(&s, &season).expect("a series");
    assert!(has(&s, &season, KIDS) && has(&s, &series, KIDS));
    assert!(!has(&s, &season, ("labels", "mine")));

    // The other source stops saying it: the containers lose it, the first source's items keep it.
    says(&mut providers, OTHER, &[]);
    library::say(&mut s, &providers, OTHER).expect("said");
    assert!(!has(&s, &show, KIDS));
    assert!(!has(&s, &series, KIDS));
    assert!(has(&s, &read(&s, SOURCE, "show/s01e01.mock"), KIDS));
    assert!(!has(&s, &read(&s, OTHER, "show/s01e02.mock"), KIDS));
}

#[test]
fn values_changed_and_emptied_reach_the_items_without_reading_a_file() {
    let first = Counted::new(&[("a.mock", "#title A"), ("show/s01e01.mock", "#title P")]);
    let mut providers = two(&first, &Counted::new(&[]));
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE]);
    scan(&mut s, &providers, &lib);
    let a = read(&s, SOURCE, "a.mock");
    let episode = read(&s, SOURCE, "show/s01e01.mock");
    let show = s
        .item(&episode)
        .expect("an item")
        .and_then(|e| e.parent)
        .expect("a show");
    // Another layer's value of the same facet is not the source's to replace.
    s.write_layer(&a, common::ENRICHER, &facets(vec![text("genre", "drama")]))
        .expect("an enricher's value");
    let before = first.asked();

    says(&mut providers, SOURCE, &[KIDS]);
    let said = library::say(&mut s, &providers, SOURCE).expect("said");
    assert_eq!((said.items, said.containers), (2, 1), "{said:?}");
    assert!(has(&s, &a, KIDS) && has(&s, &episode, KIDS) && has(&s, &show, KIDS));
    // Said again, nothing is written.
    let same = library::say(&mut s, &providers, SOURCE).expect("said");
    assert_eq!((same.items, same.containers), (0, 0), "{same:?}");

    says(&mut providers, SOURCE, &[("genre", "family")]);
    library::say(&mut s, &providers, SOURCE).expect("said");
    assert!(!has(&s, &a, KIDS) && has(&s, &a, ("genre", "family")));
    assert!(has(&s, &show, ("genre", "family")) && !has(&s, &show, KIDS));

    says(&mut providers, SOURCE, &[]);
    library::say(&mut s, &providers, SOURCE).expect("said");
    let layer = library::layer(SOURCE);
    for id in [&a, &episode, &show] {
        assert!(
            s.values(id)
                .expect("values")
                .iter()
                .all(|v| v.source != layer),
            "{id} keeps none"
        );
    }
    assert!(
        has(&s, &a, ("genre", "drama")),
        "the enricher's value stays"
    );
    assert_eq!(first.asked(), before, "no file was read");
}

#[test]
fn a_persons_rejection_outlasts_the_values_said_again_and_a_rescan() {
    let first = Counted::new(&[("a.mock", "#title A")]);
    let mut providers = two(&first, &Counted::new(&[]));
    says(&mut providers, SOURCE, &[KIDS]);
    let mut s = store();
    let lib = library_of(LIBRARY, &[SOURCE]);
    scan(&mut s, &providers, &lib);
    let a = read(&s, SOURCE, "a.mock");
    assert!(has(&s, &a, KIDS));
    s.reject(&a, KIDS.0, KIDS.1, common::PERSON)
        .expect("rejected");
    assert!(!has(&s, &a, KIDS));
    says(&mut providers, SOURCE, &[KIDS, ("labels", "x")]);
    library::say(&mut s, &providers, SOURCE).expect("said");
    assert!(!has(&s, &a, KIDS) && has(&s, &a, ("labels", "x")));
    areyto_core::scan::scan_with(
        &mut s,
        &providers,
        &lib,
        &areyto_core::scan::ScanOptions { full: true },
    )
    .expect("a full scan");
    assert!(!has(&s, &a, KIDS), "still rejected");
}

#[test]
fn a_facet_no_provider_fills_is_refused() {
    let providers = two(&Counted::new(&[]), &Counted::new(&[]));
    let named = |facet: &str, value: &str| {
        [SourceValue {
            facet: facet.to_string(),
            value: value.to_string(),
        }]
    };
    assert!(library::check(&providers, &named("genre", "kids")).is_ok());
    let unknown = library::check(&providers, &named("no-such-facet", "x"));
    assert!(
        matches!(&unknown, Err(areyto_core::Error::Invalid(m)) if m.contains("no-such-facet")),
        "{unknown:?}"
    );
    assert!(library::check(&providers, &named("genre", "")).is_err());
}

fn scan(
    store: &mut DbStore,
    providers: &Providers,
    library: &Library,
) -> areyto_core::scan::ScanReport {
    run_scan(store, providers, library)
}
