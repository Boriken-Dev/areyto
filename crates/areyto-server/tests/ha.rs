//! Several `areyto serve` processes on one PostgreSQL catalog, as frontends behind a load balancer: two serving the
//! web and one only working, sharing nothing but the catalog. A key `areyto key` makes against one opens the others,
//! an event sent by one reaches a WebSocket on another, a ticket one issues streams from another, the jobs a web-only
//! scan queues are run by the worker, a key rotated or removed through one is refused by the others at once, and
//! when the leader stops another takes the lease.
//!
//! Needs `AREYTO_TEST_POSTGRES_URL`, a PostgreSQL server whose user may create schemas; without it the test says so
//! and passes.

mod support;

use core::time::Duration;
use std::io::{BufRead as _, BufReader};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use areyto_core::{DbStore, Settings, Store as _, nodes};
use coqui_db::testing::TestSchema;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

const POSTGRES_URL: &str = "AREYTO_TEST_POSTGRES_URL";
const LEASE_S: u64 = 2;

/// One `areyto serve`, killed when dropped; its standard error kept in a file to quote when a check fails.
struct Process {
    child: std::process::Child,
    log: PathBuf,
    /// `http://...` for a web process.
    url: Option<String>,
}

impl Process {
    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `location` with its password moved to a file: what `[database] password_file` reads.
fn split_password(location: &str, folder: &support::Folder) -> (String, Option<PathBuf>) {
    let Some((scheme, rest)) = location.split_once("://") else {
        return (location.to_string(), None);
    };
    let Some((user_info, host)) = rest.split_once('@') else {
        return (location.to_string(), None);
    };
    let Some((user, password)) = user_info.split_once(':') else {
        return (location.to_string(), None);
    };
    let file = folder.file("db.password", format!("{password}\n").as_bytes());
    (format!("{scheme}://{user}@{host}"), Some(file))
}

/// The configuration of process `name`: its own state folder, the shared catalog.
fn config(
    folder: &support::Folder,
    name: &str,
    roles: &[&str],
    location: &str,
    password: Option<&Path>,
    plugins: &Path,
) -> PathBuf {
    let roles: Vec<String> = roles.iter().map(|r| format!("{r:?}")).collect();
    let password = password.map_or_else(String::new, |p| {
        format!("password_file = {:?}\n", p.to_string_lossy())
    });
    folder.file(
        &format!("{name}.cfg"),
        format!(
            "[database]\nlocation = {location:?}\n{password}\n\
             [server]\nlisten = \"127.0.0.1:0\"\nstate_dir = \"state-{name}\"\n\
             roles = [{}]\n\n\
             [plugins]\npath = [{:?}]\n\n\
             [node]\nid = \"ha-{name}\"\nlease_s = {LEASE_S}\n\n\
             [worker]\nidle_s = 1\n",
            roles.join(", "),
            plugins.to_string_lossy()
        )
        .as_bytes(),
    )
}

/// `areyto key NAME --group admin` with the configuration `config`: the key it prints.
fn make_key(config: &Path, name: &str) -> String {
    key_command(config, &[name, "--group", "admin"])
}

/// `areyto key ARGS` with the configuration `config`: what it prints, once it succeeded.
fn key_command(config: &Path, args: &[&str]) -> String {
    let made = Command::new(env!("CARGO_BIN_EXE_areyto"))
        .arg("--config")
        .arg(config)
        .arg("key")
        .args(args)
        .env_remove("AREYTO_CONFIG")
        .output()
        .expect("areyto key");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    String::from_utf8(made.stdout)
        .expect("UTF-8")
        .trim()
        .to_string()
}

fn start(folder: &support::Folder, name: &str, config: &Path) -> Process {
    let log = folder.0.join(format!("{name}.log"));
    let child = Command::new(env!("CARGO_BIN_EXE_areyto"))
        .arg("--config")
        .arg(config)
        .arg("serve")
        .env_remove("AREYTO_CONFIG")
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&log).expect("a log"))
        .spawn()
        .expect("areyto serve");
    let mut process = Process {
        child,
        log,
        url: None,
    };
    let mut line = String::new();
    BufReader::new(process.child.stdout.take().expect("its output"))
        .read_line(&mut line)
        .expect("a line");
    if let Some(url) = line.trim().strip_prefix("listening on ") {
        process.url = Some(url.to_string());
    } else {
        assert!(
            line.starts_with("working on "),
            "{name}: {line:?}\n{}",
            process.said()
        );
    }
    process
}

struct Client {
    agent: ureq::Agent,
    key: String,
}

