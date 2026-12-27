//! Workers: nodes with no catalog, claiming a server's jobs over its API and sending back what they found.
//!
//! The enrichers here are linked into the test (`words-npu` needs an NPU, `words-gpu` a GPU); the server's own node
//! has only the CPU, so every job of theirs runs on a worker or nowhere.

extern crate alloc;

mod support;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::enricher::{
    EnrichInput, Enricher, EnricherInfo, Enrichment, Job as EnrichJob,
};
use areyto_api::names;
use areyto_api::testing::mocks::MockEnricher;
use areyto_core::Store as _;
use areyto_core::jobs::{Job, state};
use areyto_core::nodes::Node as NodeRecord;
use areyto_core::profile::{ComputeProfile, DeviceLimit};
use areyto_server::config::NodeSource;
use areyto_server::plugins::PluginHost;
use areyto_server::worker::{self, Worker};
use support::Lab;

const NPU: &str = "enricher:words-npu";
const GPU: &str = "enricher:words-gpu";

/// How often each enricher ran on each item, across every test of this file.
static RUNS: Mutex<BTreeMap<(String, String), usize>> = Mutex::new(BTreeMap::new());

fn info(id: &str, device: &str) -> Result<EnricherInfo, ProviderError> {
    let mut info = MockEnricher.describe()?;
    info.id = id.to_string();
    info.compute = vec![device.to_string()];
    Ok(info)
}

fn words(
    id: &str,
    job: EnrichJob,
    input: &mut dyn EnrichInput,
) -> Result<Enrichment, ProviderError> {
    *RUNS
        .lock()
        .expect("runs")
        .entry((id.to_string(), job.item.id.clone()))
        .or_default() += 1;
    MockEnricher.enrich(job, input)
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(Enricher, crate = ::areyto_api::guatiao, id = "test_words_npu", name = "Words on an NPU")]
struct NpuWords;

impl Enricher for NpuWords {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        info("words-npu", names::compute::NPU)
    }
    fn enrich(
        &self,
        job: EnrichJob,
        input: &mut dyn EnrichInput,
    ) -> Result<Enrichment, ProviderError> {
        words("words-npu", job, input)
    }
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(Enricher, crate = ::areyto_api::guatiao, id = "test_words_gpu", name = "Words on a GPU")]
struct GpuWords;

impl Enricher for GpuWords {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        info("words-gpu", names::compute::GPU)
    }
    fn enrich(
        &self,
        job: EnrichJob,
        input: &mut dyn EnrichInput,
    ) -> Result<Enrichment, ProviderError> {
        words("words-gpu", job, input)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-worker-tests",
    version = "0.0.0",
    providers = [NpuWords, GpuWords]
);

fn link(host: &mut PluginHost) {
    host.register_local("worker-tests", library)
        .expect("linked");
}

/// A lab whose library holds `count` captures named `<name>-<n>.pcap`, unscanned.
fn lab(name: &str, count: usize) -> Lab {
    let lab = Lab::linking(name, link);
    let capture = support::capture(false);
    let names: Vec<String> = (0..count).map(|n| format!("{name}-{n:02}.pcap")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), capture.as_slice()))
        .collect();
    lab.library(&files);
    lab
}

/// A worker for `lab` as node `id`, with one of each of `devices`, reading the library's folder itself when `direct`.
fn worker(lab: &Lab, key: &str, id: &str, devices: &[&str], direct: bool) -> Worker {
    let mut host = PluginHost::scan(core::slice::from_ref(&lab.plugins.0));
    link(&mut host);
    let sources = if direct {
        let root = lab.media.0.to_string_lossy().into_owned();
        vec![NodeSource {
            id: "lab".to_string(),
            provider: "areyto_source_fs".to_string(),
            settings: areyto_server::api::from_json(&serde_json::json!({ "root": root }))
                .expect("settings"),
        }]
    } else {
        Vec::new()
    };
    let (providers, _) = worker::providers(&host, &sources);
    let devices: Vec<DeviceLimit> = devices
        .iter()
        .map(|d| DeviceLimit {
            device: (*d).to_string(),
            concurrency: 1,
        })
        .collect();
    let node = NodeRecord {
        id: id.to_string(),
        devices: devices.clone(),
        sources: sources.iter().map(|s| s.id.clone()).collect(),
        ..NodeRecord::default()
    };
    let profile = ComputeProfile {
        devices,
        ..ComputeProfile::default()
    };
    Worker::new(
        &lab.server.url(),
        key.to_string(),
        node,
        Duration::from_secs(2),
        profile,
        Arc::new(providers),
    )
    .expect("a worker")
}

fn jobs(lab: &Lab, task: &str) -> Vec<Job> {
    lab.node
        .store()
        .jobs(None)
        .expect("jobs")
        .into_iter()
        .filter(|j| j.task == task)
        .collect()
}

