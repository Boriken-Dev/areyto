//! `areyto worker`: a node with no catalog. It checks in with a server, claims the jobs it can run, reads their bytes
//! from a source it reaches itself (`[[node.sources]]`) or through the server's stream API, runs them with its own
//! plugins, renews its claims while they run, and sends back each result. It holds a bearer key with the right
//! `node.work`, never database credentials.

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::io::Read;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Instant;

use areyto_api::guatiao::FromValue as _;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::source::{EntryPage, SourceInfo};
use areyto_api::{ByteStream, Source, error};
use areyto_core::forms::{Forms, NoForms, Subject};
use areyto_core::jobs::{Outcome, Scheduler, Work};
use areyto_core::nodes::Node as NodeRecord;
use areyto_core::profile::ComputeProfile;
use areyto_core::registry::Providers;
use serde_json::{Value as Json_, json};

use crate::config::NodeSource;
use crate::plugins::PluginHost;

/// Why a worker stopped: the server could not be reached, or refused a request. It never holds the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerError {
    /// No request can be sent: the client for them cannot be made.
    Unprepared(String),
    /// The server could not be reached, or answered something unreadable.
    Unreachable(String),
    /// The server refused a request: its status and its error text.
    Refused {
        /// The HTTP status.
        status: u16,
        /// The server's `error` text.
        error: String,
    },
}

impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unprepared(why) => f.write_str(why),
            Self::Unreachable(why) => write!(f, "the server: {why}"),
            Self::Refused { status, error } => write!(f, "the server refused ({status}): {error}"),
        }
    }
}

impl core::error::Error for WorkerError {}

/// The providers a worker runs with: every loaded plugin's, with default settings, and the sources its
/// configuration names, each built from its own settings. Answers them with one line per provider left out.
pub fn providers(host: &PluginHost, sources: &[NodeSource]) -> (Providers, Vec<String>) {
    let assembled = host.assemble(&alloc::collections::BTreeMap::new());
    let mut providers = assembled.providers;
    let mut notices = assembled.notices;
    for source in sources {
        let added = host
            .build::<dyn Source>(&source.provider, Some(&source.settings))
            .map_err(|e| e.to_string())
            .and_then(|built| {
                providers
                    .add_source(&source.id, built)
                    .map_err(|e| e.to_string())
            });
        if let Err(why) = added {
            notices.push(format!("{}: {why}", source.id));
        }
    }
    (providers, notices)
}

/// A node working for a server over its API.
pub struct Worker {
    agent: ureq::Agent,
    server: String,
    key: String,
    node: NodeRecord,
    lease: Duration,
    scheduler: Scheduler,
    providers: Arc<Providers>,
}

impl fmt::Debug for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Worker")
            .field("server", &self.server)
            .field("node", &self.node.id)
            .finish_non_exhaustive()
    }
}

impl Worker {
    /// A worker for the server at `server` (`http://host:port`), authenticated by `key`, as `node`, its claims lasting
    /// `lease`. `profile` says which device runs what; its devices are the node's when the node names none. The server
    /// is reached and trusted as [`areyto_kit::http`] says.
    ///
    /// # Errors
    ///
    /// When the client cannot be made.
    pub fn new(
        server: &str,
        key: String,
        mut node: NodeRecord,
        lease: Duration,
        profile: ComputeProfile,
        providers: Arc<Providers>,
    ) -> Result<Worker, WorkerError> {
        if node.devices.is_empty() {
            node.devices.clone_from(&profile.devices);
        }
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build();
        let agent =
            areyto_kit::http::agent(config).map_err(|e| WorkerError::Unprepared(e.to_string()))?;
        Ok(Worker {
            agent,
            server: server.trim_end_matches('/').to_string(),
            key,
            node,
            lease: lease.max(Duration::from_secs(1)),
            scheduler: Scheduler::new(profile),
            providers,
        })
    }

    /// This worker's node, as it checks in.
    pub fn node(&self) -> &NodeRecord {
        &self.node
    }

