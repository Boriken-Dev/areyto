//! Scanning: entries become items of the type that recognises them best, grouped into containers, each with its
//! item kind's shape; an unchanged entry is never recognised twice.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::Ordering;

use areyto_api::guatiao::FromValue;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo};
use areyto_api::kinds::source::{Source, SourceAccess};
use areyto_api::models::{IconRef, ItemRef, Notice, Record};
use areyto_api::shape::{direction, structure};
use areyto_api::testing::mocks::{MemorySource, MockContentType, MockMetadata, MockStream};
use areyto_api::{ByteStream, names};
use areyto_core::Store;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::registry::Providers;
use areyto_core::scan::{self, Readers, ScanOptions, ScanReport};
use common::index::*;
use common::store;

const FILES: [(&str, &str); 3] = [
    ("a.mock", "#title A\nbody"),
    ("b.txt", "not mine"),
    ("show/s01e01.mock", "#title Pilot"),
];

#[test]
fn two_items_one_container_and_one_unrecognised() {
    let src = source(&FILES);
    let providers = providers(&src);
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.new.len(), 2, "{report:?}");
    assert_eq!(report.containers.len(), 1, "{report:?}");
    assert_eq!(report.unrecognised, 1, "{report:?}");

    let container = s
        .item(&report.containers[0])
        .expect("read")
        .expect("the container");
    assert_eq!(container.shape.structure, structure::CONTAINER);
    assert_eq!(container.item_kind, "mockset");
    assert_eq!(container.title.as_deref(), Some("show"));
    let episode = s
        .item(&id_of(&s, "show/s01e01.mock"))
        .expect("read")
        .expect("the episode");
    assert_eq!(episode.parent.as_deref(), Some(container.id.as_str()));
    assert_eq!(episode.positions.len(), 1);
}

#[test]
fn a_set_within_a_set_is_a_container_in_a_container() {
    let src = source(&[("show/one/s01e01.mock", "#title Pilot")]);
    let providers = providers(&src);
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.containers.len(), 2, "{report:?}");
    let episode = s
        .item(&id_of(&s, "show/one/s01e01.mock"))
        .expect("read")
        .expect("the episode");
    let season = s
        .item(episode.parent.as_deref().expect("in its season"))
        .expect("read")
        .expect("the season");
    assert_eq!(season.title.as_deref(), Some("one"));
    let show = s
        .item(season.parent.as_deref().expect("the season in its show"))
        .expect("read")
        .expect("the show");
    assert_eq!(show.title.as_deref(), Some("show"));
    assert_eq!(show.parent, None);
}

