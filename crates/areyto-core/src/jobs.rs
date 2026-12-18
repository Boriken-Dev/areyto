//! Enrichment jobs and the content hash: queued per item, run on the devices the compute profile allows, each
//! device at its concurrency, an enricher after those it requires.

use alloc::collections::{BTreeSet, VecDeque};
use alloc::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc;

use areyto_api::guatiao::{FromValue, Map, Schema, ToValue};
use areyto_api::kinds::enricher::{self, Applies, Enrichment};
use areyto_api::{Source, formats, names};

use crate::Result;
use crate::access::Input;
use crate::model::Item;
use crate::profile::ComputeProfile;
use crate::registry::Providers;
use crate::store::Store;

/// The task that fills an item's content hash. An enricher's task is its layer, `enricher:<id>`.
pub const HASH: &str = "hash";

/// A job's states.
pub mod state {
    /// Waiting to run.
    pub const QUEUED: &str = "queued";
    /// Running.
    pub const RUNNING: &str = "running";
    /// Finished; its values are written.
    pub const DONE: &str = "done";
    /// The provider failed; `reason` says how.
    pub const FAILED: &str = "failed";
    /// Done with a model since replaced; a rerun is queued.
    pub const STALE: &str = "stale";
    /// Not run because the compute profile does not allow it; `reason` says why.
    pub const BLOCKED: &str = "blocked";
}

/// Job priorities: higher runs first.
pub mod priority {
    /// Asked for by a person.
    pub const PERSON: i32 = 20;
    /// New or changed items.
    pub const INGEST: i32 = 10;
    /// Runs only in idle time: reruns after a model changed.
    pub const IDLE: i32 = 0;
}

/// One job.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Job {
    /// Its id; 0 until stored.
    #[map(default)]
    pub id: i64,
    /// The item.
    pub item: String,
    /// [`HASH`] or `enricher:<id>`.
    pub task: String,
    /// The device it ran on.
    pub device: Option<String>,
    /// One of [`state`].
    pub state: String,
    /// One of [`priority`].
    pub priority: i32,
    /// How many times it ran.
    #[map(default)]
    pub attempts: u32,
    /// The enricher's model version it ran with.
    pub model_version: Option<String>,
    /// Why it failed or is blocked.
    pub reason: Option<String>,
}

/// What a run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    /// Jobs done.
    pub done: usize,
    /// Jobs failed.
    pub failed: usize,
    /// Jobs blocked by the compute profile.
    pub blocked: usize,
}

/// Whether `applies` covers `item`: no entry covers every whole; an entry covers an item when each of its non-empty
/// lists names it. A part is covered only by an entry whose `selectors` names its selector's kind: an enricher reads a
/// part's slice itself, so it says which slices it reads.
pub fn applies(applies: &[Applies], item: &Item) -> bool {
    let names = |list: &[String], value: &str| list.is_empty() || list.iter().any(|v| v == value);
    let reads = |a: &Applies| {
        item.part_of
            .as_ref()
            .is_none_or(|p| a.selectors.contains(&p.selector.kind))
    };
    (applies.is_empty() && item.part_of.is_none())
        || applies.iter().any(|a| {
            reads(a)
                && names(&a.content_types, &item.content_type)
                && names(&a.item_kinds, &item.item_kind)
                && names(&a.structures, &item.shape.structure)
                && names(&a.temporalities, &item.shape.temporality)
                && (a.formats.is_empty()
                    || item
                        .format
                        .as_deref()
                        .is_some_and(|f| a.formats.iter().any(|p| formats::matches(p, f))))
        })
}

fn enricher_id(task: &str) -> Option<&str> {
    task.strip_prefix(names::source::ENRICHER)
        .and_then(|t| t.strip_prefix(':'))
}

/// A job ready to run, with what its worker needs.
struct Ready {
    job: Job,
    device: String,
    source: Arc<dyn Source>,
    key: String,
    reference: areyto_api::models::ItemRef,
    record: Map,
    selector: Option<areyto_api::facets::Selector>,
}

