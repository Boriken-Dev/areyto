//! An enricher asks for the form it reads and the outputs of the item's content type make it, on this node or for a
//! worker elsewhere.
//!
//! The enrichers here are linked into the test and keep what they read. Those named `far-*` need an NPU, which only a
//! worker here has.

extern crate alloc;

mod support;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::io::Cursor;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Provider, Value};
use areyto_api::kinds::enricher::{
    Applies, EnrichInput, Enricher, EnricherInfo, Enrichment, Job as EnrichJob,
};
use areyto_api::names;
use areyto_api::testing::read_all;
use areyto_core::Store as _;
use areyto_core::jobs::{Job, state};
use areyto_core::nodes::Node as NodeRecord;
use areyto_core::profile::{ComputeProfile, DeviceLimit};
use areyto_server::plugins::PluginHost;
use areyto_server::worker::{self, Worker};
use serde_json::json;
use support::Lab;

const DRAFT: &[u8] = b"LOOM 1\ntitle: Rosepath\nsett: 24\nthreading: 1 2 3 4 1 4 3 2\ntieup: 12 23 34 14\ntreadling: 1 2 3 4 1\n";
const FORMAT: &str = "text/x-loom-draft";
const ROW: &str = "text/x-loom-row";
const CHART: &str = "text/x-loom-chart";
const NOBODYS: &str = "application/x-nothing";
/// The draft's whole drawdown, and the same with its lifted ends drawn as `x`.
const DRAWDOWN: &str = "##..#..#\n.##...##\n..##.##.\n#..###..\n##..#..#\n";
const CROSSED: &str = "xx..x..x\n.xx...xx\n..xx.xx.\nx..xxx..\nxx..x..x\n";

/// What each enricher read of each item, across every test of this file.
static READ: Mutex<BTreeMap<(String, String), Vec<u8>>> = Mutex::new(BTreeMap::new());

/// The options an enricher of `id` asks its form with.
fn options(id: &str) -> Map {
    let mut options = Map::new();
    match id {
        "near-chart" | "far-chart" => {
            options.set("lifted", Value::from("x"));
        }
        "near-picks" | "far-picks" => {
            options.set("output", Value::from("loom-cloth:picks"));
        }
        "near-refused" => {
            options.set("limit.nothing", Value::from(1u64));
        }
        "small-jpeg" | "small-jpeg-too" => {
            options.set("limit.max_edge", Value::from(32u64));
        }
        _ => {}
    }
    options
}

macro_rules! enricher {
    ($name:ident, $provider:literal, $id:literal, $content:literal, $format:expr, $device:expr) => {
        #[derive(Debug, Clone, Default, Provider)]
        #[provider(Enricher, crate = ::areyto_api::guatiao, id = $provider, name = $provider)]
        struct $name;

        impl Enricher for $name {
            fn describe(&self) -> Result<EnricherInfo, ProviderError> {
                Ok(EnricherInfo {
                    id: $id.to_string(),
                    title: $id.to_string(),
                    applies_to: vec![Applies {
                        content_types: vec![$content.to_string()],
                        ..Applies::default()
                    }],
                    input: $format.to_string(),
                    compute: vec![$device.to_string()],
                    when: names::when::INGEST.to_string(),
                    ..EnricherInfo::default()
                })
            }

            fn enrich(
                &self,
                job: EnrichJob,
                input: &mut dyn EnrichInput,
            ) -> Result<Enrichment, ProviderError> {
                let mut form = input.convert($format, options($id))?;
                let bytes = read_all(&mut *form)?;
                READ.lock()
                    .expect("what was read")
                    .insert(($id.to_string(), job.item.id), bytes);
                Ok(Enrichment::default())
            }
        }
    };
}

use names::compute::{CPU, NPU};

