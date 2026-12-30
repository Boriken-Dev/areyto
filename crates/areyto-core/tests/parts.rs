//! Parts: the entries inside an item. An enricher's parts are items of their whole, replaced when it runs again; a
//! person's parts are checked by the whole's type and survive every provider's rerun; an enricher for parts runs
//! once per part, told its slice.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use std::sync::Mutex;

use areyto_api::facets::{Part, Selector};
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
use areyto_api::kinds::enricher::{
    Applies, EnrichInput, Enricher, EnricherInfo, Enrichment, Job, ModelInfo,
};
use areyto_api::models::IconRef;
use areyto_api::shape::{self, Shape, TocEntry};
use areyto_api::testing::mocks::{MockContentType, MockEnricher};
use areyto_api::{ByteStream, ContentType, names};
use areyto_core::jobs::{HASH, Scheduler};
use areyto_core::profile::ComputeProfile;
use areyto_core::query::{Query, Term, field, op};
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Error, Item, Store, parts};
use common::index::*;
use common::{store, text};

const PERSON: &str = "person:ana";
const CUTTER: &str = "enricher:cutter";

fn scene(key: &str, start: u64, end: u64, mood: &str) -> Part {
    Part {
        key: key.to_string(),
        title: format!("Scene {key}"),
        item_kind: "mockscene".to_string(),
        selector: Selector::time(start, Some(end)),
        facets: vec![text("mood", mood)],
        ..Part::default()
    }
}

/// Applies to scenes, reporting a part of each: what no part may have.
struct Nester;

impl Enricher for Nester {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            id: "nester".to_string(),
            applies_to: vec![Applies {
                item_kinds: vec!["mockscene".to_string()],
                selectors: vec![names::selector::TIME.to_string()],
                ..Applies::default()
            }],
            ..MockEnricher.describe()?
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = (job, input);
        Ok(Enrichment {
            parts: vec![scene("inner", 0, 10, "deep")],
            ..Enrichment::default()
        })
    }
}

/// Reports the parts it is given, under a model version that can be bumped to make it run again.
struct Cutter {
    parts: Arc<Mutex<Vec<Part>>>,
    version: Arc<Mutex<String>>,
}

impl Enricher for Cutter {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            id: "cutter".to_string(),
            applies_to: vec![Applies {
                item_kinds: vec!["mockclip".to_string()],
                ..Applies::default()
            }],
            model: Some(ModelInfo {
                name: "cutter".to_string(),
                version: self.version.lock().expect("the version").clone(),
                licence: None,
            }),
            ..MockEnricher.describe()?
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = (job, input);
        Ok(Enrichment {
            parts: self.parts.lock().expect("the parts").clone(),
            ..Enrichment::default()
        })
    }
}

/// Applies to scenes only, and keeps the selector each job carried.
struct Watcher {
    seen: Arc<Mutex<Vec<Option<Selector>>>>,
}

impl Enricher for Watcher {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            id: "watcher".to_string(),
            applies_to: vec![Applies {
                item_kinds: vec!["mockscene".to_string()],
                selectors: vec![names::selector::TIME.to_string()],
                ..Applies::default()
            }],
            ..MockEnricher.describe()?
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        // A part's bytes are its whole's.
        let mut stream = input.open(0)?;
        let mut buffer = [0u8; 64];
        let n = stream.read(&mut buffer)?;
        assert_eq!(&buffer[..usize::try_from(n).unwrap_or(0)], b"red fox");
        self.seen.lock().expect("seen").push(job.selector);
        Ok(Enrichment::default())
    }
}

struct World {
    store: DbStore,
    providers: Providers,
    clip: String,
    parts: Arc<Mutex<Vec<Part>>>,
    version: Arc<Mutex<String>>,
    seen: Arc<Mutex<Vec<Option<Selector>>>>,
}

