//! Nodes and needs: a job is claimed only by a node that has what it needs.

mod common;

use core::time::Duration;

use areyto_core::Store;
use areyto_core::jobs::{Job, priority, state};
use areyto_core::nodes::{Interface, Needs, Node};
use areyto_core::profile::DeviceLimit;

const LEASE: Duration = Duration::from_secs(60);

fn node(id: &str, devices: &[&str], interfaces: &[&str]) -> Node {
    Node {
        id: id.to_string(),
        devices: devices
            .iter()
            .map(|d| DeviceLimit {
                device: (*d).to_string(),
                concurrency: 1,
            })
            .collect(),
        interfaces: interfaces
            .iter()
            .map(|i| Interface {
                name: (*i).to_string(),
                networks: Vec::new(),
            })
            .collect(),
        ..Node::default()
    }
}

fn queue(store: &mut dyn Store, item: &str, task: &str, needs: Needs) -> i64 {
    store
        .put_job(&Job {
            item: item.to_string(),
            task: task.to_string(),
            state: state::QUEUED.to_string(),
            priority: priority::INGEST,
            needs,
            ..Job::default()
        })
        .expect("a job")
}

#[test]
fn a_job_needing_a_gpu_is_never_claimed_by_a_cpu_node() {
    let mut store = common::store();
    let needs = Needs {
        devices: vec!["gpu".to_string()],
        ..Needs::default()
    };
    let id = queue(&mut store, "a", "enricher:faces", needs);
    let cpu = node("cpu-only", &["cpu"], &[]);
    assert!(
        store
            .claim(&cpu, LEASE, 10, false)
            .expect("a claim")
            .is_empty()
    );
    let gpu = node("with-gpu", &["cpu", "gpu:0"], &[]);
    let claimed = store.claim(&gpu, LEASE, 10, false).expect("a claim");
    assert_eq!(claimed.iter().map(|j| j.id).collect::<Vec<_>>(), [id]);
    assert_eq!(claimed[0].node.as_deref(), Some("with-gpu"));
    assert_eq!(claimed[0].state, state::RUNNING);
}

#[test]
fn a_replay_job_is_claimed_only_by_the_node_with_its_interface() {
    let mut store = common::store();
    let needs = Needs {
        interface: Some("eth1".to_string()),
        ..Needs::default()
    };
    let id = queue(&mut store, "capture", "play:replay", needs);
    let elsewhere = node("elsewhere", &["cpu"], &["eth0"]);
    assert!(
        store
            .claim(&elsewhere, LEASE, 10, false)
            .expect("a claim")
            .is_empty()
    );
    let wired = node("wired", &["cpu"], &["eth0", "eth1"]);
    let claimed = store.claim(&wired, LEASE, 10, false).expect("a claim");
    assert_eq!(claimed.iter().map(|j| j.id).collect::<Vec<_>>(), [id]);
}

#[test]
fn needs_are_met_field_by_field() {
    let mut node = node("n", &["cpu", "npu:1"], &["eth0"]);
    node.sources = vec!["disk".to_string()];
    node.networks = vec!["lab".to_string()];
    node.interfaces[0].networks = vec!["dmz".to_string()];
    node.converters = vec!["ffmpeg".to_string()];
    let meets = |needs: Needs| node.meets(&needs);
    assert!(meets(Needs::default()));
    assert!(meets(Needs {
        devices: vec!["gpu".to_string(), "npu".to_string()],
        ..Needs::default()
    }));
    assert!(meets(Needs {
        devices: vec!["npu:1".to_string()],
        ..Needs::default()
    }));
    assert!(!meets(Needs {
        devices: vec!["npu:0".to_string()],
        ..Needs::default()
    }));
    assert!(meets(Needs {
        source: Some("disk".to_string()),
        ..Needs::default()
    }));
    assert!(!meets(Needs {
        source: Some("s3".to_string()),
        ..Needs::default()
    }));
    assert!(meets(Needs {
        network: Some("dmz".to_string()),
        ..Needs::default()
    }));
    assert!(meets(Needs {
        network: Some("lab".to_string()),
        ..Needs::default()
    }));
    assert!(!meets(Needs {
        network: Some("wan".to_string()),
        ..Needs::default()
    }));
    assert!(meets(Needs {
        converter: Some("ffmpeg".to_string()),
        ..Needs::default()
    }));
    assert!(!meets(Needs {
        converter: Some("pandoc".to_string()),
        ..Needs::default()
    }));
}

#[test]
fn nodes_are_recorded_with_when_they_were_seen() {
    let mut store = common::store();
    store.put_node(&node("b", &["cpu"], &[])).expect("a node");
    store
        .put_node(&node("a", &["gpu"], &["eth1"]))
        .expect("a node");
    store
        .put_node(&node("b", &["cpu", "gpu"], &[]))
        .expect("again");
    let nodes = store.nodes().expect("the nodes");
    assert_eq!(
        nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(nodes[1].devices.len(), 2, "the last record wins");
    assert!(nodes.iter().all(|n| n.seen.is_some_and(|s| s > 0)));
}