enricher!(
    NearChart,
    "test_near_chart",
    "near-chart",
    "loom",
    CHART,
    CPU
);
enricher!(NearPicks, "test_near_picks", "near-picks", "loom", ROW, CPU);
enricher!(
    NearDraft,
    "test_near_draft",
    "near-draft",
    "loom",
    FORMAT,
    CPU
);
enricher!(
    NearMissing,
    "test_near_missing",
    "near-missing",
    "loom",
    NOBODYS,
    CPU
);
enricher!(
    NearRefused,
    "test_near_refused",
    "near-refused",
    "loom",
    CHART,
    CPU
);
enricher!(
    SmallJpeg,
    "test_small_jpeg",
    "small-jpeg",
    "pictures",
    "image/jpeg",
    CPU
);
enricher!(
    SmallJpegToo,
    "test_small_jpeg_too",
    "small-jpeg-too",
    "pictures",
    "image/jpeg",
    CPU
);
enricher!(FarChart, "test_far_chart", "far-chart", "loom", CHART, NPU);
enricher!(FarPicks, "test_far_picks", "far-picks", "loom", ROW, NPU);
enricher!(
    FarMissing,
    "test_far_missing",
    "far-missing",
    "loom",
    NOBODYS,
    NPU
);

areyto_api::guatiao::local_providers!(
    id = "areyto-job-form-tests",
    version = "0.0.0",
    providers = [
        NearChart,
        NearPicks,
        NearDraft,
        NearMissing,
        NearRefused,
        SmallJpeg,
        SmallJpegToo,
        FarChart,
        FarPicks,
        FarMissing
    ]
);

fn link(host: &mut PluginHost) {
    host.register_local("job-form-tests", library)
        .expect("linked");
}

/// A lab holding `files`, unscanned, once the node can say what it makes.
fn lab(name: &str, files: &[(&str, &[u8])]) -> Lab {
    let lab = Lab::linking_the_made_up(name, link);
    lab.wait_for_engines();
    lab.library(files);
    lab
}

/// The only item `q` finds.
fn only(lab: &Lab, q: &str) -> String {
    let ids = lab.ids(q);
    assert_eq!(ids.len(), 1, "{q}: {ids:?}");
    ids[0].clone()
}

/// The job of the enricher `id`, of the only item it has one for.
fn job(lab: &Lab, id: &str) -> Job {
    let task = format!("enricher:{id}");
    let mut jobs: Vec<Job> = lab
        .node
        .store()
        .jobs(None)
        .expect("jobs")
        .into_iter()
        .filter(|j| j.task == task)
        .collect();
    assert_eq!(jobs.len(), 1, "{task}: {jobs:?}");
    jobs.remove(0)
}

fn read(id: &str, item: &str) -> Vec<u8> {
    READ.lock()
        .expect("what was read")
        .get(&(id.to_string(), item.to_string()))
        .cloned()
        .unwrap_or_else(|| panic!("{id} read nothing"))
}

fn text(id: &str, item: &str) -> String {
    String::from_utf8(read(id, item)).expect("text")
}

#[track_caller]
fn done(lab: &Lab, id: &str) {
    let job = job(lab, id);
    assert_eq!(job.state, state::DONE, "{job:?}");
}