/// A clip and a still scanned; the cutter reports `cut` of the clip; the watcher enriches scenes.
fn world(cut: Vec<Part>) -> World {
    let src = source(&[("clip.mock", "red fox"), ("a.mock", "cat")]);
    let mut providers = providers(&src);
    let parts = Arc::new(Mutex::new(cut));
    let version = Arc::new(Mutex::new("1".to_string()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    providers
        .add_enricher(Arc::new(Cutter {
            parts: Arc::clone(&parts),
            version: Arc::clone(&version),
        }))
        .expect("the cutter");
    providers
        .add_enricher(Arc::new(Watcher {
            seen: Arc::clone(&seen),
        }))
        .expect("the watcher");
    let mut store = store();
    let report = run_scan(&mut store, &providers, &library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut store, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut store, &providers, false).expect("ran");
    let clip = id_of(&store, "clip.mock");
    World {
        store,
        providers,
        clip,
        parts,
        version,
        seen,
    }
}

fn ids(store: &DbStore, query: &Query) -> Vec<String> {
    let mut ids = store.query(query).expect("a query").ids;
    ids.sort();
    ids
}

fn keys(parts: &[Item]) -> Vec<String> {
    parts
        .iter()
        .filter_map(|p| p.part_of.as_ref())
        .map(|o| o.key.clone())
        .collect()
}

fn term(facet: &str, op: &str, value: &str) -> Term {
    Term {
        facet: facet.to_string(),
        op: op.to_string(),
        value: value.to_string(),
    }
}

/// The cutter's version moves on and its reruns run.
fn rerun(w: &mut World) {
    *w.version.lock().expect("the version") = "2".to_string();
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .refresh_models(&mut w.store, &w.providers)
        .expect("refreshed");
    scheduler
        .run(&mut w.store, &w.providers, true)
        .expect("ran");
}

#[test]
fn an_enricher_s_parts_are_items_of_their_whole_with_their_own_values() {
    let w = world(vec![
        scene("a", 1000, 2000, "tense"),
        scene("b", 0, 1000, "calm"),
        Part {
            item_kind: "mockstill".to_string(),
            ..scene("c", 2000, 2001, "still")
        },
        Part {
            item_kind: "unknown".to_string(),
            ..scene("d", 3000, 4000, "odd")
        },
    ]);
    let found = w.store.parts(&w.clip).expect("parts");
    assert_eq!(
        keys(&found),
        ["b", "a", "c", "d"],
        "in the order of their slices, not their keys"
    );
    let first = &found[0];
    assert_eq!(first.id, format!("{}#enricher:cutter#b", w.clip));
    assert_eq!(first.id, parts::id(&w.clip, CUTTER, "b"));
    assert_eq!(
        found[2].shape.temporality,
        areyto_api::shape::temporality::STATIC,
        "a part's shape is its own kind's"
    );
    assert_eq!(first.parent.as_deref(), Some(w.clip.as_str()));
    assert_eq!(first.item_kind, "mockscene");
    assert_eq!(first.title.as_deref(), Some("Scene b"));
    assert_eq!(first.content_type, "mock");
    assert_eq!(first.shape.structure, areyto_api::shape::structure::STREAM);
    let whole = w.store.item(&w.clip).expect("the clip").expect("stored");
    assert_eq!(first.source, whole.source, "its bytes are its whole's");
    assert_eq!(
        found[3].shape, whole.shape,
        "a kind its type does not describe takes the whole's shape"
    );
    let part_of = first.part_of.as_ref().expect("a part");
    assert_eq!(part_of.layer, CUTTER);
    assert_eq!(part_of.selector, Selector::time(0, Some(1000)));
    let first = &found[1];

    let tense = Query {
        all: vec![term("mood", op::EQ, "tense")],
        ..Query::default()
    };
    assert_eq!(
        ids(&w.store, &tense),
        core::slice::from_ref(&first.id),
        "a part's values are its own"
    );
    let mut both: Vec<String> = found.iter().map(|p| p.id.clone()).collect();
    both.sort();
    let is_part = Query {
        all: vec![term(field::PART, op::EXISTS, "")],
        ..Query::default()
    };
    assert_eq!(ids(&w.store, &is_part), both);
    let wholes = Query {
        not: vec![term(field::PART, op::EXISTS, "")],
        ..Query::default()
    };
    let mut expected = vec![w.clip.clone(), id_of(&w.store, "a.mock")];
    expected.sort();
    assert_eq!(ids(&w.store, &wholes), expected);
    let by_layer = Query {
        all: vec![term(field::PART, op::EQ, CUTTER)],
        ..Query::default()
    };
    assert_eq!(ids(&w.store, &by_layer), both);
}

#[test]
fn a_rerun_that_reports_one_part_fewer_removes_that_part_only() {
    let mut w = world(vec![
        scene("a", 0, 1000, "calm"),
        scene("b", 1000, 2000, "tense"),
    ]);
    let b = parts::id(&w.clip, CUTTER, "b");
    *w.parts.lock().expect("the parts") = vec![scene("a", 0, 1000, "still calm")];
    rerun(&mut w);
    assert_eq!(
        w.seen.lock().expect("seen").len(),
        2,
        "a part reported again is not new: its enrichers do not run again"
    );
    assert_eq!(keys(&w.store.parts(&w.clip).expect("parts")), ["a"]);
    assert_eq!(w.store.item(&b).expect("a lookup"), None);
    assert!(
        w.store.values(&b).expect("values").is_empty(),
        "nothing said about it is left"
    );
    let tense = Query {
        all: vec![term("mood", op::EQ, "tense")],
        ..Query::default()
    };
    assert!(ids(&w.store, &tense).is_empty());
    let calm = Query {
        all: vec![term("mood", op::EQ, "still calm")],
        ..Query::default()
    };
    assert_eq!(ids(&w.store, &calm), [parts::id(&w.clip, CUTTER, "a")]);
    assert!(
        w.store
            .jobs(None)
            .expect("jobs")
            .iter()
            .all(|j| j.item != b),
        "its jobs went with it"
    );
}

#[test]
fn a_person_s_part_is_checked_by_the_type_and_survives_the_enricher_s_rerun() {
    let mut w = world(vec![scene("a", 0, 1000, "calm")]);
    let made = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &w.clip,
        "The fox",
        Selector {
            kind: names::selector::TIME.to_string(),
            value: "0300-900".to_string(),
        },
    )
    .expect("a part");
    assert_eq!(made.id, parts::id(&w.clip, PERSON, "1"));
    assert_ne!(
        made.id,
        parts::id(&w.clip, CUTTER, "1"),
        "a key is its layer's"
    );
    assert_eq!(
        made.item_kind, "mockclip",
        "a person's part is of its whole's kind"
    );
    assert_eq!(
        made.part_of.as_ref().map(|o| o.selector.value.as_str()),
        Some("300-900"),
        "normalised by the type"
    );
    let second = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &w.clip,
        "The end",
        Selector::time(900, None),
    )
    .expect("another part");
    assert_eq!(second.id, parts::id(&w.clip, PERSON, "2"));

    *w.parts.lock().expect("the parts") = Vec::new();
    rerun(&mut w);
    assert_eq!(
        w.store
            .parts(&w.clip)
            .expect("parts")
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>(),
        [made.id.clone(), second.id.clone()],
        "the cutter's part is gone, the person's stay, in the order of their slices"
    );

    let edited = parts::edit(
        &mut w.store,
        &w.providers,
        PERSON,
        &made.id,
        Some("The red fox"),
        Some(Selector::time(200, Some(800))),
    )
    .expect("edited");
    assert_eq!(edited.title.as_deref(), Some("The red fox"));
    assert_eq!(
        w.store
            .item(&made.id)
            .expect("a lookup")
            .and_then(|p| p.part_of)
            .map(|o| o.selector),
        Some(Selector::time(200, Some(800)))
    );
    assert!(matches!(
        parts::delete(&mut w.store, "person:bo", &made.id),
        Err(Error::Invalid(_))
    ));
    parts::delete(&mut w.store, PERSON, &made.id).expect("deleted");
    assert_eq!(w.store.item(&made.id).expect("a lookup"), None);
}

