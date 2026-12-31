//! Enrichment jobs and the content hash: queued per item, run on the devices the compute profile allows, each
//! device at its concurrency, an enricher after those it requires.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Instant;

use areyto_api::guatiao::{FromValue, Map, Schema, ToValue};
use areyto_api::kinds::enricher::{self, Applies, Enrichment};
use areyto_api::{Source, formats, names};

use crate::Result;
use crate::access::{Input, Unmet};
use crate::forms::{Forms, NoForms, Subject};
use crate::library::Library;
use crate::model::Item;
use crate::nodes::{Needs, Node};
use crate::profile::ComputeProfile;
use crate::registry::Providers;
use crate::store::{LayerWrite, Store};

/// The task that fills an item's content hash. An enricher's task is its layer, `enricher:<id>`.
pub const HASH: &str = "hash";

/// A job's states.
pub mod state {
    /// Waiting to run: nothing it requires is queued, running or waiting.
    pub const QUEUED: &str = "queued";
    /// Waiting for a task of its item it requires, queued, running or waiting itself; queued once none is. No claim
    /// takes it.
    pub const WAITING: &str = "waiting";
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
    /// What a node must have to run it.
    #[map(default)]
    pub needs: Needs,
    /// The tasks of the same item that must end before it runs: while a job of one is queued, running or waiting,
    /// this one is [`state::WAITING`].
    #[map(default)]
    pub requires: Vec<String>,
    /// The node that holds it while it runs, and ran it once it ends.
    pub node: Option<String>,
    /// When its claim lapses unless renewed, milliseconds since the Unix epoch.
    pub lease_until: Option<i64>,
    /// Not claimed before this, milliseconds since the Unix epoch: a lookup waiting out a service that asked it to,
    /// or a failure retried later.
    pub not_before: Option<i64>,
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
    /// For an enricher that reads a form.
    subject: Option<Subject>,
}

/// What running a job answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// What the enricher found, and its model's version when it has a model.
    Enriched(alloc::boxed::Box<Enrichment>, Option<String>),
    /// The content fingerprint ([`crate::hash::fingerprint`]).
    Hashed(String),
    /// Why it failed.
    Failed(String),
    /// Why nothing here can do it: the job is blocked until the providers are built again.
    Blocked(String),
    /// Why it could not be done now, and how long to leave it.
    Later(String, Duration),
}

/// A claimed job as a node that has no catalog runs it: the job, the item as its enricher sees it, and where the
/// bytes are.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Work {
    /// The job, as claimed.
    pub job: Job,
    /// The item as the enricher sees it.
    pub item: areyto_api::models::ItemRef,
    /// Its record (an `ItemRecord` map).
    pub record: Map,
    /// For a part, the slice of its whole it is.
    pub selector: Option<areyto_api::facets::Selector>,
    /// The source its bytes are read from.
    pub source: String,
    /// The entry of that source.
    pub key: String,
    /// The item whose bytes are that entry whole: the item itself, or the whole a part is cut from.
    pub bytes: String,
}

/// What a node elsewhere needs to run `job`: the item's record as [`crate::records::item_record`] gives it, its
/// metadata merged in the default profile's order.
///
/// # Errors
///
/// [`crate::Error::NotFound`] when the item, its bytes or its whole are gone; when the store fails.
pub fn describe(store: &dyn Store, providers: &Providers, job: &Job) -> Result<Work> {
    use crate::Error;
    let item = store
        .item(&job.item)?
        .ok_or_else(|| Error::NotFound(format!("item '{}'", job.item)))?;
    let reference = item
        .source
        .clone()
        .ok_or_else(|| Error::NotFound(format!("the bytes of '{}'", item.id)))?;
    let mut bytes = item.id.clone();
    let mut at = item.clone();
    while at.part_of.is_some() {
        let parent = at.parent.clone().unwrap_or_default();
        at = store
            .item(&parent)?
            .ok_or_else(|| Error::NotFound(format!("the whole '{parent}' of '{}'", at.id)))?;
        bytes = at.id.clone();
    }
    let record = crate::records::item_record(store, providers, &Library::default(), &item)?
        .to_map()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(Work {
        job: job.clone(),
        item: item.reference(),
        record,
        selector: item.part_of.map(|p| p.selector),
        source: reference.source,
        key: reference.key,
        bytes,
    })
}