/// What each of `keys` is called after a scan by `kind`.
fn titles(kind: TestType, files: &[(&str, &str)]) -> Vec<Option<String>> {
    let src = source(files);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers
        .add_content_type(Arc::new(kind), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    files
        .iter()
        .map(|(key, _)| s.item(&id_of(&s, key)).expect("read").expect("it").title)
        .collect()
}

#[test]
fn an_item_is_titled_by_its_name_then_its_bytes_then_its_file() {
    let files = [
        ("a.b.mock", "#title In the bytes"),
        ("plain.v2.mock", "no title"),
    ];
    assert_eq!(
        titles(TestType::new("mock"), &files),
        [
            Some("In the bytes".to_string()),
            Some("plain.v2".to_string())
        ]
    );
    let named = TestType {
        says: Some(("In the name", "text/x-other")),
        ..TestType::new("mock")
    };
    assert_eq!(
        titles(named, &files[..1]),
        [Some("In the name".to_string())]
    );
}

#[test]
fn an_items_format_is_what_its_type_recognised() {
    let src = source(&FILES);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let named = TestType {
        says: Some(("A", "text/x-other")),
        ..TestType::new("mock")
    };
    providers
        .add_content_type(Arc::new(named), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let a = s.item(&id_of(&s, "a.mock")).expect("read").expect("a");
    assert_eq!(a.format.as_deref(), Some("text/x-other"));
}

#[test]
fn a_container_has_its_members_and_the_top_of_the_catalog_leaves_them_out() {
    let files = [
        ("a.mock", "body"),
        ("show/s01e10.mock", "ten"),
        ("show/s01e02.mock", "two"),
    ];
    let src = source(&files);
    let mut s = store();
    let report = run_scan(&mut s, &providers(&src), &library());
    let container = report.containers[0].as_str();
    let members: Vec<String> = s
        .members(container)
        .expect("read")
        .into_iter()
        .map(|i| i.id)
        .collect();
    assert_eq!(
        members,
        [id_of(&s, "show/s01e02.mock"), id_of(&s, "show/s01e10.mock")]
    );
    assert!(
        s.parts(container).expect("read").is_empty(),
        "no slice of it"
    );
    let top = Query {
        not: vec![Term::new(field::PARENT, op::EXISTS, "")],
        ..Query::default()
    };
    let mut found = s.query(&top).expect("the top").ids;
    found.sort();
    let mut wanted = vec![id_of(&s, "a.mock"), container.to_string()];
    wanted.sort();
    assert_eq!(found, wanted);
}

#[test]
fn a_library_term_holds_that_librarys_items_alone() {
    let src = source(&FILES);
    let mut s = store();
    run_scan(&mut s, &providers(&src), &library());
    let of = |id: &str| {
        let q = Query {
            all: vec![Term::new(field::LIBRARY, op::EQ, id)],
            ..Query::default()
        };
        s.query(&q).expect("a query").ids.len()
    };
    assert_eq!(
        of(&library().id),
        s.query(&Query::default()).expect("all").ids.len()
    );
    assert_eq!(of("another"), 0);
}

#[test]
fn an_unchanged_rescan_recognises_nothing() {
    let src = source(&FILES);
    let mut providers = areyto_core::registry::Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let counted = TestType::new("mock");
    let calls = counted.calls.clone();
    providers
        .add_content_type(Arc::new(counted), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let first = calls.load(Ordering::SeqCst);
    assert!(first >= 2, "the first scan recognises: {first}");
    let again = run_scan(&mut s, &providers, &library());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        first,
        "a second scan recognised again"
    );
    assert_eq!(again.unchanged, 3, "{again:?}");
    assert!(
        again.new.is_empty() && again.changed.is_empty(),
        "{again:?}"
    );
}

#[test]
fn a_changed_entry_keeps_its_item_and_a_removed_one_is_gone() {
    let src = source(&FILES);
    let providers = providers(&src);
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let a = id_of(&s, "a.mock");
    src.write("a.mock", b"#title A again").expect("a change");
    src.remove("show/s01e01.mock").expect("a removal");
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.changed, core::slice::from_ref(&a), "{report:?}");
    assert_eq!(report.gone, 1, "{report:?}");
    assert!(s.item(&a).expect("read").is_some());
    let gone = s
        .entries(SOURCE)
        .expect("entries")
        .into_iter()
        .find(|e| e.key == "show/s01e01.mock");
    assert!(
        gone.is_some_and(|e| e.gone.is_some()),
        "a gone entry is kept, marked"
    );
}

#[test]
fn a_source_that_lists_no_file_loses_none_until_a_full_scan() {
    let src = source(&FILES);
    let providers = providers(&src);
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    for (key, _) in FILES {
        src.remove(key).expect("a removal");
    }
    let standing = |s: &areyto_core::DbStore| {
        let entries = s.entries(SOURCE).expect("entries");
        entries.iter().filter(|e| e.gone.is_none()).count()
    };
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!((report.gone, standing(&s)), (0, FILES.len()), "{report:?}");
    assert!(
        report
            .notices
            .iter()
            .any(|n| n.text.contains("lists no files")),
        "{report:?}"
    );
    let full =
        scan::scan_with(&mut s, &providers, &library(), &ScanOptions { full: true }).expect("full");
    assert_eq!((full.gone, standing(&s)), (FILES.len(), 0), "{full:?}");
}

#[test]
fn equal_confidence_is_a_notice_naming_both() {
    let src = source(&FILES);
    let mut providers = providers(&src);
    providers
        .add_content_type(Arc::new(TestType::new("other")), 0)
        .expect("a rival");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let tie = report
        .notices
        .iter()
        .find(|n| n.text.contains("other") && n.text.contains("mock"));
    assert!(tie.is_some(), "{:?}", report.notices);
    // The registry's order decides: priority, then the type's id.
    assert_eq!(
        s.item(&id_of(&s, "a.mock"))
            .expect("read")
            .expect("a")
            .content_type,
        "mock"
    );
}

#[test]
fn a_higher_priority_wins_a_tie() {
    let src = source(&FILES);
    let mut providers = providers(&src);
    providers
        .add_content_type(Arc::new(TestType::new("other")), 5)
        .expect("a preferred rival");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    assert_eq!(
        s.item(&id_of(&s, "a.mock"))
            .expect("read")
            .expect("a")
            .content_type,
        "other"
    );
}

#[test]
fn every_item_has_its_kinds_shape_and_a_recognition_may_refine_it() {
    let src = source(&[("still.mock", "x"), ("book.mock", "x"), ("clip.mock", "x")]);
    let mut providers = areyto_core::registry::Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let mut ltr = TestType::new("mock");
    ltr.ltr_books = true;
    providers
        .add_content_type(Arc::new(ltr), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let kinds = &providers.content_types[0].info.item_kinds;
    for (key, kind) in [("still.mock", "mockstill"), ("clip.mock", "mockclip")] {
        let item = s.item(&id_of(&s, key)).expect("read").expect("an item");
        let declared = kinds.iter().find(|k| k.id == kind).expect("declared");
        assert_eq!(item.shape, declared.shape, "{key}");
    }
    let book = s
        .item(&id_of(&s, "book.mock"))
        .expect("read")
        .expect("the book");
    let sequence = book.shape.sequence.expect("a sequence");
    assert_eq!(
        sequence.direction,
        direction::LTR,
        "the recognition's override wins over the kind's rtl"
    );
}

/// Records the siblings each entry is recognised with.
struct Siblings(std::sync::Mutex<Vec<(String, Vec<String>)>>);

impl areyto_api::ContentType for Siblings {
    fn describe(
        &self,
    ) -> Result<
        areyto_api::kinds::content_type::ContentTypeInfo,
        areyto_api::guatiao::library::ProviderError,
    > {
        areyto_api::testing::mocks::MockContentType.describe()
    }

    fn recognise(
        &self,
        probe: areyto_api::kinds::content_type::Probe,
    ) -> Result<
        areyto_api::kinds::content_type::Recognition,
        areyto_api::guatiao::library::ProviderError,
    > {
        let mut siblings = probe.siblings.clone();
        siblings.sort();
        self.0
            .lock()
            .expect("the record")
            .push((probe.key.clone(), siblings));
        areyto_api::testing::mocks::MockContentType.recognise(probe)
    }

    fn icon(
        &self,
        item: &areyto_api::guatiao::Map,
    ) -> Result<areyto_api::models::IconRef, areyto_api::guatiao::library::ProviderError> {
        areyto_api::testing::mocks::MockContentType.icon(item)
    }
}

#[test]
fn a_type_is_told_the_names_beside_an_entry() {
    let src = source(&[
        ("music/Album.mock", "a"),
        ("music/Album.cue", "b"),
        ("music/cover.jpg", "c"),
        ("other/Album.cue", "d"),
        ("top.mock", "e"),
    ]);
    let mut providers = areyto_core::registry::Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src))
        .expect("the source");
    let seen = Arc::new(Siblings(std::sync::Mutex::default()));
    providers
        .add_content_type(seen.clone(), 0)
        .expect("the type");
    run_scan(&mut store(), &providers, &library());
    let record = seen.0.lock().expect("the record");
    let of = |key: &str| {
        record
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    };
    assert_eq!(of("music/Album.mock"), ["Album.cue", "cover.jpg"]);
    assert!(of("top.mock").is_empty(), "{:?}", of("top.mock"));
}