#[test]
fn a_provider_s_part_is_not_a_person_s_to_change() {
    let mut w = world(vec![scene("a", 0, 1000, "calm")]);
    let part = parts::id(&w.clip, CUTTER, "a");
    let refused = parts::edit(
        &mut w.store,
        &w.providers,
        PERSON,
        &part,
        Some("Mine"),
        None,
    );
    assert!(
        matches!(&refused, Err(Error::Invalid(m)) if m.contains(CUTTER)),
        "{refused:?}"
    );
    assert!(matches!(
        parts::delete(&mut w.store, PERSON, &part),
        Err(Error::Invalid(_))
    ));
    assert!(w.store.item(&part).expect("a lookup").is_some());
}

#[test]
fn a_selector_the_item_kind_does_not_declare_or_its_type_refuses_is_invalid() {
    let mut w = world(Vec::new());
    let region = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &w.clip,
        "A corner",
        Selector {
            kind: names::selector::REGION.to_string(),
            value: "0,0,0.5,0.5".to_string(),
        },
    );
    assert!(
        matches!(&region, Err(Error::Invalid(m)) if m.contains("'region'") && m.contains("time")),
        "{region:?}"
    );
    let backwards = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &w.clip,
        "Backwards",
        Selector {
            kind: names::selector::TIME.to_string(),
            value: "900-300".to_string(),
        },
    );
    assert!(
        matches!(&backwards, Err(Error::Invalid(m)) if m.contains("900-300")),
        "{backwards:?}"
    );
    let still = id_of(&w.store, "a.mock");
    let undeclared = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &still,
        "Nothing",
        Selector::time(0, Some(1)),
    );
    assert!(
        matches!(undeclared, Err(Error::Invalid(_))),
        "a still declares no slices"
    );
    let made = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &w.clip,
        "Whole",
        Selector::time(0, None),
    )
    .expect("a part");
    let nested = parts::create(
        &mut w.store,
        &w.providers,
        PERSON,
        &made.id,
        "Nested",
        Selector::time(0, Some(1)),
    );
    assert!(
        matches!(nested, Err(Error::Invalid(_))),
        "a part of a part is cut from its whole"
    );
    assert!(matches!(
        parts::create(
            &mut w.store,
            &w.providers,
            PERSON,
            "nowhere",
            "x",
            Selector::time(0, None)
        ),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn an_enricher_for_parts_runs_once_per_part_told_its_slice() {
    let w = world(vec![
        scene("a", 0, 1000, "calm"),
        scene("b", 1000, 2000, "tense"),
    ]);
    let mut seen = w.seen.lock().expect("seen").clone();
    seen.sort_by_key(|s| s.as_ref().map(|s| s.value.clone()));
    assert_eq!(
        seen,
        [
            Some(Selector::time(0, Some(1000))),
            Some(Selector::time(1000, Some(2000)))
        ]
    );
    let part = parts::id(&w.clip, CUTTER, "a");
    let tasks: Vec<String> = w
        .store
        .jobs(None)
        .expect("jobs")
        .into_iter()
        .filter(|j| j.item == part)
        .map(|j| j.task)
        .collect();
    assert_eq!(
        tasks,
        ["enricher:watcher"],
        "a part is not hashed: its bytes are its whole's"
    );
    assert!(!tasks.iter().any(|t| t == HASH));
}

/// The mock type, whose probe of a clip reports two chapters as parts, or fails once `fail` is set; once
/// `navigation` is set it keeps them as the shape's table of contents and reports no parts.
#[derive(Default)]
struct Chaptered {
    fail: Arc<core::sync::atomic::AtomicBool>,
    navigation: Arc<core::sync::atomic::AtomicBool>,
}

impl ContentType for Chaptered {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        MockContentType.describe()
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        MockContentType.recognise(probe)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        MockContentType.icon(item)
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        MockContentType.check_selector(item_kind, selector)
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        if self.fail.load(core::sync::atomic::Ordering::SeqCst) {
            return Err(areyto_api::error::internal("the probe failed"));
        }
        let mut probed = MockContentType.probe(stream)?;
        if self.navigation.load(core::sync::atomic::Ordering::SeqCst) {
            let mut shape = Shape::new(shape::temporality::RECORDED, shape::structure::STREAM);
            shape.toc = vec![
                TocEntry {
                    label: "One".to_string(),
                    selector: Some(Selector::time(0, Some(500))),
                    ..TocEntry::default()
                },
                TocEntry {
                    label: "Two".to_string(),
                    selector: Some(Selector::time(500, Some(1000))),
                    ..TocEntry::default()
                },
            ];
            probed.shape = Some(shape);
            return Ok(probed);
        }
        probed.parts = vec![
            Part {
                times: vec![common::time(
                    names::time_reason::RECORDED,
                    "2026-01-02T03:04:05Z",
                    None,
                )],
                ..scene("1", 0, 500, "calm")
            },
            scene("2", 500, 1000, "tense"),
        ];
        Ok(probed)
    }
}

#[test]
fn a_type_s_probe_reports_parts_that_scan_with_their_whole() {
    let src = source(&[("clip.mock", "red fox")]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Chaptered::default()), 0)
        .expect("the type");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let clip = id_of(&s, "clip.mock");
    let layer = names::source::of(names::source::TYPE, "mock");
    let chapters = s.parts(&clip).expect("parts");
    assert_eq!(keys(&chapters), ["1", "2"]);
    assert!(
        chapters
            .iter()
            .all(|c| c.part_of.as_ref().is_some_and(|o| o.layer == layer))
    );
    for chapter in &chapters {
        assert!(report.new.contains(&chapter.id), "{:?}", report.new);
    }
    let dated = Query {
        all: vec![term(field::ANY_TIME, op::EXISTS, "")],
        ..Query::default()
    };
    assert_eq!(ids(&s, &dated), [parts::id(&clip, &layer, "1")]);
}