/// Queues `task` (an enricher's layer) again at idle priority for each of `items` it ran on: its done job marked stale,
/// and the layer too, as [`Scheduler::refresh_models`] does for a model replaced. Answers how many it queued.
///
/// # Errors
///
/// When the store fails.
pub fn requeue(
    store: &mut dyn Store,
    providers: &Providers,
    task: &str,
    items: &[String],
) -> Result<usize> {
    if items.is_empty() {
        return Ok(0);
    }
    let mut count = 0;
    for mut job in store.jobs(Some(state::DONE))? {
        if job.task != task || !items.contains(&job.item) {
            continue;
        }
        job.state = state::STALE.to_string();
        store.put_job(&job)?;
        store.set_stale(&job.item, task, true)?;
        let Some(item) = store.item(&job.item)? else {
            continue;
        };
        store.put_job(&Scheduler::queued(
            providers,
            &item,
            task.to_string(),
            priority::IDLE,
        ))?;
        count += 1;
    }
    Ok(count)
}

/// Queues again each blocked job that is still the last of its task on its item: the providers may do it now. One
/// that still cannot run is blocked again. Answers how many it queued.
///
/// # Errors
///
/// When the store fails.
pub fn reconsider(store: &mut dyn Store, providers: &Providers) -> Result<usize> {
    let blocked = store.jobs(Some(state::BLOCKED))?;
    if blocked.is_empty() {
        return Ok(0);
    }
    let mut last: BTreeMap<(String, String), i64> = BTreeMap::new();
    for job in store.jobs(None)? {
        let id = last.entry((job.item, job.task)).or_default();
        *id = (*id).max(job.id);
    }
    let mut count = 0;
    for mut job in blocked {
        let loaded = enricher_id(&job.task).is_none_or(|id| providers.enricher(id).is_some());
        if !loaded || last.get(&(job.item.clone(), job.task.clone())) != Some(&job.id) {
            continue;
        }
        job.state = state::QUEUED.to_string();
        job.reason = None;
        job.node = None;
        store.put_job(&job)?;
        count += 1;
    }
    Ok(count)
}

/// How long a claim holds a job before another node may take it, unless renewed.
pub const LEASE: Duration = Duration::from_secs(60);

/// The node id of a scheduler made with [`Scheduler::new`]: the process the catalog belongs to.
pub const LOCAL: &str = "local";

/// Queues and runs jobs under one compute profile, as one node of the catalog.
#[derive(Debug, Clone)]
pub struct Scheduler {
    /// Where and how much may run.
    pub profile: ComputeProfile,
    /// The node it claims as. Its devices, when empty, are the profile's; the registered sources are added to its
    /// own when it claims.
    pub node: Node,
    /// How long each claim holds a job; renewed every third of it while the job runs.
    pub lease: Duration,
    /// Who makes the forms its jobs ask.
    pub forms: Arc<dyn Forms>,
}

impl Default for Scheduler {
    fn default() -> Scheduler {
        Scheduler::new(ComputeProfile::default())
    }
}

impl Scheduler {
    /// A scheduler for `profile`, as the node [`LOCAL`] with a [`LEASE`].
    pub fn new(profile: ComputeProfile) -> Scheduler {
        Scheduler {
            profile,
            node: Node {
                id: LOCAL.to_string(),
                ..Node::default()
            },
            lease: LEASE,
            forms: Arc::new(NoForms),
        }
    }