/// The mock type declaring `version` as its reader; until `fixed` it declines `odd.mock` and fails to probe a file
/// holding `#broken`.
struct Versioned {
    version: Option<u32>,
    fixed: bool,
    calls: Arc<core::sync::atomic::AtomicUsize>,
}

impl Versioned {
    fn new(version: Option<u32>, fixed: bool) -> Versioned {
        Versioned {
            version,
            fixed,
            calls: Arc::default(),
        }
    }
}

impl areyto_api::ContentType for Versioned {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut info = MockContentType.describe()?;
        info.reader_version = self.version;
        Ok(info)
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.fixed && probe.name == "odd.mock" {
            return Ok(Recognition::not_mine());
        }
        MockContentType.recognise(probe)
    }

    fn icon(&self, item: &areyto_api::guatiao::Map) -> Result<IconRef, ProviderError> {
        MockContentType.icon(item)
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let bytes = areyto_core::access::read_up_to(stream, 1 << 20)?;
        if !self.fixed && bytes.windows(7).any(|w| w == b"#broken") {
            return Err(areyto_api::error::bad_value("unreadable"));
        }
        MockContentType.probe(&mut MockStream::new(bytes))
    }
}

/// The mock sidecar provider declaring `version` as its reader.
struct VersionedSidecar(Option<u32>);