#[test]
fn an_enricher_runs_on_a_part_only_when_it_reads_that_kind_of_slice() {
    let w = world(vec![scene("a", 0, 1000, "calm")]);
    let part = w
        .store
        .item(&parts::id(&w.clip, CUTTER, "a"))
        .expect("a lookup")
        .expect("the part");
    let reads = |selectors: &[&str]| {
        areyto_core::jobs::applies(
            &[Applies {
                item_kinds: vec!["mockscene".to_string()],
                selectors: selectors.iter().map(|s| (*s).to_string()).collect(),
                ..Applies::default()
            }],
            &part,
        )
    };
    assert!(reads(&["time"]));
    assert!(
        !reads(&[]),
        "an enricher that names no slice runs on wholes only"
    );
    assert!(!reads(&["units"]));
    assert!(
        !areyto_core::jobs::applies(&[], &part),
        "no entry covers every whole, not parts"
    );
    let whole = w.store.item(&w.clip).expect("a lookup").expect("the clip");
    assert!(areyto_core::jobs::applies(&[], &whole));
}

#[test]
fn a_part_whose_slice_changed_is_enriched_again() {
    let mut w = world(vec![scene("a", 0, 1000, "calm")]);
    assert_eq!(w.seen.lock().expect("seen").len(), 1);
    *w.parts.lock().expect("the parts") = vec![scene("a", 0, 1500, "calm")];
    rerun(&mut w);
    assert_eq!(
        w.seen.lock().expect("seen").last().cloned().flatten(),
        Some(Selector::time(0, Some(1500)))
    );
}

