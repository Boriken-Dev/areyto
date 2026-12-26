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

/// Jobs waiting on a job only another node can run are left waiting; only a real cycle fails.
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
    assert_eq!(state_of("i", "enricher:e0"), state::QUEUED);
    for task in ["enricher:e1", "enricher:e2"] {
        assert_eq!(state_of("i", task), state::WAITING, "{task}");
    }
    assert_eq!(state_of("j", "enricher:x"), state::FAILED);
    assert_eq!(state_of("j", "enricher:y"), state::FAILED);
}

fn state_of(store: &dyn Store, id: i64) -> String {
    store.job(id).expect("read").expect("the job").state
}

/// A job queued before the one it requires waits for it all the same, and no claim takes it until that one ends.
#[test]
fn a_job_queued_before_the_one_it_requires_waits_for_it() {
    let mut store = common::store();
    let geo = store
        .put_job(&queued("a", "enricher:geo", &["hash"]))
        .expect("a job");
    assert_eq!(
        state_of(&store, geo),
        state::QUEUED,
        "nothing to wait for yet"
    );
    let hash = store.put_job(&queued("a", "hash", &[])).expect("a job");
    assert_eq!(state_of(&store, geo), state::WAITING);
    assert_eq!(state_of(&store, hash), state::QUEUED);
    let claimed = store.claim(&node("n"), LEASE, 10, false).expect("a claim");
    assert_eq!(claimed.iter().map(|j| j.id).collect::<Vec<_>>(), [hash]);
    assert!(
        store
            .finish(&done(claimed[0].clone()), "n")
            .expect("a finish")
    );
    assert_eq!(
        state_of(&store, geo),
        state::QUEUED,
        "released as hash ended"
    );
    let claimed = store.claim(&node("n"), LEASE, 10, false).expect("a claim");
    assert_eq!(claimed.iter().map(|j| j.id).collect::<Vec<_>>(), [geo]);
}

/// However the job it waits for ends (done, failed, blocked), a waiting job is queued once it waits for nothing more;
/// a job put back in the queue releases nothing.
#[test]
fn a_waiting_job_is_released_once_what_it_requires_ends_however_it_ends() {
    let mut store = common::store();
    let geo = store
        .put_job(&queued("a", "enricher:geo", &["hash", "enricher:faces"]))
        .expect("a job");
    store.put_job(&queued("a", "hash", &[])).expect("a job");
    let faces = store
        .put_job(&queued("a", "enricher:faces", &[]))
        .expect("a job");
    let mut claimed = store.claim(&node("n"), LEASE, 10, false).expect("a claim");
    claimed.sort_by_key(|j| j.id);
    assert_eq!(claimed.len(), 2, "{claimed:?}");
    let (hash_job, faces_job) = (claimed[0].clone(), claimed[1].clone());
    let mut failed = hash_job.clone();
    failed.state = state::FAILED.to_string();
    assert!(store.finish(&failed, "n").expect("a finish"));
    assert_eq!(state_of(&store, geo), state::WAITING, "faces still runs");
    let mut again = faces_job.clone();
    again.state = state::QUEUED.to_string();
    assert!(store.finish(&again, "n").expect("put back"));
    let back = store.job(faces).expect("read").expect("the job");
    assert_eq!(
        (back.state.as_str(), back.node.as_deref(), back.lease_until),
        (state::QUEUED, None, None),
        "let go"
    );
    assert_eq!(
        state_of(&store, geo),
        state::WAITING,
        "a job queued again releases nothing"
    );
    let mut blocked = back;
    blocked.state = state::BLOCKED.to_string();
    store.put_job(&blocked).expect("blocked");
    assert_eq!(
        state_of(&store, geo),
        state::QUEUED,
        "released as faces was blocked"
    );
}

