//! Claims: two nodes on one catalog never run a job twice; a claim that lapses returns its job;
//! an enricher's `requires` holds across nodes.

mod common;

use alloc::collections::BTreeSet;
use core::time::Duration;

use areyto_core::Store;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::Node;

extern crate alloc;

const LEASE: Duration = Duration::from_secs(60);

fn node(id: &str) -> Node {
    Node {
        id: id.to_string(),
        ..Node::default()
    }
}

fn queued(item: &str, task: &str, requires: &[&str]) -> Job {
    Job {
        item: item.to_string(),
        task: task.to_string(),
        state: state::QUEUED.to_string(),
        priority: priority::INGEST,
        requires: requires.iter().map(|t| (*t).to_string()).collect(),
        ..Job::default()
    }
}

fn done(mut job: Job) -> Job {
    job.state = state::DONE.to_string();
    job
}

#[test]
fn two_nodes_never_run_one_job_twice() {
    let db = common::TempDb::new("claims-twice");
    let mut store = db.open();
    for n in 0..50 {
        store
            .put_job(&queued(&format!("item-{n}"), "hash", &[]))
            .expect("a job");
    }
    let run = |id: &'static str| {
        let mut store = db.open();
        let me = node(id);
        let mut ran = Vec::new();
        loop {
            let claimed = store.claim(&me, LEASE, 3, false).expect("a claim");
            if claimed.is_empty() {
                return ran;
            }
            for job in claimed {
                assert_eq!(job.attempts, 1, "{job:?}");
                ran.push(job.id);
                assert!(store.finish(&done(job), id).expect("a finish"));
            }
        }
    };
    let (one, two) = std::thread::scope(|scope| {
        let one = scope.spawn(|| run("one"));
        let two = scope.spawn(|| run("two"));
        (one.join().expect("one"), two.join().expect("two"))
    });
    let all: BTreeSet<i64> = one.iter().chain(&two).copied().collect();
    assert_eq!(all.len(), 50, "each job once: {one:?} {two:?}");
    assert_eq!(one.len() + two.len(), 50, "never twice: {one:?} {two:?}");
    let jobs = store.jobs(None).expect("the jobs");
    assert!(jobs.iter().all(|j| j.state == state::DONE), "{jobs:?}");
}

#[test]
fn a_claim_that_lapses_returns_its_job_and_the_late_finish_is_refused() {
    let mut store = common::store();
    let id = store.put_job(&queued("a", "hash", &[])).expect("a job");
    // Long enough that the second claim, under a loaded test run, still meets the first one's claim held.
    let short = Duration::from_secs(1);
    let gone = store
        .claim(&node("gone"), short, 1, false)
        .expect("a claim");
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].attempts, 1);
    assert!(
        store
            .claim(&node("other"), short, 1, false)
            .expect("a claim")
            .is_empty()
    );
    std::thread::sleep(Duration::from_millis(1_500));
    let back = store.jobs(Some(state::RUNNING)).expect("the jobs");
    assert_eq!(back.len(), 1, "a lapsed claim stays until someone claims");
    let again = store
        .claim(&node("other"), LEASE, 1, false)
        .expect("a claim");
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, id);
    assert_eq!(again[0].node.as_deref(), Some("other"));
    assert_eq!(again[0].attempts, 2, "the lapsed run counted");
    assert!(
        !store
            .finish(&done(gone[0].clone()), "gone")
            .expect("a finish")
    );
    assert!(!store.renew(id, "gone", LEASE).expect("a renewal"));
    assert!(store.renew(id, "other", LEASE).expect("a renewal"));
    assert!(
        store
            .finish(&done(again[0].clone()), "other")
            .expect("a finish")
    );
    let job = &store.jobs(None).expect("the jobs")[0];
    assert_eq!(job.state, state::DONE);
    assert_eq!(job.lease_until, None);
}

#[test]
fn a_renewed_claim_does_not_lapse() {
    let mut store = common::store();
    let id = store.put_job(&queued("a", "hash", &[])).expect("a job");
    let short = Duration::from_millis(300);
    assert_eq!(
        store
            .claim(&node("kept"), short, 1, false)
            .expect("a claim")
            .len(),
        1
    );
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(100));
        assert!(store.renew(id, "kept", short).expect("a renewal"));
    }
    assert!(
        store
            .claim(&node("other"), short, 1, false)
            .expect("a claim")
            .is_empty()
    );
}

#[test]
fn requires_order_holds_across_nodes() {
    let db = common::TempDb::new("claims-requires");
    let mut first = db.open();
    let mut second = db.open();
    first
        .put_job(&queued("a", "enricher:geo", &["hash"]))
        .expect("a job");
    first.put_job(&queued("a", "hash", &[])).expect("a job");
    first
        .put_job(&queued("b", "enricher:geo", &["hash"]))
        .expect("a job");
    let one = first
        .claim(&node("one"), LEASE, 10, false)
        .expect("a claim");
    let tasks: Vec<(&str, &str)> = one
        .iter()
        .map(|j| (j.item.as_str(), j.task.as_str()))
        .collect();
    assert_eq!(
        tasks,
        [("a", "hash"), ("b", "enricher:geo")],
        "b needs no hash of its own"
    );
    assert!(
        second
            .claim(&node("two"), LEASE, 10, false)
            .expect("a claim")
            .is_empty(),
        "a's geo waits for a's hash"
    );
    for job in one {
        assert!(first.finish(&done(job), "one").expect("a finish"));
    }
    let two = second
        .claim(&node("two"), LEASE, 10, false)
        .expect("a claim");
    assert_eq!(two.len(), 1);
    assert_eq!(
        (two[0].item.as_str(), two[0].task.as_str()),
        ("a", "enricher:geo")
    );
}