#[test]
fn a_part_removed_while_its_job_runs_is_skipped_and_the_run_goes_on() {
    let mut w = world(vec![
        scene("a", 0, 1000, "calm"),
        scene("b", 1000, 2000, "tense"),
    ]);
    let b = parts::id(&w.clip, CUTTER, "b");
    *w.parts.lock().expect("the parts") = vec![scene("a", 0, 1000, "calm")];
    *w.version.lock().expect("the version") = "2".to_string();
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .refresh_models(&mut w.store, &w.providers)
        .expect("refreshed");
    // Queued after the cutter's rerun, so it runs once b is gone.
    w.store
        .put_job(&areyto_core::jobs::Job {
            item: b.clone(),
            task: "enricher:watcher".to_string(),
            state: areyto_core::jobs::state::QUEUED.to_string(),
            priority: areyto_core::jobs::priority::IDLE,
            ..areyto_core::jobs::Job::default()
        })
        .expect("the watcher queued on b");
    scheduler
        .run(&mut w.store, &w.providers, true)
        .expect("the run goes on");
    assert_eq!(w.store.item(&b).expect("a lookup"), None);
    assert!(
        w.store.values(&b).expect("values").is_empty(),
        "nothing written about b"
    );
    let jobs = w.store.jobs(None).expect("jobs");
    assert!(jobs.iter().all(|j| j.item != b), "{jobs:?}");
    assert!(
        jobs.iter()
            .all(|j| j.state != areyto_core::jobs::state::RUNNING),
        "{jobs:?}"
    );
}