    /// The node as it claims: its devices (the profile's when it names none) and every registered source.
    pub fn claiming_node(&self, providers: &Providers) -> Node {
        let mut node = self.node.clone();
        if node.devices.is_empty() {
            node.devices.clone_from(&self.profile.devices);
        }
        for (id, _) in &providers.sources {
            if !node.sources.contains(id) {
                node.sources.push(id.clone());
            }
        }
        node
    }

    /// The job for `task` on `item`, with what a node needs to run it and the tasks it waits for.
    fn queued(providers: &Providers, item: &Item, task: String, priority: i32) -> Job {
        let (devices, requires) = if task == HASH {
            (vec![names::compute::CPU.to_string()], Vec::new())
        } else {
            enricher_id(&task)
                .and_then(|id| providers.enricher(id))
                .map(|e| {
                    let requires = e
                        .info
                        .requires
                        .iter()
                        .map(|r| names::source::of(names::source::ENRICHER, r))
                        .collect();
                    (e.info.compute.clone(), requires)
                })
                .unwrap_or_default()
        };
        Job {
            item: item.id.clone(),
            task,
            state: state::QUEUED.to_string(),
            priority,
            needs: Needs {
                devices,
                source: item.source.as_ref().map(|s| s.source.clone()),
                ..Needs::default()
            },
            requires,
            ..Job::default()
        }
    }

    /// Queues the hash and every `ingest` enricher that applies, for each of `items` with bytes, unless that job is
    /// already queued or waiting; a part gets its enrichers and no hash. Answers how many it queued, waiting ones
    /// included.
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
        let mut queued: BTreeSet<(String, String)> = BTreeSet::new();
        for pending in [state::QUEUED, state::WAITING] {
            queued.extend(
                store
                    .jobs(Some(pending))?
                    .into_iter()
                    .map(|j| (j.item, j.task)),
            );
        }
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
                store.put_job(&Self::queued(providers, &item, task, priority::INGEST))?;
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
                let Some(item) = store.item(&job.item)? else {
                    continue;
                };
                store.put_job(&Self::queued(
                    providers,
                    &item,
                    task.clone(),
                    priority::IDLE,
                ))?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Runs the queued jobs this node can run (idle ones only when `idle`), claiming them from the store so another
    /// node never runs one twice: highest priority first, a job whose enricher requires another after that one's job
    /// for the same item. Parts an enricher reports are written, and the jobs queued for the new ones run in the same
    /// call.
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

    /// Claims and runs until nothing this node can run is left.
    fn run_queued(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        idle: bool,
        report: &mut RunReport,
        new_parts: &mut Vec<String>,
    ) -> Result<()> {
        let node = self.claiming_node(providers);
        self.block_unrunnable(store, &node, idle, report)?;
        loop {
            // A few rounds of what it runs at once, never the whole queue: other nodes find work, renewals stay few,
            // and each batch still fills every worker of every device.
            let limit = node
                .devices
                .iter()
                .map(|d| d.concurrency.max(1) as usize)
                .sum::<usize>()
                .max(1)
                * 4;
            let claimed = store.claim(&node, self.lease, limit, idle)?;
            if claimed.is_empty() {
                break;
            }
            let mut wave = Vec::new();
            for mut job in claimed {
                match self.prepare(&*store, providers, &job) {
                    Ok(ready) => wave.push(ready),
                    Err((to, reason)) => {
                        job.state = to.to_string();
                        job.reason = Some(reason);
                        if store.finish(&job, &node.id)? {
                            if to == state::BLOCKED {
                                report.blocked += 1;
                            } else {
                                report.failed += 1;
                            }
                        }
                    }
                }
            }
            self.run_wave(store, providers, &node, wave, report, new_parts)?;
        }
        // Jobs whose `requires` form a cycle for one item wait on each other for ever: they fail. Each is waiting, so
        // the waiting jobs are all there is to read; none can be claimed, so no other node holds one.
        let waiting: Vec<Job> = store
            .jobs(Some(state::WAITING))?
            .into_iter()
            .filter(|j| idle || j.priority > priority::IDLE)
            .collect();
        for mut job in cyclic(waiting) {
            job.state = state::FAILED.to_string();
            job.reason = Some("its enrichers require each other".to_string());
            store.put_job(&job)?;
            report.failed += 1;
        }
        Ok(())
    }