impl Metadata for VersionedSidecar {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        let mut info = MockMetadata::sidecar().describe()?;
        info.reader_version = self.0;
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
        MockMetadata::sidecar().read(item, key, at)
    }
}

const READ_AGAIN: [(&str, &str); 4] = [
    ("a.mock", "#title A"),
    ("bad.mock", "#title Bad\n#broken"),
    ("odd.mock", "#title Odd"),
    ("b.txt", "not mine"),
];

/// Providers with the memory source and `t`.
fn with_type(src: &MemorySource, t: Arc<dyn areyto_api::ContentType>) -> Providers {
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers.add_content_type(t, 0).expect("the type");
    providers
}

fn quiet(report: &ScanReport) -> bool {
    report.new.is_empty() && report.changed.is_empty()
}

#[test]
fn a_newer_reader_reads_its_entries_again_and_fills_what_it_failed_on() {
    let src = source(&READ_AGAIN);
    let mut s = store();
    let before = Arc::new(Versioned::new(Some(1), false));
    let first = run_scan(&mut s, &with_type(&src, before), &library());
    assert_eq!(
        first.unrecognised, 2,
        "odd.mock declined, b.txt no type's: {first:?}"
    );
    let bad = id_of(&s, "bad.mock");
    let layer = names::source::of(names::source::TYPE, "mock");
    assert!(
        s.record(&bad, &layer).expect("read").is_none(),
        "a failed probe keeps no record"
    );

    let fixed = Arc::new(Versioned::new(Some(2), true));
    let calls = fixed.calls.clone();
    let providers = with_type(&src, fixed);
    let second = run_scan(&mut s, &providers, &library());
    assert_eq!(
        second.unchanged, 1,
        "only b.txt, which no hint covers: {second:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "a, bad and odd are recognised again"
    );
    let a = id_of(&s, "a.mock");
    assert!(
        second.changed.contains(&a) && second.changed.contains(&bad),
        "{second:?}"
    );
    let odd = id_of(&s, "odd.mock");
    assert!(
        second.new.contains(&odd),
        "the entry it declined is an item now: {second:?}"
    );
    let record = s
        .record(&bad, &layer)
        .expect("read")
        .expect("the entry it failed on has its record now");
    assert!(record.fields.get("bytes").is_some(), "{record:?}");
    assert!(
        second
            .notices
            .iter()
            .any(|n| n.text.contains("'type:mock' reads at version 2")),
        "{:?}",
        second.notices
    );

    let third = run_scan(&mut s, &providers, &library());
    assert_eq!(third.unchanged, 4, "{third:?}");
    assert!(quiet(&third), "{third:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "the third scan read nothing again"
    );
}