impl Client {
    fn call(&self, method: &str, url: &str, body: Option<&serde_json::Value>) -> (u16, Vec<u8>) {
        let auth = format!("Bearer {}", self.key);
        let response = match (method, body) {
            ("PUT", Some(body)) => self
                .agent
                .put(url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(body.to_string().as_bytes()),
            ("POST", Some(body)) => self
                .agent
                .post(url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(body.to_string().as_bytes()),
            ("ANON", None) => self.agent.get(url).call(),
            ("DELETE", None) => self.agent.delete(url).header("Authorization", &auth).call(),
            _ => self.agent.get(url).header("Authorization", &auth).call(),
        };
        let mut response = response.expect("an answer");
        let status = response.status().as_u16();
        (status, response.body_mut().read_to_vec().expect("a body"))
    }

    fn json(&self, method: &str, url: &str, body: Option<&serde_json::Value>) -> serde_json::Value {
        let (status, body) = self.call(method, url, body);
        let text = String::from_utf8_lossy(&body);
        assert!(
            (200..300).contains(&status),
            "{method} {url}: {status} {text}"
        );
        if body.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&body).unwrap_or_else(|_| panic!("JSON: {text}"))
        }
    }
}

fn web(process: &Process) -> &str {
    process.url.as_deref().expect("a web process")
}