    /// Blocks the queued and waiting jobs that need a device neither this node nor any other recorded node has: read
    /// by what they need, so only the jobs of a need nobody meets are read.
    fn block_unrunnable(
        &self,
        store: &mut dyn Store,
        node: &Node,
        idle: bool,
        report: &mut RunReport,
    ) -> Result<()> {
        let others: Vec<Node> = store
            .nodes()?
            .into_iter()
            .filter(|n| n.id != node.id)
            .collect();
        // Waiting ones first: blocking a job only ever releases those waiting for it into the queue, read next.
        for pending in [state::WAITING, state::QUEUED] {
            for needs in store.job_needs(pending, idle)? {
                if node.has_device(&needs) || others.iter().any(|n| n.has_device(&needs)) {
                    continue;
                }
                for mut job in store.jobs_needing(pending, &needs, idle)? {
                    job.state = state::BLOCKED.to_string();
                    job.reason = Some(format!(
                        "compute profile '{}' has no device for {}",
                        self.profile.name,
                        job.needs.devices.join(", ")
                    ));
                    store.put_job(&job)?;
                    report.blocked += 1;
                }
            }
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
        let device = self.device_for(providers, &job.task)?;
        let record = crate::records::item_record(store, providers, &Library::default(), &item)
            .map_err(|e| failed(e.to_string()))?
            .to_map()
            .map_err(|e| failed(e.to_string()))?;
        let subject = if form_asked(providers, &job.task).is_some() {
            Some(Subject::read(store, &item).map_err(|e| failed(e.to_string()))?)
        } else {
            None
        };
        Ok(Ready {
            job: job.clone(),
            device,
            source: Arc::clone(&source.provider),
            key: reference.key,
            reference: item.reference(),
            record,
            selector: item.part_of.map(|p| p.selector),
            subject,
        })
    }

    /// The device `task` runs on here, or the state its job ends in and why.
    fn device_for(
        &self,
        providers: &Providers,
        task: &str,
    ) -> core::result::Result<String, (&'static str, String)> {
        let failed = |reason: String| (state::FAILED, reason);
        let compute = if task == HASH {
            vec![names::compute::CPU.to_string()]
        } else {
            let id = enricher_id(task).ok_or_else(|| failed(format!("unknown task '{task}'")))?;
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
        Ok(device.device.clone())
    }

    /// The device `work` runs on here.
    ///
    /// # Errors
    ///
    /// Why this node cannot run it: its enricher is not loaded, its profile has no device for it, or it sends content
    /// the profile keeps.
    pub fn device_for_work(
        &self,
        providers: &Providers,
        work: &Work,
    ) -> core::result::Result<String, String> {
        self.device_for(providers, &work.job.task)
            .map_err(|(_, why)| why)
    }

    /// Runs `work` on this thread, reading its bytes from `source` (the source it names, or one serving that item's
    /// bytes whole).
    pub fn execute_work(
        &self,
        providers: &Providers,
        work: &Work,
        source: Arc<dyn Source>,
    ) -> Outcome {
        let device = match self.device_for(providers, &work.job.task) {
            Ok(device) => device,
            Err((_, why)) => return Outcome::Failed(why),
        };
        let ready = Ready {
            job: work.job.clone(),
            device,
            source,
            key: work.key.clone(),
            reference: work.item.clone(),
            record: work.record.clone(),
            selector: work.selector.clone(),
            subject: form_asked(providers, &work.job.task).map(|_| Subject {
                item: Item {
                    id: work.item.id.clone(),
                    ..Item::default()
                },
                ..Subject::default()
            }),
        };
        execute(providers, &ready, &self.forms)
    }

    /// Writes what job `id` answered when `node` still holds its claim: `None` when it does not (the answer is
    /// dropped), else the [`state`] the job is left in, with the ids of the parts it added. An [`Outcome::Later`]
    /// queues it again, not claimed before its wait passes.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn accept(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        node: &str,
        id: i64,
        outcome: Outcome,
    ) -> Result<Option<(&'static str, Vec<String>)>> {
        // A claim that lapsed while the job ran is another node's now: its answer is dropped.
        if !store.renew(id, node, self.lease)? {
            return Ok(None);
        }
        let Some(mut job) = store.job(id)? else {
            return Ok(None);
        };
        let mut new_parts = Vec::new();
        if store.item(&job.item)?.is_none() {
            // A part its whole's rerun no longer reports went while its job ran: its job went with it.
            return Ok(Some((state::FAILED, new_parts)));
        }
        let ended = match outcome {
            Outcome::Enriched(mut enrichment, version) => {
                crate::geocode::name_layer(providers, &mut enrichment);
                let (parts, mut notices) = crate::parts::prepare(
                    store,
                    providers,
                    &job.item,
                    &job.task,
                    &enrichment.parts,
                )?;
                let write = LayerWrite {
                    record: None,
                    layer: *enrichment,
                    parts,
                };
                let (new, more) = store.write_record(&job.item, &job.task, &write)?;
                notices.extend(more);
                new_parts.extend(new);
                if !notices.is_empty() {
                    let texts: Vec<&str> = notices.iter().map(|n| n.text.as_str()).collect();
                    job.reason = Some(texts.join("; "));
                }
                job.model_version = version;
                state::DONE
            }
            Outcome::Hashed(hash) => {
                if let Some(mut item) = store.item(&job.item)? {
                    item.hash = Some(hash);
                    store.put_item(&item)?;
                }
                state::DONE
            }
            Outcome::Failed(reason) => {
                job.reason = Some(reason);
                state::FAILED
            }
            Outcome::Blocked(reason) => {
                job.reason = Some(reason);
                state::BLOCKED
            }
            Outcome::Later(reason, wait) => {
                job.reason = Some(reason);
                let wait = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
                job.not_before = Some(crate::nodes::now_ms().saturating_add(wait));
                state::QUEUED
            }
        };
        job.state = ended.to_string();
        Ok(store.finish(&job, node)?.then_some((ended, new_parts)))
    }

    /// Runs claimed jobs: each device's on as many workers as its concurrency. Their claims are renewed while they
    /// run; each answer is written only while `node` still holds its job.
    fn run_wave(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        node: &Node,
        wave: Vec<Ready>,
        report: &mut RunReport,
        new_parts: &mut Vec<String>,
    ) -> Result<()> {
        let mut by_device: Vec<(String, u32, VecDeque<Ready>)> = Vec::new();
        let mut held: BTreeSet<i64> = BTreeSet::new();
        for mut ready in wave {
            ready.job.device = Some(ready.device.clone());
            held.insert(ready.job.id);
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
        let renew_every = (self.lease / 3).max(Duration::from_millis(10));
        let (send, receive) = mpsc::channel::<(Job, Outcome)>();
        let forms = &self.forms;
        std::thread::scope(|scope| -> Result<()> {
            for (_, concurrency, queue) in by_device {
                let queue = Arc::new(Mutex::new(queue));
                for _ in 0..concurrency {
                    let (queue, send) = (Arc::clone(&queue), send.clone());
                    scope.spawn(move || {
                        while let Some(ready) = queue.lock().ok().and_then(|mut q| q.pop_front()) {
                            let outcome = execute(providers, &ready, forms);
                            if send.send((ready.job, outcome)).is_err() {
                                return;
                            }
                        }
                    });
                }
            }
            drop(send);
            // Renewed on a deadline, not only when no answer comes: quick answers must not starve a long job's claim.
            let mut due = Instant::now() + renew_every;
            loop {
                let received = receive.recv_timeout(due.saturating_duration_since(Instant::now()));
                if Instant::now() >= due {
                    for id in &held {
                        store.renew(*id, &node.id, self.lease)?;
                    }
                    due = Instant::now() + renew_every;
                }
                match received {
                    Ok((job, outcome)) => {
                        held.remove(&job.id);
                        self.write_outcome(
                            store, providers, node, job, outcome, report, new_parts,
                        )?;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        })
    }

    /// Writes what a job answered, when `node` still holds it.
    #[allow(clippy::too_many_arguments)]
    fn write_outcome(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        node: &Node,
        job: Job,
        outcome: Outcome,
        report: &mut RunReport,
        new_parts: &mut Vec<String>,
    ) -> Result<()> {
        if let Some((ended, parts)) = self.accept(store, providers, &node.id, job.id, outcome)? {
            new_parts.extend(parts);
            match ended {
                state::DONE => report.done += 1,
                state::FAILED => report.failed += 1,
                state::BLOCKED => report.blocked += 1,
                _ => {}
            }
        }
        Ok(())
    }
}

/// The jobs on a cycle of `requires` among `queued` jobs of the same item.
fn cyclic(queued: Vec<Job>) -> Vec<Job> {
    let index: alloc::collections::BTreeMap<(String, String), usize> = queued
        .iter()
        .enumerate()
        .map(|(i, j)| ((j.item.clone(), j.task.clone()), i))
        .collect();
    let edges: Vec<Vec<usize>> = queued
        .iter()
        .map(|j| {
            j.requires
                .iter()
                .filter_map(|r| index.get(&(j.item.clone(), r.clone())).copied())
                .collect()
        })
        .collect();
    // A job is on a cycle when it can reach itself.
    let reaches_itself = |start: usize| {
        let mut seen = BTreeSet::new();
        let mut stack = edges[start].clone();
        while let Some(at) = stack.pop() {
            if at == start {
                return true;
            }
            if seen.insert(at) {
                stack.extend(edges[at].iter().copied());
            }
        }
        false
    };
    let on_cycle: Vec<bool> = (0..queued.len()).map(reaches_itself).collect();
    queued
        .into_iter()
        .zip(on_cycle)
        .filter_map(|(j, c)| c.then_some(j))
        .collect()
}

/// How long a job whose form could not be made now is left, when nobody said.
const AGAIN: Duration = Duration::from_secs(60);

/// The format `task`'s enricher asks its item in, when it reads one.
pub fn form_asked<'a>(providers: &'a Providers, task: &str) -> Option<&'a str> {
    enricher_id(task)
        .and_then(|id| providers.enricher(id))
        .map(|e| e.info.input.as_str())
        .filter(|input| input.contains('/'))
}

/// Runs one job on this thread.
fn execute(providers: &Providers, ready: &Ready, forms: &Arc<dyn Forms>) -> Outcome {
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
    if let Some(subject) = &ready.subject {
        input = input.with_forms(Arc::clone(forms), subject.clone());
    }
    let version = enricher
        .provider
        .describe()
        .ok()
        .and_then(|i| i.model)
        .map(|m| m.version);
    match enricher.provider.enrich(job, &mut input) {
        Ok(enrichment) => Outcome::Enriched(alloc::boxed::Box::new(enrichment), version),
        Err(e) => match input.unmet() {
            Some(Unmet::Nothing(why)) => Outcome::Blocked(why),
            Some(Unmet::Later(why, wait)) => Outcome::Later(why, wait.unwrap_or(AGAIN)),
            None => Outcome::Failed(format!("'{}' failed: {e}", enricher.info.id)),
        },
    }
}
