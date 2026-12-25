//! Lookups: a provider that reaches a service is asked off the scan, by jobs. A match is kept and read again by its
//! key, never searched twice; a doubtful one waits for a person and is never applied; a busy service is waited out
//! as it asks; a failure is retried a bounded number of times; a person's title and choice stand.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Value};
use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo, Pace};
use areyto_api::kinds::source::SourceAccess;
use areyto_api::models::{ItemRef, Record};
use areyto_api::names;
use areyto_core::jobs::{priority, state as job_state};
use areyto_core::library::Library;
use areyto_core::lookup::{self, Choice, LookupReport, Lookups, Pacer, Plan};
use areyto_core::pair::{self, MetaLink, link_state};
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use common::index::*;
use common::store;

const PROVIDER: &str = "test-online";

/// What the service answers to a search.
#[derive(Clone)]
enum Answer {
    /// These hits, by key and confidence.
    Hits(Vec<(&'static str, u8)>),
    /// Busy for this many seconds, this many times, then the hits.
    BusyThen(u64, usize, Vec<(&'static str, u8)>),
    /// Always failing.
    Broken,
    /// This hit for a container, whose record then has an id; for an item in one, a hit only once its container has.
    ByContainer(&'static str),
    /// This hit for a container, nothing for an item in one.
    OnlyContainer(&'static str),
}

/// An online provider for tests: it counts its searches and reads, and answers a record titled by the key read.
struct Service {
    answer: Answer,
    version: u32,
    at_once: u32,
    searches: Arc<AtomicUsize>,
    reads: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<ItemRef>>>,
}

impl Service {
    fn new(answer: Answer) -> Service {
        Service {
            answer,
            version: 1,
            at_once: 2,
            searches: Arc::default(),
            reads: Arc::default(),
            asked: Arc::default(),
        }
    }
}

fn candidates(hits: &[(&'static str, u8)]) -> Vec<Candidate> {
    hits.iter()
        .map(|(key, confidence)| Candidate {
            key: (*key).to_string(),
            title: format!("Found {key}"),
            year: Some(2001),
            confidence: *confidence,
            ..Candidate::default()
        })
        .collect()
}

impl Metadata for Service {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: PROVIDER.to_string(),
            title: "A service".to_string(),
            content_types: vec!["mock".to_string()],
            location: names::location::ONLINE.to_string(),
            sends_content: true,
            reader_version: Some(self.version),
            pace: Some(Pace {
                per_second: 1000,
                at_once: self.at_once,
            }),
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = at;
        let n = self.searches.fetch_add(1, Ordering::SeqCst);
        self.asked.lock().expect("asked").push(item.clone());
        match &self.answer {
            Answer::OnlyContainer(key) => Ok(if item.parents.is_empty() {
                candidates(&[(*key, 100)])
            } else {
                Vec::new()
            }),
            Answer::ByContainer(key) => {
                let known = item.parents.iter().any(|p| p.ids.get("mock").is_some());
                let hit = item.parents.is_empty() || known;
                Ok(if hit {
                    candidates(&[(*key, 100)])
                } else {
                    Vec::new()
                })
            }
            Answer::Hits(hits) => Ok(candidates(hits)),
            Answer::BusyThen(seconds, times, hits) => {
                if n < *times {
                    Err(error::busy_for(*seconds, "too many requests"))
                } else {
                    Ok(candidates(hits))
                }
            }
            Answer::Broken => Err(error::refused("the service is down")),
        }
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, at);
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut fields = Map::new();
        fields.set("title", Value::from(format!("Matched {key}")));
        let mut ids = Map::new();
        if matches!(self.answer, Answer::ByContainer(_)) {
            ids.set("mock", key);
        }
        Ok(Record {
            fields,
            ids,
            ..Record::default()
        })
    }
}

struct Fixture {
    providers: Providers,
    library: Library,
    store: DbStore,
    searches: Arc<AtomicUsize>,
    reads: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<ItemRef>>>,
    item: String,
}

fn fixture_with(service: Service) -> Fixture {
    let src = source(&[("a.mock", "body")]);
    let mut providers = providers(&src);
    let (searches, reads, asked) = (
        service.searches.clone(),
        service.reads.clone(),
        service.asked.clone(),
    );
    providers
        .add_metadata(Arc::new(service))
        .expect("the service");
    let mut library = library();
    library.metadata.auto_accept = 80;
    let mut store = store();
    let report = run_scan(&mut store, &providers, &library);
    let queued = lookup::queue(
        &mut store,
        &providers,
        &library,
        &report.new,
        priority::INGEST,
    )
    .expect("queued");
    assert_eq!(queued, 1, "one lookup for the one item");
    let item = id_of(&store, "a.mock");
    Fixture {
        providers,
        library,
        store,
        searches,
        reads,
        asked,
        item,
    }
}

fn fixture(answer: Answer) -> Fixture {
    fixture_with(Service::new(answer))
}

impl Fixture {
    fn run(&mut self) -> LookupReport {
        Lookups::default()
            .run(
                &mut self.store,
                &self.providers,
                core::slice::from_ref(&self.library),
            )
            .expect("lookups")
    }

    fn link(&self) -> MetaLink {
        self.store
            .links(&self.item)
            .expect("links")
            .into_iter()
            .find(|l| l.provider == PROVIDER)
            .expect("a link")
    }

    fn title(&self) -> Option<String> {
        self.store.item(&self.item).expect("item").expect("a").title
    }

    fn requeue(&mut self) -> usize {
        lookup::queue(
            &mut self.store,
            &self.providers,
            &self.library,
            core::slice::from_ref(&self.item),
            priority::INGEST,
        )
        .expect("queued")
    }

    /// Lets every waiting lookup run now, as if its wait were over.
    fn time_passes(&mut self) {
        for mut job in self.store.jobs(Some(job_state::QUEUED)).expect("jobs") {
            job.not_before = None;
            self.store.put_job(&job).expect("put");
        }
    }

    fn provider_layer(&self) -> Option<Record> {
        self.store
            .records(&self.item)
            .expect("records")
            .into_iter()
            .find(|(layer, _)| *layer == format!("metadata:{PROVIDER}"))
            .map(|(_, record)| record)
    }
}

#[test]
fn a_scan_does_not_ask_the_service() {
    let f = fixture(Answer::Hits(vec![("x1", 95)]));
    assert_eq!(f.searches.load(Ordering::SeqCst), 0);
    assert!(f.store.links(&f.item).expect("links").is_empty());
}

#[test]
fn an_item_made_before_its_provider_is_asked_about_at_the_next_scan_and_once() {
    let src = source(&[("a.mock", "body")]);
    let mut providers = providers(&src);
    let library = library();
    let mut store = store();
    let first = run_scan(&mut store, &providers, &library);
    let before = lookup::queue_unasked(
        &mut store,
        &providers,
        &library,
        &first.new,
        priority::INGEST,
    );
    assert_eq!(before.expect("queued"), 0, "nobody to ask");

    let service = Service::new(Answer::Hits(vec![("x1", 95)]));
    let (searches, reads) = (service.searches.clone(), service.reads.clone());
    providers
        .add_metadata(Arc::new(service))
        .expect("the service");
    for (round, wanted) in [(1, 1), (2, 0)] {
        let report = run_scan(&mut store, &providers, &library);
        assert_eq!(report.unchanged, 1);
        assert_eq!(report.kept, first.new, "the item of the entry left alone");
        let queued = lookup::queue_unasked(
            &mut store,
            &providers,
            &library,
            &report.kept,
            priority::INGEST,
        );
        assert_eq!(queued.expect("queued"), wanted, "scan {round}");
        Lookups::default()
            .run(&mut store, &providers, core::slice::from_ref(&library))
            .expect("lookups");
    }
    assert_eq!(searches.load(Ordering::SeqCst), 1);
    assert_eq!(reads.load(Ordering::SeqCst), 1, "not read again either");
}

#[test]
fn a_sure_match_is_linked_read_and_retitles_the_item() {
    let mut f = fixture(Answer::Hits(vec![("x1", 95), ("x2", 40)]));
    let name_title = f.title();
    let report = f.run();
    assert_eq!(report.linked, 1, "{report:?}");
    let link = f.link();
    assert_eq!(link.state, link_state::LINKED);
    assert_eq!(link.key, "x1");
    assert_eq!(link.version, Some(1));
    assert_eq!(f.reads.load(Ordering::SeqCst), 1);
    assert_eq!(f.title().as_deref(), Some("Matched x1"));
    assert_ne!(f.title(), name_title);
    let asked = f.asked.lock().expect("asked");
    assert_eq!(
        asked[0].key.as_deref(),
        Some("a.mock"),
        "the item is named by its key"
    );
}

#[test]
fn a_matched_item_is_read_again_not_searched_again() {
    let mut f = fixture(Answer::Hits(vec![("x1", 95)]));
    f.run();
    assert_eq!(f.requeue(), 1);
    f.run();
    assert_eq!(f.searches.load(Ordering::SeqCst), 1, "searched once");
    assert_eq!(f.reads.load(Ordering::SeqCst), 2, "read by its key again");
    assert_eq!(f.link().key, "x1");
}

#[test]
fn a_newer_reader_searches_again() {
    let link = MetaLink {
        state: link_state::LINKED.to_string(),
        version: Some(1),
        ..MetaLink::default()
    };
    assert_eq!(lookup::plan(Some(&link), 1), Plan::Read);
    assert_eq!(lookup::plan(Some(&link), 2), Plan::Search);
    assert_eq!(lookup::plan(None, 1), Plan::Search);
    let chosen = MetaLink {
        locked: true,
        ..link.clone()
    };
    assert_eq!(
        lookup::plan(Some(&chosen), 2),
        Plan::Read,
        "a person's choice stands"
    );
    let declined = MetaLink {
        state: link_state::DECLINED.to_string(),
        locked: true,
        ..link
    };
    assert_eq!(lookup::plan(Some(&declined), 2), Plan::Nothing);
}

#[test]
fn a_doubtful_match_waits_and_is_never_applied() {
    let mut f = fixture(Answer::Hits(vec![("x1", 60), ("x2", 55)]));
    let name_title = f.title();
    let report = f.run();
    assert_eq!(report.pending, 1, "{report:?}");
    let link = f.link();
    assert_eq!(link.state, link_state::PENDING);
    assert_eq!(link.candidates.len(), 2);
    assert_eq!(f.reads.load(Ordering::SeqCst), 0, "nothing read");
    assert!(f.provider_layer().is_none(), "nothing written");
    assert_eq!(f.title(), name_title);
    // Asked again, a pending match is neither searched again nor applied.
    assert_eq!(f.requeue(), 0);
}

#[test]
fn a_busy_service_is_waited_out_as_it_asks() {
    let mut f = fixture(Answer::BusyThen(30, 1, vec![("x1", 95)]));
    let report = f.run();
    assert_eq!(report.waiting, 1, "{report:?}");
    let jobs = f.store.jobs(Some(job_state::QUEUED)).expect("jobs");
    assert_eq!(jobs.len(), 1);
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_millis(),
    )
    .expect("a time");
    let not_before = jobs[0].not_before.expect("a wait");
    assert!(
        not_before >= now + 25_000 && not_before <= now + 35_000,
        "waits the 30 s asked: {not_before} against {now}"
    );
    // Not before its time.
    f.run();
    assert_eq!(f.searches.load(Ordering::SeqCst), 1);
    f.time_passes();
    let report = f.run();
    assert_eq!(report.linked, 1, "{report:?}");
    assert_eq!(f.searches.load(Ordering::SeqCst), 2);
}

/// Claimed together, a member is told of its container as that was before either was looked up.
#[test]
fn a_member_looked_up_beside_its_container_is_asked_again_once_the_container_is_matched() {
    let src = source(&[("show/s01e01.mock", "one"), ("show/s01e02.mock", "two")]);
    let mut providers = providers(&src);
    // One at a time, in order: the container is matched while the member claimed with it still waits its turn.
    let service = Service {
        at_once: 1,
        ..Service::new(Answer::ByContainer("k1"))
    };
    let searches = service.searches.clone();
    providers
        .add_metadata(Arc::new(service))
        .expect("the service");
    let mut library = library();
    library.metadata.auto_accept = 80;
    let mut store = store();
    let report = run_scan(&mut store, &providers, &library);
    let queued = lookup::queue(
        &mut store,
        &providers,
        &library,
        &report.new,
        priority::INGEST,
    )
    .expect("queued");
    assert_eq!(queued, 3, "the container and its two members");
    let run = |store: &mut DbStore| {
        Lookups::default()
            .run(store, &providers, core::slice::from_ref(&library))
            .expect("lookups")
    };
    run(&mut store);
    for key in ["show/s01e01.mock", "show/s01e02.mock"] {
        let links = store.links(&id_of(&store, key)).expect("links");
        assert_eq!(links.len(), 1, "{key}");
        assert_eq!(links[0].state, link_state::LINKED, "{key}: {links:?}");
    }
    assert!(
        store
            .jobs(Some(job_state::QUEUED))
            .expect("jobs")
            .is_empty()
    );
    let asked = searches.load(Ordering::SeqCst);
    assert!(
        asked <= 5,
        "each member at most twice, not {asked} searches"
    );
}

/// One nothing is found for, its container matched all along, is not asked for ever.
#[test]
fn a_member_nothing_is_found_for_is_not_asked_for_ever() {
    let src = source(&[("show/s01e01.mock", "one")]);
    let mut providers = providers(&src);
    let service = Service {
        at_once: 1,
        ..Service::new(Answer::OnlyContainer("k1"))
    };
    let searches = service.searches.clone();
    providers
        .add_metadata(Arc::new(service))
        .expect("the service");
    let mut library = library();
    library.metadata.auto_accept = 80;
    let mut store = store();
    let report = run_scan(&mut store, &providers, &library);
    lookup::queue(
        &mut store,
        &providers,
        &library,
        &report.new,
        priority::INGEST,
    )
    .expect("queued");
    Lookups::default()
        .run(&mut store, &providers, core::slice::from_ref(&library))
        .expect("lookups");
    let links = store
        .links(&id_of(&store, "show/s01e01.mock"))
        .expect("links");
    assert_eq!(links[0].state, link_state::PENDING);
    assert!(
        store
            .jobs(Some(job_state::QUEUED))
            .expect("jobs")
            .is_empty()
    );
    assert_eq!(
        searches.load(Ordering::SeqCst),
        3,
        "the container, the member, and it once more"
    );
}

#[test]
fn a_failure_is_retried_but_not_for_ever() {
    let mut f = fixture(Answer::Broken);
    let attempts = Lookups::default().attempts as usize;
    for _ in 0..attempts + 3 {
        f.run();
        f.time_passes();
    }
    assert_eq!(f.searches.load(Ordering::SeqCst), attempts);
    assert_eq!(
        f.store.jobs(Some(job_state::QUEUED)).expect("jobs").len(),
        0
    );
    assert_eq!(
        f.store.jobs(Some(job_state::FAILED)).expect("jobs").len(),
        1
    );
}

#[test]
fn a_persons_title_stands_over_a_match() {
    let mut f = fixture(Answer::Hits(vec![("x1", 95)]));
    pair::edit(
        &mut f.store,
        &f.providers,
        &f.library,
        &f.item,
        "title",
        Value::from("Mine"),
        "person:a",
    )
    .expect("an edit");
    f.run();
    assert_eq!(f.link().state, link_state::LINKED);
    assert_eq!(f.title().as_deref(), Some("Mine"));
}

#[test]
fn a_person_picks_a_candidate_none_or_again() {
    let mut f = fixture(Answer::Hits(vec![("x1", 60), ("x2", 50)]));
    let name_title = f.title();
    f.run();
    let library = f.library.clone();
    let refused = lookup::choose(
        &mut f.store,
        &f.providers,
        &library,
        &f.item,
        PROVIDER,
        &Choice::Candidate("x9".to_string()),
        "person:a",
    );
    assert!(refused.is_err(), "a key not found is refused");
    let link = lookup::choose(
        &mut f.store,
        &f.providers,
        &library,
        &f.item,
        PROVIDER,
        &Choice::Candidate("x2".to_string()),
        "person:a",
    )
    .expect("chosen");
    assert_eq!(
        (link.state.as_str(), link.locked),
        (link_state::LINKED, true)
    );
    assert_eq!(link.chosen_by, "person:a");
    f.run();
    assert_eq!(f.title().as_deref(), Some("Matched x2"));
    assert_eq!(
        f.searches.load(Ordering::SeqCst),
        1,
        "a choice is read, not searched"
    );

    let link = lookup::choose(
        &mut f.store,
        &f.providers,
        &library,
        &f.item,
        PROVIDER,
        &Choice::None,
        "person:a",
    )
    .expect("declined");
    assert_eq!(link.state, link_state::DECLINED);
    assert!(link.locked, "a person's \"none\" is kept");
    assert_eq!(
        lookup::plan(Some(&link), 99),
        Plan::Nothing,
        "not even a newer reader searches again what a person declined"
    );
    assert_eq!(f.title(), name_title, "the name's title is back");
    assert!(f.provider_layer().is_none_or(|r| r.fields.is_empty()));
    assert_eq!(f.requeue(), 0, "a declined item is not searched");

    lookup::choose(
        &mut f.store,
        &f.providers,
        &library,
        &f.item,
        PROVIDER,
        &Choice::Again,
        "person:a",
    )
    .expect("again");
    f.run();
    assert_eq!(
        f.searches.load(Ordering::SeqCst),
        2,
        "searched again when asked"
    );
}

#[test]
fn lookups_resume_after_a_restart() {
    let mut f = fixture(Answer::Hits(vec![("x1", 95)]));
    // A run that claimed the job and stopped: its claim lapses and another run takes it.
    let node = areyto_core::nodes::Node {
        id: "gone".to_string(),
        services: vec![PROVIDER.to_string()],
        ..areyto_core::nodes::Node::default()
    };
    let claimed = f
        .store
        .claim(&node, Duration::from_millis(1), 1, true)
        .expect("claim");
    assert_eq!(claimed.len(), 1);
    std::thread::sleep(Duration::from_millis(50));
    let report = f.run();
    assert_eq!(report.linked, 1, "{report:?}");
}

#[test]
fn an_enricher_worker_never_takes_a_lookup() {
    let mut f = fixture(Answer::Hits(vec![("x1", 95)]));
    let worker = areyto_core::nodes::Node {
        id: "worker".to_string(),
        ..areyto_core::nodes::Node::default()
    };
    let claimed = f
        .store
        .claim(&worker, Duration::from_secs(60), 10, true)
        .expect("claim");
    assert!(claimed.is_empty(), "{claimed:?}");
}

#[test]
fn the_pace_spaces_requests() {
    let pacer = Pacer::new(&Pace {
        per_second: 10,
        at_once: 1,
    });
    let start = Instant::now();
    for _ in 0..5 {
        pacer.wait();
    }
    assert!(
        start.elapsed() >= Duration::from_millis(380),
        "{:?}",
        start.elapsed()
    );
}