enum Outcome {
    Enriched(alloc::boxed::Box<Enrichment>, Option<String>),
    Hashed(String),
    Failed(String),
}

/// Queues and runs jobs under one compute profile.
#[derive(Debug, Clone, Default)]
pub struct Scheduler {
    /// Where and how much may run.
    pub profile: ComputeProfile,
}

impl Scheduler {
    /// A scheduler for `profile`.
    pub fn new(profile: ComputeProfile) -> Scheduler {
        Scheduler { profile }
    }

    /// Queues the hash and every `ingest` enricher that applies, for each of `items` with bytes, unless that job is
    /// already queued; a part gets its enrichers and no hash. Answers how many it queued.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn queue_new(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        items: &[String],
    ) -> Result<usize> {
        let queued: BTreeSet<(String, String)> = store
            .jobs(Some(state::QUEUED))?
            .into_iter()
            .map(|j| (j.item, j.task))
            .collect();
        let mut count = 0;
        for id in items {
            let Some(item) = store.item(id)? else {
                continue;
            };
            if item.source.is_none() {
                continue;
            }
            // A part's bytes are its whole's: hashing them again would make every part a duplicate of it.
            let mut tasks = if item.part_of.is_none() {
                vec![HASH.to_string()]
            } else {
                Vec::new()
            };
            tasks.extend(
                providers
                    .enrichers
                    .iter()
                    .filter(|e| {
                        e.info.when == names::when::INGEST && applies(&e.info.applies_to, &item)
                    })
                    .map(|e| names::source::of(names::source::ENRICHER, &e.info.id)),
            );
            for task in tasks {
                if queued.contains(&(id.clone(), task.clone())) {
                    continue;
                }
                store.put_job(&Job {
                    item: id.clone(),
                    task,
                    state: state::QUEUED.to_string(),
                    priority: priority::INGEST,
                    ..Job::default()
                })?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Asks each enricher for its model version; where a done job ran an older one, marks the job and its values
    /// stale and queues a rerun at idle priority. A person's values are untouched. Answers how many it queued.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn refresh_models(&self, store: &mut dyn Store, providers: &Providers) -> Result<usize> {
        let mut count = 0;
        for enricher in &providers.enrichers {
            let Ok(info) = enricher.provider.describe() else {
                continue;
            };
            let Some(version) = info.model.map(|m| m.version) else {
                continue;
            };
            let task = names::source::of(names::source::ENRICHER, &info.id);
            for mut job in store.jobs(Some(state::DONE))? {
                if job.task != task || job.model_version.as_deref() == Some(version.as_str()) {
                    continue;
                }
                job.state = state::STALE.to_string();
                store.put_job(&job)?;
                store.set_stale(&job.item, &task, true)?;
                store.put_job(&Job {
                    item: job.item.clone(),
                    task: task.clone(),
                    state: state::QUEUED.to_string(),
                    priority: priority::IDLE,
                    ..Job::default()
                })?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Runs the queued jobs (idle ones only when `idle`), highest priority first; a job whose enricher requires
    /// another runs after that one's job for the same item. Parts an enricher reports are written, and the jobs
    /// queued for the new ones run in the same call.
    ///
    /// # Errors
    ///
    /// When the store fails; a provider's failure is the job's, not the run's.
    pub fn run(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        idle: bool,
    ) -> Result<RunReport> {
        let mut report = RunReport::default();
        loop {
            let mut new_parts = Vec::new();
            self.run_queued(store, providers, idle, &mut report, &mut new_parts)?;
            if new_parts.is_empty() || self.queue_new(store, providers, &new_parts)? == 0 {
                return Ok(report);
            }
        }
    }

    /// One pass over the jobs queued now.
    fn run_queued(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        idle: bool,
        report: &mut RunReport,
        new_parts: &mut Vec<String>,
    ) -> Result<()> {
        let mut pending: Vec<Ready> = Vec::new();
        for mut job in store.jobs(Some(state::QUEUED))? {
            if job.priority <= priority::IDLE && !idle {
                continue;
            }
            match self.prepare(store, providers, &job) {
                Ok(ready) => pending.push(ready),
                Err((to, reason)) => {
                    job.state = to.to_string();
                    job.reason = Some(reason);
                    store.put_job(&job)?;
                    if to == state::BLOCKED {
                        report.blocked += 1;
                    } else {
                        report.failed += 1;
                    }
                }
            }
        }
        while !pending.is_empty() {
            let waiting: BTreeSet<(String, String)> = pending
                .iter()
                .map(|r| (r.job.item.clone(), r.job.task.clone()))
                .collect();
            let requires = |r: &Ready| -> Vec<String> {
                enricher_id(&r.job.task)
                    .and_then(|id| providers.enricher(id))
                    .map(|e| e.info.requires.clone())
                    .unwrap_or_default()
            };
            let (wave, later): (Vec<Ready>, Vec<Ready>) = pending.into_iter().partition(|r| {
                requires(r).iter().all(|id| {
                    !waiting.contains(&(
                        r.job.item.clone(),
                        names::source::of(names::source::ENRICHER, id),
                    ))
                })
            });
            if wave.is_empty() {
                for mut ready in later {
                    ready.job.state = state::FAILED.to_string();
                    ready.job.reason = Some("its enrichers require each other".to_string());
                    store.put_job(&ready.job)?;
                    report.failed += 1;
                }
                break;
            }
            self.run_wave(store, providers, wave, report, new_parts)?;
            pending = later;
        }
        Ok(())
    }

    /// What `job` needs to run, or the state it ends in and why.
    fn prepare(
        &self,
        store: &dyn Store,
        providers: &Providers,
        job: &Job,
    ) -> core::result::Result<Ready, (&'static str, String)> {
        let failed = |reason: String| (state::FAILED, reason);
        let item = store
            .item(&job.item)
            .map_err(|e| failed(e.to_string()))?
            .ok_or_else(|| failed(format!("item '{}' is gone", job.item)))?;
        let reference = item
            .source
            .clone()
            .ok_or_else(|| failed("the item has no bytes".to_string()))?;
        let source = providers
            .source(&reference.source)
            .ok_or_else(|| failed(format!("source '{}' is not registered", reference.source)))?;
        let compute = if job.task == HASH {
            vec![names::compute::CPU.to_string()]
        } else {
            let id = enricher_id(&job.task)
                .ok_or_else(|| failed(format!("unknown task '{}'", job.task)))?;
            let enricher = providers
                .enricher(id)
                .ok_or_else(|| failed(format!("enricher '{id}' is not loaded")))?;
            if enricher.info.sends_content && !self.profile.sends_content {
                return Err((
                    state::BLOCKED,
                    format!(
                        "'{id}' sends content off this node and compute profile '{}' does not allow it",
                        self.profile.name
                    ),
                ));
            }
            enricher.info.compute.clone()
        };
        let device = self.profile.device_for(&compute).ok_or_else(|| {
            (
                state::BLOCKED,
                format!(
                    "compute profile '{}' has no device for {}",
                    self.profile.name,
                    compute.join(", ")
                ),
            )
        })?;
        let record = item.record().to_map().map_err(|e| failed(e.to_string()))?;
        Ok(Ready {
            job: job.clone(),
            device: device.device.clone(),
            source: Arc::clone(&source.provider),
            key: reference.key,
            reference: item.reference(),
            record,
            selector: item.part_of.map(|p| p.selector),
        })
    }

    /// Runs one wave: each device's jobs on as many workers as its concurrency, then writes what they answered.
    fn run_wave(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        wave: Vec<Ready>,
        report: &mut RunReport,
        new_parts: &mut Vec<String>,
    ) -> Result<()> {
        let mut by_device: Vec<(String, u32, VecDeque<Ready>)> = Vec::new();
        for mut ready in wave {
            ready.job.state = state::RUNNING.to_string();
            ready.job.device = Some(ready.device.clone());
            ready.job.attempts += 1;
            store.put_job(&ready.job)?;
            let concurrency = self
                .profile
                .devices
                .iter()
                .find(|d| d.device == ready.device)
                .map_or(1, |d| d.concurrency.max(1));
            match by_device.iter_mut().find(|(d, _, _)| *d == ready.device) {
                Some((_, _, queue)) => queue.push_back(ready),
                None => {
                    by_device.push((ready.device.clone(), concurrency, VecDeque::from([ready])))
                }
            }
        }
        let (send, receive) = mpsc::channel::<(Job, Outcome)>();
        std::thread::scope(|scope| {
            for (_, concurrency, queue) in by_device {
                let queue = Arc::new(Mutex::new(queue));
                for _ in 0..concurrency {
                    let (queue, send) = (Arc::clone(&queue), send.clone());
                    scope.spawn(move || {
                        while let Some(ready) = queue.lock().ok().and_then(|mut q| q.pop_front()) {
                            let outcome = execute(providers, &ready);
                            if send.send((ready.job, outcome)).is_err() {
                                return;
                            }
                        }
                    });
                }
            }
        });
        drop(send);
        for (mut job, outcome) in receive {
            if store.item(&job.item)?.is_none() {
                // A part its whole's rerun no longer reports went while its job ran: its job went with it.
                continue;
            }
            match outcome {
                Outcome::Enriched(mut enrichment, version) => {
                    crate::geocode::name_layer(providers, &mut enrichment);
                    store.write_layer(&job.item, &job.task, &enrichment)?;
                    let wrote = crate::parts::write(
                        store,
                        providers,
                        &job.item,
                        &job.task,
                        &enrichment.parts,
                    )?;
                    new_parts.extend(wrote.new);
                    if !wrote.notices.is_empty() {
                        let texts: Vec<&str> =
                            wrote.notices.iter().map(|n| n.text.as_str()).collect();
                        job.reason = Some(texts.join("; "));
                    }
                    job.model_version = version;
                    job.state = state::DONE.to_string();
                    report.done += 1;
                }
                Outcome::Hashed(hash) => {
                    if let Some(mut item) = store.item(&job.item)? {
                        item.hash = Some(hash);
                        store.put_item(&item)?;
                    }
                    job.state = state::DONE.to_string();
                    report.done += 1;
                }
                Outcome::Failed(reason) => {
                    job.state = state::FAILED.to_string();
                    job.reason = Some(reason);
                    report.failed += 1;
                }
            }
            store.put_job(&job)?;
        }
        Ok(())
    }
}

/// Runs one job on this thread.
fn execute(providers: &Providers, ready: &Ready) -> Outcome {
    if ready.job.task == HASH {
        return match ready.source.open(&ready.key, 0) {
            Ok(mut stream) => match crate::hash::fingerprint(&mut *stream) {
                Ok(hash) => Outcome::Hashed(hash),
                Err(e) => Outcome::Failed(format!("reading for the hash failed: {e}")),
            },
            Err(e) => Outcome::Failed(format!("opening for the hash failed: {e}")),
        };
    }
    let Some(enricher) = enricher_id(&ready.job.task).and_then(|id| providers.enricher(id)) else {
        return Outcome::Failed(format!("enricher for '{}' is not loaded", ready.job.task));
    };
    let job = enricher::Job {
        id: ready.job.id.to_string(),
        item: ready.reference.clone(),
        device: ready.device.clone(),
        options: Map::new(),
        selector: ready.selector.clone(),
    };
    let mut input = Input::new(Arc::clone(&ready.source), &ready.key, ready.record.clone());
    let version = enricher
        .provider
        .describe()
        .ok()
        .and_then(|i| i.model)
        .map(|m| m.version);
    match enricher.provider.enrich(job, &mut input) {
        Ok(enrichment) => Outcome::Enriched(alloc::boxed::Box::new(enrichment), version),
        Err(e) => Outcome::Failed(format!("'{}' failed: {e}", enricher.info.id)),
    }
}