/// Runs `workers` until every job of `task` is done or failed; fails after 60 s.
fn work_until_done(lab: &Lab, workers: &[&Worker], task: &str) {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for worker in workers {
            let stop = &stop;
            scope.spawn(move || {
                worker
                    .run_until(stop, Duration::from_millis(20))
                    .expect("the worker ran");
            });
        }
        // Set however this ends, a failed assertion included, so the workers stop and the scope ends.
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _stop = Stop(&stop);
        let started = Instant::now();
        loop {
            let open = jobs(lab, task)
                .iter()
                .filter(|j| j.state == state::QUEUED || j.state == state::RUNNING)
                .count();
            if open == 0 {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "{open} jobs of {task} are still open: {:?}",
                jobs(lab, task)
                    .iter()
                    .map(|j| (
                        j.state.clone(),
                        j.node.clone(),
                        j.attempts,
                        j.reason.clone()
                    ))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

fn runs(id: &str, prefix: &str) -> Vec<usize> {
    RUNS.lock()
        .expect("runs")
        .iter()
        .filter(|((enricher, item), _)| enricher == id && item.contains(prefix))
        .map(|(_, n)| *n)
        .collect()
}

#[test]
fn two_workers_run_twenty_jobs_each_once() {
    let lab = lab("twenty", 20);
    let a = worker(&lab, &lab.admin, "w-a", &["npu"], true);
    let b = worker(&lab, &lab.admin, "w-b", &["npu"], false);
    a.check_in().expect("a checks in");
    b.check_in().expect("b checks in");
    lab.scan();
    work_until_done(&lab, &[&a, &b], NPU);
    let done = jobs(&lab, NPU);
    assert_eq!(done.len(), 20, "{done:?}");
    for job in &done {
        assert_eq!(job.state, state::DONE, "{job:?}");
        assert_eq!(job.attempts, 1, "{job:?}");
        assert!(
            matches!(job.node.as_deref(), Some("w-a" | "w-b")),
            "{job:?}"
        );
    }
    assert_eq!(runs("words-npu", "twenty-"), vec![1; 20]);
}

#[test]
fn a_worker_without_the_source_reads_through_the_stream() {
    let lab = lab("streamed", 3);
    let remote = worker(&lab, &lab.admin, "w-remote", &["npu"], false);
    remote.check_in().expect("checks in");
    lab.scan();
    work_until_done(&lab, &[&remote], NPU);
    let done = jobs(&lab, NPU);
    assert_eq!(done.len(), 3);
    assert!(done.iter().all(|j| j.state == state::DONE), "{done:?}");
    // The layer it sent back is the catalog's: the words of the bytes it read.
    let item = lab
        .node
        .store()
        .item(&done[0].item)
        .expect("read")
        .expect("the item");
    let shown = lab
        .get(&format!("/api/v1/items/{}", support::item_ref(&item.id)))
        .json();
    assert!(
        shown["values"]
            .as_array()
            .expect("values")
            .iter()
            .any(|v| v["source"] == "enricher:words-npu" && v["value"] == "get"),
        "{shown}"
    );
}

#[test]
fn a_worker_without_a_gpu_never_gets_the_gpu_jobs() {
    let lab = lab("gpu", 4);
    let npu = worker(&lab, &lab.admin, "w-npu", &["npu"], true);
    let gpu = worker(&lab, &lab.admin, "w-gpu", &["gpu"], true);
    npu.check_in().expect("checks in");
    gpu.check_in().expect("checks in");
    lab.scan();
    work_until_done(&lab, &[&npu], NPU);
    let waiting = jobs(&lab, GPU);
    assert_eq!(waiting.len(), 4);
    assert!(
        waiting
            .iter()
            .all(|j| j.state == state::QUEUED && j.node.is_none()),
        "{waiting:?}"
    );
    work_until_done(&lab, &[&gpu], GPU);
    assert!(
        jobs(&lab, GPU)
            .iter()
            .all(|j| j.state == state::DONE && j.node.as_deref() == Some("w-gpu"))
    );
    assert!(
        jobs(&lab, NPU)
            .iter()
            .all(|j| j.node.as_deref() == Some("w-npu"))
    );
}

#[test]
fn a_job_whose_worker_stops_runs_again_on_another() {
    let lab = lab("stopped", 2);
    let gone = worker(&lab, &lab.admin, "w-gone", &["npu"], true);
    let live = worker(&lab, &lab.admin, "w-live", &["npu"], true);
    gone.check_in().expect("checks in");
    live.check_in().expect("checks in");
    lab.scan();
    // `w-gone` claims one job for a second and is never heard from again.
    let claimed = lab.post(
        "/api/v1/nodes/w-gone/claim",
        &serde_json::json!({ "limit": 1, "lease_s": 1 }),
    );
    assert_eq!(claimed.status, 200, "{}", claimed.text());
    let id = claimed.json()["jobs"][0]["work"]["job"]["id"]
        .as_i64()
        .expect("a job");
    std::thread::sleep(Duration::from_millis(1100));
    work_until_done(&lab, &[&live], NPU);
    let rerun = jobs(&lab, NPU)
        .into_iter()
        .find(|j| j.id == id)
        .expect("the job");
    assert_eq!(rerun.state, state::DONE);
    assert_eq!(rerun.node.as_deref(), Some("w-live"));
    assert_eq!(rerun.attempts, 2);
    // Its late answer is refused: the job's next holder's stands.
    let late = lab.post(
        &format!("/api/v1/jobs/{id}/fail"),
        &serde_json::json!({ "node": "w-gone", "reason": "late" }),
    );
    assert_eq!(late.status, 409, "{}", late.text());
    let kept = jobs(&lab, NPU)
        .into_iter()
        .find(|j| j.id == id)
        .expect("the job");
    assert_eq!(kept.state, state::DONE);
}

#[test]
fn a_key_without_node_work_is_refused() {
    let lab = lab("refused", 1);
    let key = lab.node.access.add_key("viewer", &[]).expect("a key");
    let outsider = worker(&lab, &key, "w-outsider", &["npu"], false);
    match outsider.check_in() {
        Err(areyto_server::worker::WorkerError::Refused { status, .. }) => assert_eq!(status, 403),
        other => panic!("{other:?}"),
    }
    for path in [
        "/api/v1/nodes/w-outsider/claim",
        "/api/v1/jobs/1/renew",
        "/api/v1/jobs/1/result",
        "/api/v1/jobs/1/fail",
    ] {
        let answer = lab.send_as("POST", path, &key, &serde_json::json!({}));
        assert_eq!(answer.status, 403, "{path}: {}", answer.text());
    }
}