#[test]
fn an_unchanged_reader_version_reads_nothing_again() {
    let src = source(&READ_AGAIN);
    let mut s = store();
    run_scan(
        &mut s,
        &with_type(&src, Arc::new(Versioned::new(Some(1), false))),
        &library(),
    );
    // Fixed, but at the same version: nothing tells the scan to read again.
    let same = Arc::new(Versioned::new(Some(1), true));
    let calls = same.calls.clone();
    let again = run_scan(&mut s, &with_type(&src, same), &library());
    assert_eq!(again.unchanged, 4, "{again:?}");
    assert!(quiet(&again), "{again:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "nothing recognised again");
}

#[test]
fn an_older_reader_reads_nothing_again_and_lowers_no_record() {
    let src = source(&READ_AGAIN);
    let mut s = store();
    let newer = Arc::new(Versioned::new(Some(2), true));
    run_scan(&mut s, &with_type(&src, newer.clone()), &library());
    assert_eq!(seen(&s).version("type:mock"), 2);

    // A node of an older build, sharing the catalog.
    let older = Arc::new(Versioned::new(Some(1), false));
    let calls = older.calls.clone();
    let report = run_scan(&mut s, &with_type(&src, older), &library());
    assert_eq!(report.unchanged, 4, "{report:?}");
    assert!(quiet(&report), "{report:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the older node read nothing again"
    );
    assert_eq!(
        seen(&s).version("type:mock"),
        2,
        "the record is not lowered"
    );

    let before = newer.calls.load(Ordering::SeqCst);
    let back = run_scan(&mut s, &with_type(&src, newer.clone()), &library());
    assert_eq!(back.unchanged, 4, "{back:?}");
    assert_eq!(
        newer.calls.load(Ordering::SeqCst),
        before,
        "the newer node has read them already"
    );
}

#[test]
fn a_newer_metadata_reader_reads_again_the_entries_of_the_types_it_covers() {
    let src = source(&FILES);
    let mut s = store();
    let mut providers = providers(&src);
    providers
        .add_metadata(Arc::new(VersionedSidecar(None)))
        .expect("the provider");
    run_scan(&mut s, &providers, &library());

    let mut providers = common::index::providers(&src);
    providers
        .add_metadata(Arc::new(VersionedSidecar(Some(1))))
        .expect("the provider");
    let report = run_scan(&mut s, &providers, &library());
    let mut changed = report.changed.clone();
    changed.sort();
    let mut items = vec![id_of(&s, "a.mock"), id_of(&s, "show/s01e01.mock")];
    items.sort();
    assert_eq!(changed, items, "{report:?}");
    assert_eq!(report.unchanged, 1, "b.txt has no item to pair: {report:?}");
}

#[test]
fn a_full_scan_reads_every_entry_once_and_the_next_reads_none() {
    let src = source(&FILES);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let counted = TestType::new("mock");
    let calls = counted.calls.clone();
    providers
        .add_content_type(Arc::new(counted), 0)
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let first = calls.load(Ordering::SeqCst);

    let full = scan::scan_with(&mut s, &providers, &library(), &ScanOptions { full: true })
        .expect("a full scan");
    assert_eq!(full.unchanged, 0, "{full:?}");
    assert_eq!(full.changed.len(), 2, "{full:?}");
    assert_eq!(full.unrecognised, 1, "{full:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2 * first,
        "each entry recognised once more"
    );

    let next = run_scan(&mut s, &providers, &library());
    assert_eq!(next.unchanged, 3, "{next:?}");
    assert!(quiet(&next), "{next:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2 * first,
        "the next scan read nothing again"
    );
}

/// The readers recorded for the memory source.
fn seen(s: &areyto_core::DbStore) -> Readers {
    let value = s
        .setting(scan::READERS, SOURCE)
        .expect("read")
        .expect("the source's readers are recorded");
    Readers::from_value(&value).expect("a record of readers")
}

/// The mock type, reading at `version`: from version 2 it puts nothing in a set, and it never can read the bytes.
struct NameOnly(u32);

impl areyto_api::ContentType for NameOnly {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut info = MockContentType.describe()?;
        info.reader_version = Some(self.0);
        Ok(info)
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let mut recognition = MockContentType.recognise(probe)?;
        recognition
            .hints
            .set(areyto_api::facets::id::TITLE, "In the name");
        if self.0 > 1 {
            recognition.group = None;
        }
        Ok(recognition)
    }

    fn icon(&self, item: &areyto_api::guatiao::Map) -> Result<IconRef, ProviderError> {
        MockContentType.icon(item)
    }

    fn probe(&self, _: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        Err(areyto_api::error::bad_value("unreadable"))
    }
}