#[test]
fn a_job_reads_the_form_it_asks_for() {
    let photo = {
        let pixels = image::RgbImage::from_fn(400, 200, |x, _| image::Rgb([x as u8, 9, 9]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(pixels)
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("a picture");
        out.into_inner()
    };
    let lab = lab(
        "job-forms-read",
        &[("read.loom", DRAFT), ("read.png", &photo)],
    );
    lab.scan();
    let draft = only(&lab, "type:loom");
    // Whole, with an output's own option.
    done(&lab, "near-chart");
    assert_eq!(text("near-chart", &draft), CROSSED);
    // In pieces, as one stream.
    done(&lab, "near-picks");
    assert_eq!(text("near-picks", &draft), DRAWDOWN);
    // The item as it is, asked in its own format.
    done(&lab, "near-draft");
    assert_eq!(read("near-draft", &draft), DRAFT);
    // A photo as a JPEG at a size, to two enrichers.
    let picture = only(&lab, "kind:photo");
    for id in ["small-jpeg", "small-jpeg-too"] {
        done(&lab, id);
        let bytes = read(id, &picture);
        assert_eq!(&bytes[..2], [0xff, 0xd8], "a JPEG");
        let small = image::load_from_memory(&bytes).expect("a picture");
        assert_eq!((small.width(), small.height()), (32, 16));
    }
}

#[test]
fn an_item_without_the_form_waits_for_another_build_and_a_refusal_is_said() {
    let lab = lab("job-forms-none", &[("none.loom", DRAFT)]);
    lab.scan();
    let missing = job(&lab, "near-missing");
    assert_eq!(missing.state, state::BLOCKED, "{missing:?}");
    let why = missing.reason.expect("why");
    assert!(
        why.contains("nothing makes `application/x-nothing` of this item"),
        "{why}"
    );
    let refused = job(&lab, "near-refused");
    assert_eq!(refused.state, state::FAILED, "{refused:?}");
    let why = refused.reason.expect("why");
    assert!(why.contains("unknown limit nothing"), "{why}");
    // The providers built again: it is thought of again, and the failed one is not.
    lab.node.rebuild().expect("rebuilt");
    assert_eq!(job(&lab, "near-missing").state, state::QUEUED);
    assert_eq!(job(&lab, "near-refused").state, state::FAILED);
}

/// A worker for `lab` with an NPU, which reads everything from the node.
fn far(lab: &Lab, id: &str) -> Worker {
    let mut host = PluginHost::scan(core::slice::from_ref(&lab.plugins.0));
    link(&mut host);
    let (providers, _) = worker::providers(&host, &[]);
    let devices = vec![DeviceLimit {
        device: NPU.to_string(),
        concurrency: 1,
    }];
    let node = NodeRecord {
        id: id.to_string(),
        devices: devices.clone(),
        ..NodeRecord::default()
    };
    let profile = ComputeProfile {
        devices,
        ..ComputeProfile::default()
    };
    Worker::new(
        &lab.server.url(),
        lab.admin.clone(),
        node,
        Duration::from_secs(2),
        profile,
        Arc::new(providers),
    )
    .expect("a worker")
}

#[test]
fn a_worker_elsewhere_asks_the_node_for_the_form() {
    let lab = lab("job-forms-far", &[("far.loom", DRAFT)]);
    let worker = far(&lab, "w-far");
    worker.check_in().expect("checks in");
    // Its jobs are queued only for a node that has checked in with the device.
    lab.scan();
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let run = scope.spawn(|| worker.run_until(&stop, Duration::from_millis(20)));
        let started = Instant::now();
        while ["far-chart", "far-picks", "far-missing"]
            .iter()
            .any(|id| [state::QUEUED, state::RUNNING].contains(&job(&lab, id).state.as_str()))
            && started.elapsed() < Duration::from_secs(60)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::Relaxed);
        run.join().expect("joined").expect("the worker ran");
    });
    let draft = only(&lab, "type:loom");
    done(&lab, "far-chart");
    assert_eq!(text("far-chart", &draft), CROSSED);
    done(&lab, "far-picks");
    assert_eq!(text("far-picks", &draft), DRAWDOWN);
    let missing = job(&lab, "far-missing");
    assert_eq!(missing.state, state::BLOCKED, "{missing:?}");
    assert_eq!(missing.node.as_deref(), Some("w-far"), "{missing:?}");
    let why = missing.reason.expect("why");
    assert!(why.contains("nothing makes"), "{why}");
}

#[test]
fn a_forms_ticket_opens_that_form_of_that_item() {
    let lab = lab("job-forms-ticket", &[("ticket.loom", DRAFT)]);
    far(&lab, "w-peek").check_in().expect("checks in");
    lab.scan();
    let claimed = lab.post(
        "/api/v1/nodes/w-peek/claim",
        &json!({ "limit": 8, "lease_s": 60 }),
    );
    assert_eq!(claimed.status, 200, "{}", claimed.text());
    let claimed = claimed.json();
    let path = claimed["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|j| j["work"]["job"]["task"] == "enricher:far-chart")
        .and_then(|j| j["form"].as_str())
        .unwrap_or_else(|| panic!("{claimed}"))
        .to_string();
    let asked = |path: &str, format: &str| {
        lab.get_as(
            &format!("{path}&format={}", support::escape(format)),
            None,
            &[],
        )
    };
    let made = asked(&path, CHART);
    assert_eq!(made.status, 200, "{}", made.text());
    assert_eq!(made.text(), DRAWDOWN);
    assert_eq!(asked(&path, ROW).status, 401);
    let bare = path.split('?').next().expect("a path");
    assert_eq!(asked(&format!("{bare}?"), CHART).status, 401);
}