/// Waits up to `limit` for `done`, polling.
fn eventually(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn frontends_on_one_postgresql_catalog_share_events_tickets_jobs_and_the_leader() {
    let Some(server) = std::env::var(POSTGRES_URL).ok().filter(|u| !u.is_empty()) else {
        eprintln!("skipped: {POSTGRES_URL} names no PostgreSQL server");
        return;
    };
    // Dropped last: the processes, and their connections, go first.
    let schema = TestSchema::create(&server).expect("a schema of the test's own");
    let folder = support::Folder::new("ha");
    let plugins = support::plugins("ha-plugins");
    let media = support::Folder::new("ha-media");
    media.file("one.pcap", &support::capture(true));
    let (location, password) = split_password(schema.location().as_str(), &folder);
    let configs = [("a", "web"), ("b", "web"), ("w", "worker")].map(|(name, role)| {
        config(
            &folder,
            name,
            &[role],
            &location,
            password.as_deref(),
            &plugins.0,
        )
    });
    // Made with A's configuration before anything serves: the key is the catalog's.
    let key = make_key(&configs[0], "admin");
    let a = start(&folder, "a", &configs[0]);
    let b = start(&folder, "b", &configs[1]);
    let w = start(&folder, "w", &configs[2]);
    let client = Client {
        agent: ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into(),
        key,
    };
    let ready = client.json("GET", &format!("{}/readyz", web(&a)), None);
    assert_eq!(ready["roles"], serde_json::json!(["web"]), "{ready}");

    // A key made with A's configuration opens B; one made with B's while both serve opens A at once.
    let (status, body) = client.call("GET", &format!("{}/api/v1/plugins", web(&b)), None);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let later = Client {
        agent: client.agent.clone(),
        key: make_key(&configs[1], "later"),
    };
    let (status, body) = later.call("GET", &format!("{}/api/v1/plugins", web(&a)), None);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));

    // A key rotated with B's configuration is refused by A at once and the new one opens A; the new one removed
    // through A's route is refused by B at once.
    let rotated = Client {
        agent: client.agent.clone(),
        key: key_command(&configs[1], &["--rotate", "later"]),
    };
    let (status, _) = later.call("GET", &format!("{}/api/v1/plugins", web(&a)), None);
    assert_eq!(status, 401, "A refuses the key B's configuration replaced");
    let (status, body) = rotated.call("GET", &format!("{}/api/v1/plugins", web(&a)), None);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let (status, body) = client.call(
        "DELETE",
        &format!("{}/api/v1/accounts/later", web(&a)),
        None,
    );
    assert_eq!(status, 204, "{}", String::from_utf8_lossy(&body));
    let (status, _) = rotated.call("GET", &format!("{}/api/v1/plugins", web(&b)), None);
    assert_eq!(status, 401, "B refuses the key A's route removed");
    for name in ["a", "b", "w"] {
        let state = folder.0.join(format!("state-{name}"));
        assert!(
            !state.join("access").exists(),
            "{name} keeps no access folder"
        );
    }

    // A source and a library made through A.
    let root = media.0.to_string_lossy().into_owned();
    client.json(
        "PUT",
        &format!("{}/api/v1/sources/lab", web(&a)),
        Some(&serde_json::json!({ "provider": "areyto_source_fs", "settings": { "root": root } })),
    );
    client.json(
        "PUT",
        &format!("{}/api/v1/libraries/lab", web(&a)),
        Some(&serde_json::json!({ "id": "lab", "name": "Lab", "sources": ["lab"] })),
    );

    // A WebSocket on B hears the item A's scan adds.
    let b_addr = web(&b).trim_start_matches("http://").to_string();
    let mut request = format!("ws://{b_addr}/api/v1/events")
        .into_client_request()
        .expect("a request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", client.key).parse().expect("a header"),
    );
    let stream = TcpStream::connect(&b_addr).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a timeout");
    let (mut socket, _) = tungstenite::client(request, stream).expect("a WebSocket on B");
    let scan = client.json(
        "POST",
        &format!("{}/api/v1/libraries/lab/scans", web(&a)),
        Some(&serde_json::json!({})),
    );
    let task = format!(
        "{}/api/v1/tasks/{}",
        web(&a),
        scan["task"].as_str().expect("a task")
    );
    let mut report = serde_json::Value::Null;
    eventually(Duration::from_secs(60), "A's scan finishes", || {
        let state = client.json("GET", &task, None);
        match state["state"].as_str() {
            Some("running") => false,
            Some("done") => {
                report = state["report"].clone();
                true
            }
            _ => panic!("the scan failed: {state}\n{}", a.said()),
        }
    });
    let item = areyto_server::api::item_ref("lab:lab:one.pcap");
    assert_eq!(report["new"], serde_json::json!([item]), "{report}");
    assert_eq!(
        report["jobs"]["done"], 0,
        "a web-only scan runs no job: {report}"
    );
    assert!(
        report["jobs"]["queued"].as_u64().is_some_and(|n| n > 0),
        "{report}"
    );
    let heard = loop {
        let Message::Text(text) = socket
            .read()
            .unwrap_or_else(|e| panic!("an event on B: {e}\n{}", b.said()))
        else {
            continue;
        };
        let event: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        if event["type"] == "item.added" {
            break event;
        }
    };
    assert_eq!(heard["item"], item.as_str(), "{heard}");
    assert!(heard["seq"].as_u64().is_some_and(|s| s > 0), "{heard}");

    // A ticket A issues streams from B.
    let ticket = client.json(
        "POST",
        &format!("{}/api/v1/items/{item}/ticket", web(&a)),
        Some(&serde_json::json!({})),
    );
    let path = ticket["path"].as_str().expect("a path").to_string();
    let wanted = support::capture(true);
    eventually(Duration::from_secs(20), "B streams with A's ticket", || {
        let (status, body) = client.call("ANON", &format!("{}{path}", web(&b)), None);
        assert_ne!(status, 401, "B refused A's ticket");
        status == 200 && body == wanted
    });

    // The worker runs the jobs A's scan queued.
    let catalog = DbStore::open(schema.location(), Settings::default()).expect("the catalog");
    eventually(
        Duration::from_secs(120),
        "the worker runs the queued jobs",
        || {
            let jobs = catalog.jobs(None).expect("the jobs");
            !jobs.is_empty()
                && jobs
                    .iter()
                    .all(|j| j.state != "queued" && j.state != "running")
        },
    );
    let jobs = catalog.jobs(None).expect("the jobs");
    let done: Vec<_> = jobs.iter().filter(|j| j.state == "done").collect();
    assert!(!done.is_empty(), "{jobs:?}\n{}", w.said());
    assert!(
        done.iter().all(|j| j.node.as_deref() == Some("ha-w")),
        "{jobs:?}"
    );

    // When the leader stops, another process holds the lease within a lease period of its lapsing, and a web
    // process that holds it says so on `/readyz`.
    let processes = [a, b, w];
    let names = ["ha-a", "ha-b", "ha-w"];
    let holder = || {
        catalog
            .leases(|leases, tx| leases.current(tx, nodes::LEADER))
            .expect("the lease")
            .map(|lease| lease.holder().to_string())
    };
    let mut leading = None;
    eventually(Duration::from_secs(10), "someone leads", || {
        leading = holder();
        leading.is_some()
    });
    let leading = leading.expect("a leader");
    let stopped = names
        .iter()
        .position(|n| *n == leading)
        .expect("one of them");
    if stopped < 2 {
        let ready = client.json("GET", &format!("{}/readyz", web(&processes[stopped])), None);
        assert_eq!(ready["leader"], true, "{ready}");
    }
    let mut processes = processes;
    let killed = Instant::now();
    let _ = processes[stopped].child.kill();
    let _ = processes[stopped].child.wait();
    let lease = Duration::from_secs(LEASE_S);
    let until = killed + lease * 2 + Duration::from_secs(1);
    let next = loop {
        if let Some(next) = holder().filter(|h| *h != leading) {
            break next;
        }
        assert!(
            Instant::now() < until,
            "no other process took the leader lease after {leading} stopped:\n{}",
            processes
                .iter()
                .map(Process::said)
                .collect::<Vec<_>>()
                .join("\n---\n")
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    eprintln!(
        "{leading} stopped; {next} took the lease after {:?}",
        killed.elapsed()
    );
    let taker = names.iter().position(|n| *n == next).expect("one of them");
    if taker < 2 {
        eventually(lease, "the new leader says so on /readyz", || {
            let ready = client.json("GET", &format!("{}/readyz", web(&processes[taker])), None);
            ready["leader"] == true
        });
    }
}
