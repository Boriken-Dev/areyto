//! Enrichment jobs: ingest enrichers run once per new item, a new model version queues reruns at idle priority, a
//! device's concurrency holds, the compute profile decides what may send content, and `requires` orders runs.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use core::sync::atomic::Ordering;

use areyto_core::jobs::{Scheduler, priority, state};
use areyto_core::profile::{ComputeProfile, DeviceLimit};
use areyto_core::registry::Providers;
use areyto_core::{SqliteStore, Store};
use common::index::*;
use common::store;

const FILES: [(&str, &str); 4] = [
    ("a.mock", "red fox"),
    ("b.mock", "blue fox"),
    ("c.mock", "cat"),
    ("d.mock", "dog"),
];

fn with(
    enrichers: Vec<TestEnricher>,
    files: &[(&str, &str)],
) -> (SqliteStore, Providers, Vec<String>) {
    let src = source(files);
    let mut providers = providers(&src);
    for enricher in enrichers {
        providers
            .add_enricher(Arc::new(enricher))
            .expect("an enricher");
    }
    let mut s = store();
    let report = run_scan(&mut s, &providers, &library());
    (s, providers, report.new)
}

fn cpu(concurrency: u32) -> ComputeProfile {
    ComputeProfile {
        devices: vec![DeviceLimit {
            device: "cpu".to_string(),
            concurrency,
        }],
        ..ComputeProfile::default()
    }
}

#[test]
fn an_ingest_enricher_runs_once_per_new_item() {
    let enricher = TestEnricher::new("words");
    let seen = enricher.seen.clone();
    let (mut s, providers, new) = with(vec![enricher], &FILES[..2]);
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued");
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued again: no duplicates");
    let report = scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 2, "{report:?}");
    let labels: Vec<String> = s
        .values(&id_of(&s, "a.mock"))
        .expect("values")
        .into_iter()
        .filter(|v| v.facet == "labels")
        .map(|v| v.source)
        .collect();
    assert_eq!(labels, ["enricher:words", "enricher:words"]);

    let again = run_scan(&mut s, &providers, &library());
    scheduler
        .queue_new(&mut s, &providers, &again.new)
        .expect("nothing new");
    scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 2);
}

#[test]
fn a_new_model_version_marks_values_stale_and_queues_idle_reruns() {
    let enricher = TestEnricher::new("words");
    let (seen, version) = (enricher.seen.clone(), enricher.version.clone());
    let (mut s, providers, new) = with(vec![enricher], &FILES[..1]);
    let a = new[0].clone();
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 1);

    *version.lock().expect("the version") = "2".to_string();
    assert_eq!(
        scheduler
            .refresh_models(&mut s, &providers)
            .expect("refreshed"),
        1
    );
    assert_eq!(s.stale(&a).expect("stale"), ["enricher:words"]);
    let queued = s.jobs(Some(state::QUEUED)).expect("jobs");
    let rerun: Vec<i32> = queued
        .iter()
        .filter(|j| j.task == "enricher:words")
        .map(|j| j.priority)
        .collect();
    assert_eq!(rerun, [priority::IDLE]);

    scheduler.run(&mut s, &providers, false).expect("not idle");
    assert_eq!(
        seen.runs.load(Ordering::SeqCst),
        1,
        "an idle job waits for idle time"
    );
    scheduler.run(&mut s, &providers, true).expect("idle");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 2);
    assert!(s.stale(&a).expect("stale").is_empty());
    assert_eq!(
        scheduler
            .refresh_models(&mut s, &providers)
            .expect("refreshed"),
        0
    );
}

fn most_at_once(concurrency: u32) -> usize {
    let mut enricher = TestEnricher::new("slow");
    enricher.rendezvous = 2;
    let seen = enricher.seen.clone();
    let (mut s, providers, new) = with(vec![enricher], &FILES);
    let scheduler = Scheduler::new(cpu(concurrency));
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 4);
    seen.most.load(Ordering::SeqCst)
}

#[test]
fn a_devices_concurrency_holds() {
    assert_eq!(most_at_once(1), 1, "two jobs overlapped on a device of one");
    assert_eq!(most_at_once(2), 2, "a device of two ran one at a time");
}

#[test]
fn an_enricher_that_sends_content_is_held_by_the_default_profile() {
    let mut enricher = TestEnricher::new("remote");
    enricher.sends_content = true;
    let seen = enricher.seen.clone();
    let (mut s, providers, new) = with(vec![enricher], &FILES[..1]);
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(seen.runs.load(Ordering::SeqCst), 0);
    let held: Vec<_> = s
        .jobs(Some(state::BLOCKED))
        .expect("jobs")
        .into_iter()
        .filter(|j| j.task == "enricher:remote")
        .collect();
    assert_eq!(held.len(), 1);
    assert!(
        held[0]
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("send")),
        "{held:?}"
    );
}

#[test]
fn a_required_enricher_runs_first() {
    let order = Arc::new(Seen::default());
    let mut second = TestEnricher::new("second");
    second.requires = vec!["first".to_string()];
    second.seen = order.clone();
    let mut first = TestEnricher::new("first");
    first.seen = order.clone();
    // Registered and queued second first, on one worker: only `requires` puts first ahead.
    let (mut s, providers, new) = with(vec![second, first], &FILES[..1]);
    let scheduler = Scheduler::new(cpu(1));
    scheduler
        .queue_new(&mut s, &providers, &new)
        .expect("queued");
    scheduler.run(&mut s, &providers, false).expect("ran");
    assert_eq!(*order.order.lock().expect("the order"), ["first", "second"]);
}