#[test]
fn parts_of_a_part_are_not_kept_and_the_run_ends() {
    let mut w = world(Vec::new());
    w.providers
        .add_enricher(Arc::new(Nester))
        .expect("the nester");
    *w.parts.lock().expect("the parts") = vec![scene("a", 0, 1000, "calm")];
    rerun(&mut w);
    let part = parts::id(&w.clip, CUTTER, "a");
    assert!(w.store.parts(&part).expect("parts").is_empty());
    let nester = w
        .store
        .jobs(None)
        .expect("jobs")
        .into_iter()
        .find(|j| j.task == "enricher:nester")
        .expect("the nester ran");
    assert!(
        nester
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("parts of a part")),
        "{nester:?}"
    );
}

#[test]
fn a_provider_s_part_with_a_slice_the_type_refuses_is_not_kept() {
    let w = world(vec![
        scene("a", 0, 1000, "calm"),
        Part {
            selector: Selector {
                kind: names::selector::TIME.to_string(),
                value: "900-300".to_string(),
            },
            ..scene("backwards", 0, 0, "x")
        },
        Part {
            selector: Selector {
                kind: names::selector::REGION.to_string(),
                value: "0,0,1,1".to_string(),
            },
            ..scene("corner", 0, 0, "x")
        },
        Part {
            selector: Selector {
                kind: names::selector::TIME.to_string(),
                value: "0010-20".to_string(),
            },
            ..scene("padded", 0, 0, "x")
        },
    ]);
    let found = w.store.parts(&w.clip).expect("parts");
    assert_eq!(keys(&found), ["a", "padded"]);
    assert_eq!(
        found[1].part_of.as_ref().map(|o| o.selector.value.as_str()),
        Some("10-20"),
        "written plainly"
    );
    let cutter = w
        .store
        .jobs(None)
        .expect("jobs")
        .into_iter()
        .find(|j| j.task == CUTTER)
        .expect("the cutter ran");
    let reason = cutter.reason.unwrap_or_default();
    assert!(
        reason.contains("backwards") && reason.contains("corner"),
        "{reason}"
    );
}

#[test]
fn a_slice_another_layer_reports_is_that_layer_s() {
    let src = source(&[("clip.mock", "red fox")]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Chaptered::default()), 0)
        .expect("the type");
    providers
        .add_enricher(Arc::new(Cutter {
            parts: Arc::new(Mutex::new(vec![
                scene("same", 0, 500, "again"),
                scene("own", 0, 250, "new"),
            ])),
            version: Arc::new(Mutex::new("1".to_string())),
        }))
        .expect("the cutter");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    let clip = id_of(&s, "clip.mock");
    let layers: Vec<(String, String)> = s
        .parts(&clip)
        .expect("parts")
        .into_iter()
        .filter_map(|p| p.part_of)
        .map(|o| (o.layer, o.key))
        .collect();
    assert_eq!(
        layers,
        [
            ("type:mock".to_string(), "1".to_string()),
            (CUTTER.to_string(), "own".to_string()),
            ("type:mock".to_string(), "2".to_string()),
        ]
    );
}