    fn post(&self, path: &str, body: &Json_) -> Result<(u16, Json_), WorkerError> {
        let response = self
            .agent
            .post(&format!("{}{path}", self.server))
            .header("Authorization", &format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| WorkerError::Unreachable(e.to_string()))?;
        let status = response.status().as_u16();
        let mut text = String::new();
        response
            .into_body()
            .into_reader()
            .read_to_string(&mut text)
            .map_err(|e| WorkerError::Unreachable(e.to_string()))?;
        let answer = if text.is_empty() {
            Json_::Null
        } else {
            serde_json::from_str(&text).map_err(|e| WorkerError::Unreachable(e.to_string()))?
        };
        Ok((status, answer))
    }

    /// `post`, refusing any answer but a success or a `409` (a claim this node no longer holds); whether it held.
    fn post_held(&self, path: &str, body: &Json_) -> Result<bool, WorkerError> {
        match self.post(path, body)? {
            (200..=299, _) => Ok(true),
            (409, _) => Ok(false),
            (status, answer) => Err(refused(status, &answer)),
        }
    }

    /// Records this node with the server.
    ///
    /// # Errors
    ///
    /// When the server cannot be reached or refuses it (`403` without `node.work`).
    pub fn check_in(&self) -> Result<(), WorkerError> {
        let path = format!(
            "/api/v1/nodes/{}/checkin",
            crate::api::escape(&self.node.id)
        );
        self.post_held(&path, &crate::api::to_json(&self.node))
            .map(drop)
    }

    /// Claims a batch of jobs and runs them; how many it claimed (0 when none is left that it can run).
    ///
    /// # Errors
    ///
    /// When the server cannot be reached or refuses a claim; a job's own failure is sent back as its result.
    pub fn work_once(&self) -> Result<usize, WorkerError> {
        let limit: usize = self
            .node
            .devices
            .iter()
            .map(|d| d.concurrency.max(1) as usize)
            .sum::<usize>()
            .max(1);
        let path = format!("/api/v1/nodes/{}/claim", crate::api::escape(&self.node.id));
        let body = json!({ "limit": limit, "lease_s": self.lease.as_secs(), "idle": true });
        let (status, answer) = self.post(&path, &body)?;
        if !(200..=299).contains(&status) {
            return Err(refused(status, &answer));
        }
        let claimed = answer["jobs"].as_array().cloned().unwrap_or_default();
        let count = claimed.len();
        let mut runnable = Vec::new();
        for entry in claimed {
            let work = crate::api::from_json(&entry["work"])
                .ok()
                .and_then(|v| Work::from_value(&v).ok())
                .ok_or_else(|| {
                    WorkerError::Unreachable("a claimed job it cannot read".to_string())
                })?;
            let forms: Arc<dyn Forms> = match entry["form"].as_str() {
                Some(path) => Arc::new(Asking {
                    agent: self.agent.clone(),
                    url: format!("{}{path}", self.server),
                    tries: work.job.attempts,
                }),
                None => Arc::new(NoForms),
            };
            match self.reader(&work, entry["path"].as_str()) {
                Ok(source) => runnable.push((work, source, forms)),
                Err(why) => {
                    self.send(work.job.id, Outcome::Failed(why))?;
                }
            }
        }
        self.run(runnable)?;
        Ok(count)
    }