/// An ended job keeps the node that ran it; a claim that lapsed and that nobody took still renews and finishes, and
/// a job no longer running renews no more.
#[test]
fn a_lapsed_claim_nobody_took_still_finishes_and_an_ended_job_keeps_its_node() {
    let mut store = common::store();
    let id = store.put_job(&queued("a", "hash", &[])).expect("a job");
    let short = Duration::from_millis(200);
    let job = store
        .claim(&node("n"), short, 1, false)
        .expect("a claim")
        .pop()
        .expect("the job");
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        store.renew(id, "n", short).expect("a renewal"),
        "nobody took it"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert!(store.finish(&done(job), "n").expect("a finish"));
    let ended = store.job(id).expect("read").expect("the job");
    assert_eq!(
        (
            ended.state.as_str(),
            ended.node.as_deref(),
            ended.lease_until
        ),
        (state::DONE, Some("n"), None)
    );
    assert!(
        !store.renew(id, "n", LEASE).expect("a renewal"),
        "no longer running"
    );
    assert!(
        store
            .claim(&node("m"), LEASE, 1, false)
            .expect("a claim")
            .is_empty(),
        "an ended job is no claim's"
    );
}

/// A claim reads every lane present, however many: a node that may take only the last of 70 lanes still finds it.
#[test]
fn a_claim_finds_its_lane_past_the_first_it_asks_for() {
    use areyto_core::nodes::Needs;

    let mut store = common::store();
    for n in 0..70 {
        let mut job = queued(&format!("i{n}"), "hash", &[]);
        job.needs = Needs {
            source: Some(if n == 69 {
                "z".to_string()
            } else {
                format!("a{n:02}")
            }),
            ..Needs::default()
        };
        store.put_job(&job).expect("a job");
    }
    let mut reader = node("n");
    reader.sources = vec!["z".to_string()];
    let claimed = store.claim(&reader, LEASE, 10, false).expect("a claim");
    assert_eq!(
        claimed.iter().map(|j| j.item.as_str()).collect::<Vec<_>>(),
        ["i69"]
    );
}

/// A job waiting out its time is claimed once the database's clock passes it, and not before.
#[test]
fn a_job_is_not_claimed_before_its_time() {
    let mut store = common::store();
    let mut later = queued("a", "hash", &[]);
    later.not_before = Some(areyto_core::nodes::now_ms() + 600_000);
    store.put_job(&later).expect("a job");
    let mut now = queued("b", "hash", &[]);
    now.not_before = Some(areyto_core::nodes::now_ms() - 1_000);
    store.put_job(&now).expect("a job");
    let claimed = store.claim(&node("n"), LEASE, 10, false).expect("a claim");
    assert_eq!(
        claimed.iter().map(|j| j.item.as_str()).collect::<Vec<_>>(),
        ["b"]
    );
}

/// Blocking reads by what jobs need: only the jobs of a need no node meets are blocked, waiting ones included, and
/// blocking one releases those waiting for it.
#[test]
fn only_the_jobs_of_a_need_no_node_meets_are_blocked() {
    use areyto_core::jobs::Scheduler;
    use areyto_core::nodes::Needs;
    use areyto_core::profile::ComputeProfile;
    use areyto_core::registry::Providers;

    let mut store = common::store();
    let tape = |job: &mut Job| {
        job.needs = Needs {
            devices: vec!["tape".to_string()],
            ..Needs::default()
        };
    };
    let mut first = queued("i", "enricher:t0", &[]);
    tape(&mut first);
    let mut second = queued("i", "enricher:t1", &["enricher:t0"]);
    tape(&mut second);
    let after = queued("i", "enricher:x", &["enricher:t1"]);
    let ids: Vec<i64> = [first, second, after]
        .iter()
        .map(|j| store.put_job(j).expect("put"))
        .collect();
    assert_eq!(state_of(&store, ids[1]), state::WAITING);
    let report = Scheduler::new(ComputeProfile::default())
        .run(&mut store, &Providers::default(), false)
        .expect("ran");
    assert_eq!(report.blocked, 2, "{report:?}");
    assert_eq!(state_of(&store, ids[0]), state::BLOCKED);
    assert_eq!(
        state_of(&store, ids[1]),
        state::BLOCKED,
        "waiting, and blocked"
    );
    // x needed nothing: released once t1 was blocked, it ran and failed, as its enricher is not loaded.
    assert_eq!(state_of(&store, ids[2]), state::FAILED);
}