#[test]
fn idle_jobs_are_claimed_only_when_idle() {
    let mut store = common::store();
    let mut job = queued("a", "enricher:labels", &[]);
    job.priority = priority::IDLE;
    store.put_job(&job).expect("a job");
    assert!(
        store
            .claim(&node("n"), LEASE, 10, false)
            .expect("a claim")
            .is_empty()
    );
    assert_eq!(
        store
            .claim(&node("n"), LEASE, 10, true)
            .expect("a claim")
            .len(),
        1
    );
}

/// Two schedulers, each a node with its own connection to one catalog, hash every item once between them.
#[test]
fn two_schedulers_share_the_queue() {
    use areyto_core::jobs::Scheduler;
    use areyto_core::profile::ComputeProfile;
    use common::index::*;

    let db = common::TempDb::new("schedulers");
    let files: Vec<(String, String)> = (0..40)
        .map(|i| (format!("f{i}.mock"), format!("bytes {i}")))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let src = source(&refs);
    let providers = providers(&src);
    let mut s = db.open();
    let report = run_scan(&mut s, &providers, &library());
    let first = Scheduler::new(ComputeProfile::default());
    assert_eq!(
        first
            .queue_new(&mut s, &providers, &report.new)
            .expect("queued"),
        40
    );
    drop(s);
    let done: usize = std::thread::scope(|scope| {
        let runs: Vec<_> = ["a", "b"]
            .map(|id| {
                let (db, providers) = (&db, &providers);
                scope.spawn(move || {
                    let mut scheduler = Scheduler::new(ComputeProfile::default());
                    scheduler.node.id = id.to_string();
                    let mut store = db.open();
                    scheduler
                        .run(&mut store, providers, false)
                        .expect("ran")
                        .done
                })
            })
            .into_iter()
            .collect();
        runs.into_iter().map(|r| r.join().expect("a thread")).sum()
    });
    assert_eq!(done, 40);
    let s = db.open();
    let jobs = s.jobs(Some(state::DONE)).expect("jobs");
    assert_eq!(jobs.len(), 40);
    assert!(jobs.iter().all(|j| j.attempts == 1), "{jobs:?}");
    let nodes: BTreeSet<String> = jobs.iter().filter_map(|j| j.node.clone()).collect();
    assert!(nodes.iter().all(|n| n == "a" || n == "b"), "{nodes:?}");
    assert!(s.jobs(Some(state::QUEUED)).expect("jobs").is_empty());
}

/// A job left `running` with no claim (a process that ran it before claims existed, and stopped) is queued again.
#[test]
fn a_running_job_with_no_claim_is_claimed_again() {
    let mut store = common::store();
    let mut orphan = queued("i", "hash", &[]);
    orphan.state = state::RUNNING.to_string();
    store.put_job(&orphan).expect("put");
    let claimed = store.claim(&node("a"), LEASE, 10, false).expect("claim");
    assert_eq!(claimed.len(), 1, "{claimed:?}");
    assert_eq!(claimed[0].node.as_deref(), Some("a"));
}

/// Jobs waiting on a job only another node can run are left queued; only a real cycle fails.
#[test]
fn only_a_cycle_of_requires_fails() {
    use areyto_core::jobs::Scheduler;
    use areyto_core::nodes::Needs;
    use areyto_core::profile::{ComputeProfile, DeviceLimit};
    use areyto_core::registry::Providers;

    let mut store = common::store();
    let mut gpu = node("b");
    gpu.devices = vec![DeviceLimit {
        device: "gpu".to_string(),
        concurrency: 1,
    }];
    store.put_node(&gpu).expect("node");
    let mut first = queued("i", "enricher:e0", &[]);
    first.needs = Needs {
        devices: vec!["gpu".to_string()],
        ..Needs::default()
    };
    for job in [
        first,
        queued("i", "enricher:e1", &["enricher:e0"]),
        queued("i", "enricher:e2", &["enricher:e1"]),
        queued("j", "enricher:x", &["enricher:y"]),
        queued("j", "enricher:y", &["enricher:x"]),
    ] {
        store.put_job(&job).expect("put");
    }
    let report = Scheduler::new(ComputeProfile::default())
        .run(&mut store, &Providers::default(), false)
        .expect("ran");
    assert_eq!(report.failed, 2, "{report:?}");
    let state_of = |item: &str, task: &str| {
        store
            .jobs(None)
            .expect("jobs")
            .into_iter()
            .find(|j| j.item == item && j.task == task)
            .map(|j| j.state)
            .expect("the job")
    };
    for task in ["enricher:e0", "enricher:e1", "enricher:e2"] {
        assert_eq!(state_of("i", task), state::QUEUED, "{task}");
    }
    assert_eq!(state_of("j", "enricher:x"), state::FAILED);
    assert_eq!(state_of("j", "enricher:y"), state::FAILED);
}
