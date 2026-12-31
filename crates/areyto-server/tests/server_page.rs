//! What the server says about itself to who manages it: its catalog, jobs and disks, what areyto.cfg says with its
//! secrets hidden, and a failed job queued again.

extern crate alloc;

mod support;

use areyto_core::Store as _;
use areyto_core::jobs::{Job, priority, state};
use areyto_server::config;
use areyto_server::launch::Launch;
use serde_json::json;
use support::{Folder, Lab};

const CONFIG: &str = r#"
[database]
location = "postgres://areyto:hunter2@db.invalid/catalog"

[server]
listen = "127.0.0.1:0"
state_dir = "state"

[[node.sources]]
id = "nas"
provider = "no_such_provider"
settings = { token = "s3cret" }
"#;

#[test]
fn the_server_says_what_its_file_says_with_the_secrets_hidden() {
    let lab = Lab::empty("server-page");
    let folder = Folder::new("server-page-config");
    let file = folder.0.join("areyto.cfg");
    std::fs::write(&file, CONFIG).expect("a configuration");
    std::fs::create_dir_all(folder.0.join("state")).expect("a state folder");
    let loaded = config::load(Some(&file)).expect("it reads");
    let launch = Launch::of(&loaded, lab.node.host()).expect("what may be shown");
    lab.node.set_launch(launch);

    let answer = lab.get("/api/v1/server");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let text = answer.text();
    assert!(
        !text.contains("hunter2") && !text.contains("s3cret"),
        "{text}"
    );
    let body = answer.json();
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["config"]["says"]["server"]["listen"], "127.0.0.1:0");
    assert_eq!(
        body["config"]["says"]["node"]["sources"][0]["provider"],
        "no_such_provider"
    );
    assert_eq!(body["catalog"]["kind"], "postgres", "{body}");
    assert!(body["catalog"]["size"].is_null());
    assert!(body["disks"][0]["free"].as_u64().is_some(), "{body}");

    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    let refused = lab.get_as("/api/v1/server", Some(&guest), &[]);
    assert_eq!(refused.status, 403, "{}", refused.text());
}

#[test]
fn a_failed_job_is_listed_with_why_and_queued_again() {
    let lab = Lab::with("server-jobs", &[("a.wav", &support::wav_second())]);
    let item = lab.ids("").first().expect("an item").clone();
    let id = lab
        .node
        .store()
        .put_job(&Job {
            item: item.clone(),
            task: "enricher:nobody".to_string(),
            state: state::FAILED.to_string(),
            priority: priority::PERSON,
            reason: Some("the file could not be read".to_string()),
            ..Job::default()
        })
        .expect("a job");
    let body = lab.get("/api/v1/server").json();
    assert!(body["jobs"]["failed"].as_u64() >= Some(1), "{body}");
    let listed = body["failed"]
        .as_array()
        .expect("failed jobs")
        .iter()
        .find(|job| job["id"] == id)
        .unwrap_or_else(|| panic!("job {id}: {body}"));
    assert_eq!(listed["reason"], "the file could not be read");
    assert_eq!(listed["item"], item.as_str());

    let queued = lab.post("/api/v1/jobs/retry", &json!({ "id": id }));
    assert_eq!(queued.status, 200, "{}", queued.text());
    assert_eq!(queued.json()["queued"], 1);
    let job = lab.node.store().job(id).expect("read").expect("the job");
    assert_eq!((job.state.as_str(), job.reason), (state::QUEUED, None));
    let again = lab.post("/api/v1/jobs/retry", &json!({ "id": id }));
    assert_eq!(again.status, 404, "{}", again.text());
    // More than one write's worth, all at once.
    let many: Vec<Job> = (0..1200)
        .map(|n| Job {
            item: format!("gone-{n}"),
            task: "enricher:nobody".to_string(),
            state: state::FAILED.to_string(),
            priority: priority::IDLE,
            ..Job::default()
        })
        .collect();
    lab.node.store().put_jobs(&many).expect("the jobs");
    let shown = lab.get("/api/v1/server").json();
    assert_eq!(shown["failed"].as_array().map(Vec::len), Some(100));
    let all = lab.post("/api/v1/jobs/retry", &json!({}));
    assert_eq!(all.status, 200, "{}", all.text());
    assert!(
        all.json()["queued"].as_u64() >= Some(1200),
        "{}",
        all.text()
    );
    assert_eq!(lab.node.store().job_count(state::FAILED).expect("read"), 0);
}