    /// Checks in, then works until `stop` is set, waiting `idle` whenever no job is left.
    ///
    /// # Errors
    ///
    /// When the server cannot be reached or refuses it.
    pub fn run_until(&self, stop: &AtomicBool, idle: Duration) -> Result<(), WorkerError> {
        self.check_in()?;
        while !stop.load(Ordering::Relaxed) {
            if self.work_once()? == 0 {
                let until = Instant::now() + idle;
                while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50).min(idle));
                }
            }
        }
        Ok(())
    }

    /// Where `work`'s bytes come from: the source when this node has it, else the server's stream at `path`.
    fn reader(&self, work: &Work, path: Option<&str>) -> Result<Arc<dyn Source>, String> {
        if let Some(source) = self.providers.source(&work.source) {
            return Ok(Arc::clone(&source.provider));
        }
        let path = path.ok_or_else(|| {
            format!(
                "node `{}` has no source `{}` and no stream was given",
                self.node.id, work.source
            )
        })?;
        Ok(Arc::new(StreamSource {
            agent: self.agent.clone(),
            url: format!("{}{path}", self.server),
        }))
    }

    /// Sends what job `id` answered; whether this node still held it.
    fn send(&self, id: i64, outcome: Outcome) -> Result<bool, WorkerError> {
        let node = self.node.id.clone();
        let (route, body) = match outcome {
            Outcome::Enriched(enrichment, version) => (
                "result",
                json!({ "node": node, "enrichment": crate::api::to_json(&*enrichment), "model_version": version }),
            ),
            Outcome::Hashed(hash) => ("result", json!({ "node": node, "hash": hash })),
            Outcome::Failed(reason) => ("fail", json!({ "node": node, "reason": reason })),
            Outcome::Blocked(why) => ("result", json!({ "node": node, "blocked": why })),
            Outcome::Later(why, wait) => (
                "result",
                json!({ "node": node, "later": why, "wait_s": wait.as_secs() }),
            ),
        };
        self.post_held(&format!("/api/v1/jobs/{id}/{route}"), &body)
    }

    /// Runs `jobs`, each device's on as many threads as its concurrency, renewing their claims every third of the
    /// lease while they run and sending each answer as it comes.
    fn run(&self, jobs: Vec<Runnable>) -> Result<(), WorkerError> {
        let mut queues: Vec<(String, u32, Mutex<VecDeque<Runnable>>)> = Vec::new();
        let mut held: Vec<i64> = Vec::new();
        for (work, source, forms) in jobs {
            let device = match self.scheduler.device_for_work(&self.providers, &work) {
                Ok(device) => device,
                Err(why) => {
                    self.send(work.job.id, Outcome::Failed(why))?;
                    continue;
                }
            };
            held.push(work.job.id);
            match queues.iter_mut().find(|(d, _, _)| *d == device) {
                Some((_, _, queue)) => unpoisoned(queue).push_back((work, source, forms)),
                None => {
                    let concurrency = self
                        .node
                        .devices
                        .iter()
                        .find(|d| d.device == device)
                        .map_or(1, |d| d.concurrency.max(1));
                    queues.push((
                        device,
                        concurrency,
                        Mutex::new(VecDeque::from([(work, source, forms)])),
                    ));
                }
            }
        }
        if held.is_empty() {
            return Ok(());
        }
        let renew_every = (self.lease / 3).max(Duration::from_millis(10));
        std::thread::scope(|scope| {
            let (answer, answers) = mpsc::channel::<(i64, Outcome)>();
            for (_, concurrency, queue) in &queues {
                for _ in 0..*concurrency {
                    let answer = answer.clone();
                    scope.spawn(move || {
                        loop {
                            let next = unpoisoned(queue).pop_front();
                            let Some((work, source, forms)) = next else {
                                break;
                            };
                            let mut scheduler = self.scheduler.clone();
                            scheduler.forms = forms;
                            let outcome = scheduler.execute_work(&self.providers, &work, source);
                            if answer.send((work.job.id, outcome)).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
            drop(answer);
            // Renewed on a deadline, so quick answers never starve a long job's claim.
            let mut due = Instant::now() + renew_every;
            loop {
                let received = answers.recv_timeout(due.saturating_duration_since(Instant::now()));
                if Instant::now() >= due {
                    let body = json!({ "node": self.node.id, "lease_s": self.lease.as_secs() });
                    let mut lost = Vec::new();
                    for id in &held {
                        if !self.post_held(&format!("/api/v1/jobs/{id}/renew"), &body)? {
                            lost.push(*id);
                        }
                    }
                    held.retain(|id| !lost.contains(id));
                    due = Instant::now() + renew_every;
                }
                match received {
                    Ok((id, outcome)) => {
                        let was_held = held.contains(&id);
                        held.retain(|h| *h != id);
                        if was_held {
                            self.send(id, outcome)?;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        })
    }
}

/// A job with what reads its bytes and what makes its form.
type Runnable = (Work, Arc<dyn Source>, Arc<dyn Forms>);

/// The most times a job is left for later because its form broke off, before it fails.
const BROKEN_MOST: u32 = 5;

/// A job's form, asked of the node at the address its claim gave.
#[derive(Debug)]
struct Asking {
    agent: ureq::Agent,
    url: String,
    /// How many times the job has been claimed.
    tries: u32,
}

impl Forms for Asking {
    fn form(
        &self,
        _of: &Subject,
        format: &str,
        options: &Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let mut url = format!("{}&format={}", self.url, crate::api::escape(format));
        for option in options {
            let text = String::from_value(option.value())
                .unwrap_or_else(|_| crate::api::to_json(option.value()).to_string());
            url.push_str(&format!(
                "&{}={}",
                crate::api::escape(option.key()),
                crate::api::escape(&text)
            ));
        }
        let response = self
            .agent
            .get(&url)
            .call()
            .map_err(|e| error::busy_for(60, &format!("the node could not be asked: {e}")))?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(Form {
                reader: Box::new(response.into_body().into_reader()),
                tries: self.tries,
            }
            .into_object());
        }
        let wait = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let mut text = String::new();
        let _ = response
            .into_body()
            .into_reader()
            .take(64 * 1024)
            .read_to_string(&mut text);
        let why = serde_json::from_str::<Json_>(&text)
            .ok()
            .and_then(|answer| answer["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("the node answered {status}"));
        Err(match status {
            404 => error::not_found(&why),
            503 => error::busy_for(wait, &why),
            400 => error::bad_value(&why),
            _ => error::refused(&why),
        })
    }
}

/// A form as the node sends it. One that breaks off says no reason: the job is tried again, a few times.
struct Form {
    reader: Box<dyn Read + Send>,
    tries: u32,
}

impl ByteStream for Form {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let n = self.reader.read(dst).map_err(|e| {
            let why = format!("the node's form broke off: {e}");
            if self.tries < BROKEN_MOST {
                error::busy_for(60, &why)
            } else {
                error::internal(&why)
            }
        })?;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        Ok(-1)
    }
}

fn refused(status: u16, answer: &Json_) -> WorkerError {
    WorkerError::Refused {
        status,
        error: answer["error"].as_str().unwrap_or_default().to_string(),
    }
}

fn unpoisoned<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One item's bytes, read through the server's stream API with a ticket: the key is ignored.
struct StreamSource {
    agent: ureq::Agent,
    url: String,
}

impl Source for StreamSource {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Ok(SourceInfo::default())
    }

    fn list(&self, _cursor: &str) -> Result<EntryPage, ProviderError> {
        Ok(EntryPage::default())
    }

    fn open(&self, _key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        Ok(HttpStream::open(self.agent.clone(), self.url.clone(), offset)?.into_object())
    }
}

/// A stream over HTTP ranges; a seek asks again from there.
struct HttpStream {
    agent: ureq::Agent,
    url: String,
    reader: Box<dyn Read + Send>,
    size: Option<u64>,
}

impl HttpStream {
    fn open(agent: ureq::Agent, url: String, offset: u64) -> Result<HttpStream, ProviderError> {
        let response = agent
            .get(&url)
            .header("Range", &format!("bytes={offset}-"))
            .call()
            .map_err(|e| error::internal(&format!("the server's stream: {e}")))?;
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let size = match status {
            // `bytes a-b/size`
            206 => header("content-range")
                .and_then(|r| r.rsplit('/').next().and_then(|s| s.parse().ok())),
            200 if offset == 0 => header("content-length").and_then(|l| l.parse().ok()),
            416 => header("content-range")
                .and_then(|r| r.rsplit('/').next().and_then(|s| s.parse().ok())),
            _ => {
                return Err(error::refused(&format!(
                    "the server's stream answered {status}"
                )));
            }
        };
        let reader: Box<dyn Read + Send> = if status == 416 {
            Box::new(std::io::empty())
        } else {
            Box::new(response.into_body().into_reader())
        };
        Ok(HttpStream {
            agent,
            url,
            reader,
            size,
        })
    }
}

impl ByteStream for HttpStream {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let n = self
            .reader
            .read(dst)
            .map_err(|e| error::internal(&format!("reading the server's stream: {e}")))?;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        let size = self
            .size
            .ok_or_else(|| error::unsupported("the server's stream gave no size"))?;
        i64::try_from(size).map_err(|_| error::internal("a stream larger than i64"))
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        let size = self.size;
        *self = HttpStream::open(self.agent.clone(), self.url.clone(), offset)?;
        self.size = self.size.or(size);
        Ok(offset)
    }
}