#[test]
fn a_probe_that_fails_on_a_rescan_keeps_the_type_s_parts() {
    let src = source(&[("clip.mock", "red fox")]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let fail = Arc::new(core::sync::atomic::AtomicBool::new(false));
    providers
        .add_content_type(
            Arc::new(Chaptered {
                fail: Arc::clone(&fail),
                ..Chaptered::default()
            }),
            0,
        )
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let clip = id_of(&s, "clip.mock");
    assert_eq!(s.parts(&clip).expect("parts").len(), 2);
    fail.store(true, core::sync::atomic::Ordering::SeqCst);
    areyto_api::Source::write(&src, "clip.mock", b"red fox, edited").expect("rewritten");
    let report = run_scan(&mut s, &providers, &library());
    assert!(report.new.is_empty(), "{report:?}");
    let parts = s.parts(&clip).expect("parts").into_iter().map(|p| p.id);
    let with_its_parts: Vec<String> = parts.chain([clip.clone()]).collect();
    assert_eq!(report.changed, with_its_parts);
    assert!(
        report
            .notices
            .iter()
            .any(|n| n.text.contains("probing failed"))
    );
    assert_eq!(s.parts(&clip).expect("parts").len(), 2);
}

#[test]
fn only_a_person_s_layer_makes_a_person_s_parts() {
    let mut w = world(Vec::new());
    for layer in ["enricher:cutter", "ana", "person"] {
        let refused = parts::create(
            &mut w.store,
            &w.providers,
            layer,
            &w.clip,
            "x",
            Selector::time(0, None),
        );
        assert!(matches!(refused, Err(Error::Invalid(_))), "{layer}");
    }
}

#[test]
fn a_person_s_numbered_parts_sort_by_number() {
    let mut w = world(Vec::new());
    for _ in 0..10 {
        parts::create(
            &mut w.store,
            &w.providers,
            PERSON,
            &w.clip,
            "",
            Selector::time(0, None),
        )
        .expect("a part");
    }
    let found = keys(&w.store.parts(&w.clip).expect("parts"));
    assert_eq!(found, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
}

#[test]
fn a_metadata_record_s_parts_are_parts_of_the_paired_item() {
    let src = source(&[("clip.mock", "red fox"), ("clip.mock.meta", "title=Live\n")]);
    let mut providers = providers(&src);
    let mut sidecar = common::index::Scored::sidecar(90);
    sidecar.parts = vec![
        scene("1", 0, 400, "open"),
        scene("2", 400, 900, "close"),
        scene("3", 900, 100, "backwards"),
    ];
    providers
        .add_metadata(Arc::new(sidecar))
        .expect("the sidecar");
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    let clip = id_of(&s, "clip.mock");
    let found = s.parts(&clip).expect("parts");
    assert_eq!(keys(&found), ["1", "2"]);
    let layer = found[0]
        .part_of
        .as_ref()
        .map(|o| o.layer.clone())
        .unwrap_or_default();
    assert!(layer.starts_with("metadata:"), "{layer}");
    assert!(
        report.new.contains(&found[1].id),
        "the scan reports the parts as new"
    );
    assert!(
        report
            .notices
            .iter()
            .any(|n| n.text.contains("'3' is not kept")),
        "{:?}",
        report.notices
    );
}

#[test]
fn a_rescan_that_reports_chapters_as_navigation_removes_the_chapter_parts_and_keeps_a_person_s() {
    let src = source(&[("clip.mock", "red fox")]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    let navigation = Arc::new(core::sync::atomic::AtomicBool::new(false));
    providers
        .add_content_type(
            Arc::new(Chaptered {
                navigation: Arc::clone(&navigation),
                ..Chaptered::default()
            }),
            0,
        )
        .expect("the type");
    let mut s = store();
    run_scan(&mut s, &providers, &library());
    let clip = id_of(&s, "clip.mock");
    let mine = parts::create(
        &mut s,
        &providers,
        PERSON,
        &clip,
        "My cut",
        Selector::time(0, Some(1000)),
    )
    .expect("a person's part");
    let layer = names::source::of(names::source::TYPE, "mock");
    assert_eq!(
        s.parts(&clip).expect("parts").len(),
        3,
        "the catalog an older build wrote holds the provider's chapters"
    );

    navigation.store(true, core::sync::atomic::Ordering::SeqCst);
    areyto_api::Source::write(&src, "clip.mock", b"red fox, edited").expect("rewritten");
    let report = run_scan(&mut s, &providers, &library());
    assert!(report.new.is_empty(), "{report:?}");
    let parts = s.parts(&clip).expect("parts").into_iter().map(|p| p.id);
    let with_its_parts: Vec<String> = parts.chain([clip.clone()]).collect();
    assert_eq!(report.changed, with_its_parts);

    let left = s.parts(&clip).expect("parts");
    assert_eq!(keys(&left), ["1"], "only the person's part is left");
    assert_eq!(left[0].id, mine.id);
    assert!(
        left.iter()
            .all(|p| p.part_of.as_ref().is_some_and(|o| o.layer == PERSON))
    );
    assert!(
        s.item(&parts::id(&clip, &layer, "1"))
            .expect("an item")
            .is_none(),
        "the provider's chapter is no longer an item"
    );
    let whole = s.item(&clip).expect("an item").expect("the whole");
    let titles: Vec<String> = whole
        .shape
        .chapters()
        .into_iter()
        .map(|c| c.title)
        .collect();
    assert_eq!(titles, ["One", "Two"], "the chapters are on the item");
}