#[test]
fn a_file_whose_bytes_cannot_be_read_keeps_what_its_name_says() {
    let src = source(&[("film [tags].mock", "")]);
    let mut s = store();
    run_scan(&mut s, &with_type(&src, Arc::new(NameOnly(1))), &library());
    let item = s
        .item(&id_of(&s, "film [tags].mock"))
        .expect("read")
        .expect("the item");
    assert_eq!(item.title.as_deref(), Some("In the name"));
}

#[test]
fn a_set_whose_items_leave_it_goes_with_the_set_it_was_in() {
    let src = source(&[("show/one/s01e01.mock", "")]);
    let mut s = store();
    let first = run_scan(&mut s, &with_type(&src, Arc::new(NameOnly(1))), &library());
    assert_eq!(first.containers.len(), 2, "{first:?}");
    let second = run_scan(&mut s, &with_type(&src, Arc::new(NameOnly(2))), &library());
    assert_eq!(second.changed.len(), 1, "{second:?}");
    for id in &first.containers {
        assert!(s.item(id).expect("read").is_none(), "{id} stays, empty");
    }
    let alone = s
        .item(&second.changed[0])
        .expect("read")
        .expect("the item stays");
    assert_eq!(alone.parent, None);
}

/// The mock type, whose probe of a file holding `#cut` says so beside what it read.
struct Noticing;

impl areyto_api::ContentType for Noticing {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        MockContentType.describe()
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        MockContentType.recognise(probe)
    }

    fn icon(&self, item: &areyto_api::guatiao::Map) -> Result<IconRef, ProviderError> {
        MockContentType.icon(item)
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let bytes = areyto_core::access::read_up_to(stream, 1 << 20)?;
        let cut = bytes.windows(4).any(|w| w == b"#cut");
        let mut probed = MockContentType.probe(&mut MockStream::new(bytes))?;
        if cut {
            let warning = Notice {
                level: names::level::WARNING.to_string(),
                subject: None,
                text: "it is cut short".to_string(),
            };
            probed.notices.push(warning);
        }
        Ok(probed)
    }
}

#[test]
fn what_a_probe_says_it_would_not_give_is_in_the_report_under_its_entry() {
    let src = source(&[("a.mock", "#title A"), ("b.mock", "#title B\n#cut")]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Noticing), 0)
        .expect("the type");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    assert_eq!(report.new.len(), 2, "both are items: {report:?}");
    let said: Vec<_> = report
        .notices
        .iter()
        .map(|n| (n.level.as_str(), n.subject.as_deref(), n.text.as_str()))
        .collect();
    assert_eq!(said, [("warning", Some("b.mock"), "it is cut short")]);
    // An entry that has not changed is not read, so says nothing again.
    let again = run_scan(&mut s, &providers, &library());
    assert!(again.notices.is_empty(), "{:?}", again.notices);
}
