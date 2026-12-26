//! What one claim costs over a long queue: 50,000 queued jobs in 11 lanes, the first half needing what the claiming
//! node lacks, a claim timed with the whole queue there, half its own lane drained, and nearly all of it drained.
//!
//! Ignored, being long: `cargo test -p areyto-core --test queue_scale -- --ignored --nocapture`, with
//! `AREYTO_TEST_POSTGRES_URL` naming a server for PostgreSQL.

mod common;

use core::time::Duration;
use std::time::Instant;

use areyto_core::Store;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::{Needs, Node};

const LEASE: Duration = Duration::from_secs(600);

/// Jobs in all; the first half need a source the node does not read.
const JOBS: usize = 50_000;

/// Lanes: five the node may not take, six it may.
const FOREIGN: usize = 5;
const OWN: usize = 6;

/// Claims timed at each point; the median is reported.
const TIMED: usize = 7;

/// What a claim takes: a scheduler's few rounds of work.
const LIMIT: usize = 4;

fn job(n: usize) -> Job {
    let lane = if n < JOBS / 2 {
        n % FOREIGN
    } else {
        FOREIGN + n % OWN
    };
    Job {
        item: format!("item-{n}"),
        task: "hash".to_string(),
        state: state::QUEUED.to_string(),
        priority: priority::INGEST,
        needs: Needs {
            source: Some(format!("source-{lane}")),
            ..Needs::default()
        },
        ..Job::default()
    }
}

/// Claims and finishes until `left` of the node's own jobs are queued.
fn drain(store: &mut dyn Store, node: &Node, left: usize, own: &mut usize) {
    while *own > left {
        let batch = (*own - left).min(500);
        for mut job in store.claim(node, LEASE, batch, false).expect("a claim") {
            job.state = state::DONE.to_string();
            assert!(store.finish(&job, &node.id).expect("a finish"));
            *own -= 1;
        }
    }
}

/// The median time of [`TIMED`] claims of [`LIMIT`], each finished after it is timed.
fn timed(store: &mut dyn Store, node: &Node, own: &mut usize) -> Duration {
    let mut times = Vec::new();
    for _ in 0..TIMED {
        let started = Instant::now();
        let claimed = store.claim(node, LEASE, LIMIT, false).expect("a claim");
        times.push(started.elapsed());
        assert_eq!(claimed.len(), LIMIT);
        for mut job in claimed {
            job.state = state::DONE.to_string();
            assert!(store.finish(&job, &node.id).expect("a finish"));
            *own -= 1;
        }
    }
    times.sort();
    times[TIMED / 2]
}

#[test]
#[ignore = "long: 50,000 jobs queued and half of them run; run it with --ignored --nocapture"]
fn one_claim_over_a_long_queue_whose_front_the_node_may_not_take() {
    let mut store = common::store();
    let started = Instant::now();
    for n in 0..JOBS {
        store.put_job(&job(n)).expect("a job");
    }
    eprintln!("queued {JOBS} in {:?}", started.elapsed());
    let node = Node {
        id: "n".to_string(),
        sources: (FOREIGN..FOREIGN + OWN)
            .map(|lane| format!("source-{lane}"))
            .collect(),
        ..Node::default()
    };
    let backend = if common::postgres_url().is_some() {
        "PostgreSQL"
    } else {
        "SQLite"
    };
    let mut own = JOBS / 2;
    let start = timed(&mut store, &node, &mut own);
    drain(&mut store, &node, JOBS / 4, &mut own);
    let middle = timed(&mut store, &node, &mut own);
    drain(&mut store, &node, 100, &mut own);
    let end = timed(&mut store, &node, &mut own);
    eprintln!(
        "{backend}: one claim of {LIMIT}, median of {TIMED}: start {start:?}, middle {middle:?}, near the end {end:?}"
    );
}
