//! Lookups: metadata from a provider that is not beside the file (location `online` or `remote`), asked by jobs off
//! the scan, as enrichers are. Each job is one item and one provider (task `metadata:<id>`): queued for new and changed
//! items and for the containers they are in, claimed only by a node asking that provider's service, paced as the
//! provider states ([`Pace`]), waiting as long as the service asks, retried later after a failure and given up after
//! [`Lookups::attempts`].
//!
//! What a lookup finds is linked, read and merged as a paired record is ([`crate::pair`]); the link keeps the match's
//! key, so an item is searched once: it is read again by that key, and searched again only when the provider declares
//! a newer `reader_version` or a person asks.

use alloc::collections::{BTreeSet, VecDeque};
use core::time::Duration;
use std::sync::{Mutex, mpsc};
use std::time::Instant;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Pace};
use areyto_api::kinds::source::Entry;
use areyto_api::models::{Ancestor, EntryRef, ItemRef, Notice, Record};
use areyto_api::{Metadata, SourceAccess, error, names};

use crate::jobs::{Job, LOCAL, priority, state};
use crate::library::Library;
use crate::model::Item;
use crate::nodes::{Needs, Node, now_ms};
use crate::pair::{self, AUTO, MetaLink, link_state};
use crate::registry::Providers;
use crate::store::{LayerWrite, Store};
use crate::{Error, Result};

/// How many members' entries a container's lookup is told of.
pub const MEMBERS: usize = 8;

/// How many candidates a link keeps for a person to choose among.
pub const CANDIDATES: usize = 10;

/// How long a lookup waits when its service says "not now" without saying how long.
pub const BUSY_WAIT: Duration = Duration::from_secs(60);

/// The longest wait a service may ask for: a day.
pub const LONGEST_WAIT: Duration = Duration::from_secs(24 * 3600);

/// The waits before a failed lookup is tried again, by attempt; the last repeats.
pub const RETRIES: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(3600),
    Duration::from_secs(6 * 3600),
];

/// The task of a lookup of `provider`: its layer, `metadata:<id>`.
pub fn task(provider: &str) -> String {
    names::source::of(names::source::METADATA, provider)
}

/// What a lookup does with an item, from the link it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Search: no link, a person asked again, or the provider reads differently since.
    Search,
    /// Read the record the link names, by its key.
    Read,
    /// Nothing: the link waits for a person, or a person said none matches.
    Nothing,
}

/// What a lookup of `version` (the provider's `reader_version`, 0 for none) does with an item linked as `link`.
pub fn plan(link: Option<&MetaLink>, version: u32) -> Plan {
    let Some(link) = link else {
        return Plan::Search;
    };
    if link.locked {
        return if link.state == link_state::LINKED {
            Plan::Read
        } else {
            Plan::Nothing
        };
    }
    if link.state == link_state::SEARCH || link.version.unwrap_or(0) < version {
        return Plan::Search;
    }
    if link.state == link_state::LINKED {
        Plan::Read
    } else {
        Plan::Nothing
    }
}

fn version_of(info: &MetadataInfo) -> u32 {
    info.reader_version.unwrap_or(0)
}

/// The providers asked by lookups that `library` ranks and that cover `item`'s type.
fn lookups_for<'p>(
    providers: &'p Providers,
    library: &Library,
    item: &Item,
) -> Vec<&'p pair::MetadataEntry> {
    pair::ranked(providers, library, item)
        .into_iter()
        .map(|(_, m)| m)
        .filter(|m| pair::deferred(&m.info))
        .collect()
}

/// `item` and the containers it is in, nearest first.
fn with_ancestors(store: &dyn Store, item: Item) -> Result<Vec<Item>> {
    let mut chain = Vec::new();
    let mut next = item.parent.clone();
    chain.push(item);
    // A parent chain is a few levels; the bound only guards against a cycle a damaged catalog could hold.
    while let Some(id) = next.take()
        && chain.len() < 16
    {
        if chain.iter().any(|i| i.id == id) {
            break;
        }
        if let Some(parent) = store.item(&id)? {
            next = parent.parent.clone();
            chain.push(parent);
        }
    }
    Ok(chain)
}

/// The job of a lookup of `provider` on `item`.
fn job(item: &str, provider: &str, priority: i32) -> Job {
    Job {
        item: item.to_string(),
        task: task(provider),
        state: state::QUEUED.to_string(),
        priority,
        needs: Needs {
            service: Some(provider.to_string()),
            ..Needs::default()
        },
        ..Job::default()
    }
}

/// The (item, task) pairs with a job queued, waiting or running.
fn busy(store: &dyn Store) -> Result<BTreeSet<(String, String)>> {
    let mut busy = BTreeSet::new();
    for s in [state::QUEUED, state::WAITING, state::RUNNING] {
        busy.extend(store.jobs(Some(s))?.into_iter().map(|j| (j.item, j.task)));
    }
    Ok(busy)
}

/// Queues the lookups of `items` (new or changed) and of the containers they are in, at `priority`: for each provider
/// `library` ranks that is asked by lookups and covers the item's type, unless its job is already queued or running.
/// A changed item linked before is read again by its key; a container is queued only when it has something to do
/// (no link yet, or a search a person or a newer reader asks for). A part gets none: it is its whole's. Answers how
/// many it queued.
///
/// # Errors
///
/// When the store fails.
pub fn queue(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    items: &[String],
    priority: i32,
) -> Result<usize> {
    let changed = items.iter().map(String::as_str).collect();
    queue_of(store, providers, library, items, &changed, priority)
}

/// Queues the lookups of `items` no provider has been asked about, and of the containers they are in: what a scan
/// found unchanged, when a provider was set up after they were made. An item already linked, waiting for a person or
/// declined is left as it is. Answers how many it queued.
///
/// # Errors
///
/// When the store fails.
pub fn queue_unasked(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    items: &[String],
    priority: i32,
) -> Result<usize> {
    queue_of(store, providers, library, items, &BTreeSet::new(), priority)
}

/// [`queue`] of `items`, of which those in `changed` are read again when they are linked already.
fn queue_of(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    items: &[String],
    changed: &BTreeSet<&str>,
    priority: i32,
) -> Result<usize> {
    if !providers.metadata.iter().any(|m| pair::deferred(&m.info)) {
        return Ok(0);
    }
    let mut busy = busy(store)?;
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for id in items {
        let Some(item) = store.item(id)? else {
            continue;
        };
        if item.part_of.is_some() {
            continue;
        }
        // Containers first: of jobs at one priority, the older is claimed first.
        let mut chain = with_ancestors(store, item)?;
        chain.reverse();
        for target in chain {
            if !seen.insert(target.id.clone()) {
                continue;
            }
            let asked = changed.contains(target.id.as_str());
            let links = store.links(&target.id)?;
            for metadata in lookups_for(providers, library, &target) {
                let id = &metadata.info.id;
                let key = (target.id.clone(), task(id));
                if busy.contains(&key) {
                    continue;
                }
                let link = links.iter().find(|l| l.provider == *id);
                let wanted = match plan(link, version_of(&metadata.info)) {
                    Plan::Search => true,
                    Plan::Read => asked,
                    Plan::Nothing => false,
                };
                if wanted {
                    store.put_job(&job(&target.id, id, priority))?;
                    busy.insert(key);
                    count += 1;
                }
            }
        }
    }
    Ok(count)
}

/// A number a record field holds, as a whole number.
fn whole(value: &Value) -> Option<i64> {
    i64::try_from(value)
        .ok()
        .or_else(|| f64::try_from(value).ok().map(|f| f as i64))
        .or_else(|| {
            <&str>::try_from(value)
                .ok()
                .and_then(|s| s.trim().parse().ok())
        })
}

/// An item's places in its sets, by axis.
fn indexes(item: &Item) -> Map {
    let mut found = Map::new();
    for position in &item.positions {
        if found.get(&position.axis).is_none() {
            found.set(&position.axis, position.index.as_str());
        }
    }
    found
}

/// A container's own index: the index its members hold on the axis named as its kind (a season's number, from its
/// episodes' `season` axis).
fn own_index(store: &dyn Store, container: &Item) -> Result<Map> {
    let mut found = indexes(container);
    if found.get(&container.item_kind).is_none() {
        for member in store.members(&container.id)? {
            if let Some(p) = member
                .positions
                .iter()
                .find(|p| p.axis == container.item_kind)
            {
                found.set(&container.item_kind, p.index.as_str());
                break;
            }
        }
    }
    Ok(found)
}

/// The entries of up to `MEMBERS` of a container's members, the nearest first.
fn member_entries(store: &dyn Store, container: &str) -> Result<Vec<EntryRef>> {
    let mut found = Vec::new();
    let mut waiting = VecDeque::from([container.to_string()]);
    let mut seen = BTreeSet::new();
    while let Some(id) = waiting.pop_front() {
        if found.len() >= MEMBERS || !seen.insert(id.clone()) {
            continue;
        }
        for member in store.members(&id)? {
            if member.part_of.is_some() {
                continue;
            }
            match &member.source {
                Some(source) if found.len() < MEMBERS => found.push(EntryRef {
                    source: source.source.clone(),
                    key: source.key.clone(),
                }),
                Some(_) => {}
                None => waiting.push_back(member.id.clone()),
            }
        }
    }
    Ok(found)
}

/// `item` as a lookup is told of it: its reference with what the catalog calls it, its year, the ids its metadata
/// already gives, its places in its sets, the containers it is in (each with its ids), and for a container the entries
/// of some of its members.
///
/// # Errors
///
/// When the store fails.
pub fn reference(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &Item,
) -> Result<ItemRef> {
    let seen = crate::records::item_record(store, providers, library, item)?;
    let year = seen
        .record
        .fields
        .get(areyto_api::facets::id::YEAR)
        .or_else(|| seen.facts.get(areyto_api::facets::id::YEAR))
        .and_then(whole)
        .and_then(|y| i32::try_from(y).ok());
    let mut reference = ItemRef {
        title: item.title.clone(),
        year,
        ids: seen.record.ids,
        indexes: if item.source.is_some() {
            indexes(item)
        } else {
            own_index(store, item)?
        },
        ..item.reference()
    };
    for parent in with_ancestors(store, item.clone())?.into_iter().skip(1) {
        let record = crate::records::item_record(store, providers, library, &parent)?;
        reference.parents.push(Ancestor {
            id: parent.id.clone(),
            item_kind: parent.item_kind.clone(),
            title: parent.title.clone(),
            ids: record.record.ids,
            indexes: own_index(store, &parent)?,
        });
    }
    if item.source.is_none() {
        reference.members = member_entries(store, &item.id)?;
        if reference.year.is_none() {
            reference.year = item.title.as_deref().and_then(|title| {
                let folders = reference.members.iter().flat_map(|m| m.key.split('/'));
                folders.filter_map(|f| year_after(title, f)).next()
            });
        }
    }
    Ok(reference)
}

/// The year a folder named after `title` gives it: `Title (2007)`. A container has no name of its own to read one from.
fn year_after(title: &str, folder: &str) -> Option<i32> {
    let (name, year) = folder.trim().strip_suffix(')')?.rsplit_once('(')?;
    let words = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    (year.len() == 4 && words(name) == words(title))
        .then(|| year.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::year_after;

    #[test]
    fn a_folder_named_after_a_container_gives_its_year() {
        assert_eq!(year_after("Chuck", "Chuck (2007)"), Some(2007));
        assert_eq!(year_after("Law & Order", "law and order (1990)"), None);
        assert_eq!(year_after("Dr. Who", "Dr Who (2005)"), Some(2005));
        for folder in [
            "Chuck",
            "Chuck (US)",
            "Chuck (20070)",
            "Chuck 2 (2007)",
            "(2007)",
        ] {
            assert_eq!(year_after("Chuck", folder), None, "{folder}");
        }
    }
}

/// What a container lends a lookup: nothing to read, as it has no bytes of its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct Nowhere;

impl SourceAccess for Nowhere {
    fn list_dir(&mut self, key: &str) -> core::result::Result<Vec<Entry>, ProviderError> {
        Err(error::refused(&format!(
            "'{key}': a container has no bytes"
        )))
    }

    fn stat(&mut self, key: &str) -> core::result::Result<Entry, ProviderError> {
        Err(error::refused(&format!(
            "'{key}': a container has no bytes"
        )))
    }

    fn read(
        &mut self,
        key: &str,
        offset: u64,
        dst: &mut [u8],
    ) -> core::result::Result<i64, ProviderError> {
        let _ = (offset, dst);
        Err(error::refused(&format!(
            "'{key}': a container has no bytes"
        )))
    }

    fn write(&mut self, key: &str, bytes: &[u8]) -> core::result::Result<(), ProviderError> {
        let _ = bytes;
        Err(error::refused(&format!("'{key}': a lookup writes nothing")))
    }

    fn xattr(&mut self, key: &str) -> core::result::Result<Map, ProviderError> {
        Err(error::refused(&format!(
            "'{key}': a container has no bytes"
        )))
    }

    fn set_xattr(
        &mut self,
        key: &str,
        name: &str,
        value: &[u8],
    ) -> core::result::Result<(), ProviderError> {
        let _ = (name, value);
        Err(error::refused(&format!("'{key}': a lookup writes nothing")))
    }
}

/// Spaces a provider's calls as its [`Pace`] says, and holds them all while its service asked to wait.
#[derive(Debug)]
pub struct Pacer {
    gap: Duration,
    next: Mutex<(Instant, Instant)>,
}

impl Pacer {
    /// A pacer of `pace`'s calls a second.
    pub fn new(pace: &Pace) -> Pacer {
        let now = Instant::now();
        Pacer {
            gap: Duration::from_secs(1) / pace.per_second.max(1),
            next: Mutex::new((now, now)),
        }
    }

    /// Waits until a call may start, and books its turn.
    pub fn wait(&self) {
        loop {
            let pause = {
                let mut next = self
                    .next
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let now = Instant::now();
                let start = next.0.max(next.1);
                if start <= now {
                    next.0 = now + self.gap;
                    return;
                }
                start - now
            };
            std::thread::sleep(pause);
        }
    }

    /// Holds every call for `wait` from now.
    pub fn hold(&self, wait: Duration) {
        let mut next = self
            .next
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        next.1 = next.1.max(Instant::now() + wait);
    }
}

/// A lookup ready to run on a worker thread.
struct Ready {
    job: Job,
    item: ItemRef,
    link: Option<MetaLink>,
    auto_accept: u8,
    at: Box<dyn SourceAccess>,
    /// Whether a container it is in was linked when it was made ready: what the item was told of them.
    in_linked: bool,
}

/// What a lookup answered.
#[derive(Debug)]
enum Answer {
    /// The link as it is now, and the record read when it is linked.
    Done(MetaLink, Option<Box<Record>>),
    /// Nothing to do: the link waits for a person.
    Nothing,
    /// The service asked to wait; the link found so far, if any.
    Wait(Duration, Option<MetaLink>, String),
    /// It failed; the link found so far, if any.
    Failed(Option<MetaLink>, String),
}

/// What a run of lookups did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookupReport {
    /// Items linked and read.
    pub linked: usize,
    /// Items whose candidates wait for a person, or that nothing was found for.
    pub pending: usize,
    /// Lookups waiting out their service, or a failure, to run again.
    pub waiting: usize,
    /// Lookups given up after their last attempt.
    pub failed: usize,
}

/// Runs lookups as one node: each provider asked by lookups in turn, its queued jobs claimed as a node asking only its
/// service, at its [`Pace`].
#[derive(Debug, Clone)]
pub struct Lookups {
    /// The node it claims as.
    pub node: String,
    /// How long each claim holds a job; renewed every third of it while the job runs.
    pub lease: Duration,
    /// How many times a lookup runs before it is given up as failed.
    pub attempts: u32,
}

impl Default for Lookups {
    fn default() -> Lookups {
        Lookups {
            node: LOCAL.to_string(),
            lease: crate::jobs::LEASE,
            attempts: 6,
        }
    }
}

impl Lookups {
    /// Runs the queued lookups until none this node may run now is left. `libraries` are the catalog's: a job's item is
    /// judged by its library's profile.
    ///
    /// # Errors
    ///
    /// When the store fails; a provider's failure is its job's.
    pub fn run(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        libraries: &[Library],
    ) -> Result<LookupReport> {
        let mut report = LookupReport::default();
        for metadata in providers
            .metadata
            .iter()
            .filter(|m| pair::deferred(&m.info))
        {
            let pace = metadata.info.pace.clone().unwrap_or_default();
            let pacer = Pacer::new(&pace);
            let node = Node {
                id: self.node.clone(),
                services: vec![metadata.info.id.clone()],
                ..Node::default()
            };
            loop {
                let limit = pace.at_once.max(1) as usize * 2;
                let claimed = store.claim(&node, self.lease, limit, true)?;
                if claimed.is_empty() {
                    break;
                }
                let mut wave = Vec::new();
                for job in claimed {
                    match prepare(store, providers, libraries, &job) {
                        Ok(ready) => wave.push(ready),
                        Err(reason) => {
                            self.end(store, job, None, Some(reason), None, &mut report)?;
                        }
                    }
                }
                self.run_wave(
                    store,
                    providers,
                    metadata,
                    &pace,
                    &pacer,
                    wave,
                    libraries,
                    &mut report,
                )?;
            }
        }
        Ok(report)
    }

    /// Runs a wave on `pace.at_once` threads, renewing the claims while they run and writing each answer as it comes.
    #[allow(clippy::too_many_arguments)]
    fn run_wave(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        metadata: &pair::MetadataEntry,
        pace: &Pace,
        pacer: &Pacer,
        wave: Vec<Ready>,
        libraries: &[Library],
        report: &mut LookupReport,
    ) -> Result<()> {
        let mut held: BTreeSet<i64> = wave.iter().map(|r| r.job.id).collect();
        let queue = Mutex::new(VecDeque::from(wave));
        let renew_every = (self.lease / 3).max(Duration::from_millis(10));
        let (send, receive) = mpsc::channel::<(Job, bool, Answer)>();
        let provider = &*metadata.provider;
        let version = version_of(&metadata.info);
        std::thread::scope(|scope| -> Result<()> {
            for _ in 0..pace.at_once.max(1) {
                let (queue, send) = (&queue, send.clone());
                scope.spawn(move || {
                    while let Some(ready) = queue.lock().ok().and_then(|mut q| q.pop_front()) {
                        let (job, in_linked) = (ready.job.clone(), ready.in_linked);
                        let answer = look(provider, version, pacer, ready);
                        if send.send((job, in_linked, answer)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(send);
            let mut due = Instant::now() + renew_every;
            loop {
                let received = receive.recv_timeout(due.saturating_duration_since(Instant::now()));
                if Instant::now() >= due {
                    for id in &held {
                        store.renew(*id, &self.node, self.lease)?;
                    }
                    due = Instant::now() + renew_every;
                }
                match received {
                    Ok((job, in_linked, answer)) => {
                        held.remove(&job.id);
                        self.answer(store, providers, libraries, job, in_linked, answer, report)?;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        })
    }

    /// Writes what a lookup answered, while this node still holds its job; `in_linked` as [`Ready::in_linked`].
    #[allow(clippy::too_many_arguments)]
    fn answer(
        &self,
        store: &mut dyn Store,
        providers: &Providers,
        libraries: &[Library],
        job: Job,
        in_linked: bool,
        answer: Answer,
        report: &mut LookupReport,
    ) -> Result<()> {
        // A claim that lapsed while the job ran is another node's now: its answer is dropped.
        if !store.renew(job.id, &self.node, self.lease)? {
            return Ok(());
        }
        let Some(item) = store.item(&job.item)? else {
            return self.end(store, job, None, None, None, report);
        };
        let library = library_of(libraries, &item);
        match answer {
            Answer::Nothing => self.end(store, job, None, None, None, report),
            Answer::Done(mut link, record) => {
                let linked = link.state == link_state::LINKED;
                // Its container was linked while it was looked up: it was told nothing of that, and `again_below`
                // passed it over as busy.
                let again = !linked
                    && link.candidates.is_empty()
                    && !in_linked
                    && in_a_linked(store, &item, &link.provider)?;
                if again {
                    link.state = link_state::SEARCH.to_string();
                }
                store.put_link(&link)?;
                let mut notices = Vec::new();
                if let Some(record) = record {
                    notices = pair::write(
                        store,
                        providers,
                        &item.id,
                        &pair::layer_of(&link.provider),
                        *record,
                        true,
                    )?;
                    pair::retitle(store, providers, &library, &item.id)?;
                    crate::art::refresh(store, providers, &library, &item.id)?;
                }
                if linked && item.source.is_none() {
                    // A container just matched: its members that found nothing, perhaps for want of it, search again.
                    again_below(store, &item.id, &link.provider)?;
                }
                let reason = (!notices.is_empty()).then(|| {
                    notices
                        .iter()
                        .map(|n| n.text.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                });
                if linked {
                    report.linked += 1;
                } else {
                    report.pending += 1;
                }
                self.end(store, job, None, reason, None, report)?;
                if again {
                    store.put_job(&self::job(&item.id, &link.provider, priority::INGEST))?;
                }
                Ok(())
            }
            Answer::Wait(wait, link, reason) => {
                if let Some(link) = link {
                    store.put_link(&link)?;
                }
                self.end(store, job, None, Some(reason), Some(wait), report)
            }
            Answer::Failed(link, reason) => {
                if let Some(link) = link {
                    store.put_link(&link)?;
                }
                let wait = RETRIES[(job.attempts.max(1) as usize - 1).min(RETRIES.len() - 1)];
                self.end(store, job, Some(()), Some(reason), Some(wait), report)
            }
        }
    }

    /// Ends `job`: done when it neither failed nor waits; queued again after `wait`; failed when it failed on its last
    /// attempt.
    fn end(
        &self,
        store: &mut dyn Store,
        mut job: Job,
        failed: Option<()>,
        reason: Option<String>,
        wait: Option<Duration>,
        report: &mut LookupReport,
    ) -> Result<()> {
        job.reason = reason;
        job.not_before = None;
        match wait {
            Some(_) if failed.is_some() && job.attempts >= self.attempts => {
                job.state = state::FAILED.to_string();
                report.failed += 1;
            }
            Some(wait) => {
                job.state = state::QUEUED.to_string();
                let ms = i64::try_from(wait.min(LONGEST_WAIT).as_millis()).unwrap_or(i64::MAX);
                job.not_before = Some(now_ms().saturating_add(ms));
                report.waiting += 1;
            }
            None if failed.is_some() => {
                job.state = state::FAILED.to_string();
                report.failed += 1;
            }
            None => job.state = state::DONE.to_string(),
        }
        store.finish(&job, &self.node)?;
        Ok(())
    }
}

/// The library holding `item`, from `libraries`; the default one when it is not among them.
fn library_of(libraries: &[Library], item: &Item) -> Library {
    item.library
        .as_ref()
        .and_then(|id| libraries.iter().find(|l| l.id == *id))
        .cloned()
        .unwrap_or_default()
}

/// Whether a container `item` is in, at any height, is linked to `provider`.
fn in_a_linked(store: &dyn Store, item: &Item, provider: &str) -> Result<bool> {
    for container in with_ancestors(store, item.clone())?.into_iter().skip(1) {
        let links = store.links(&container.id)?;
        if links
            .iter()
            .any(|l| l.provider == provider && l.state == link_state::LINKED)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a claimed lookup needs to run, or why it cannot.
fn prepare(
    store: &dyn Store,
    providers: &Providers,
    libraries: &[Library],
    job: &Job,
) -> core::result::Result<Ready, String> {
    let item = store
        .item(&job.item)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("item '{}' is gone", job.item))?;
    let library = library_of(libraries, &item);
    let provider = job
        .task
        .strip_prefix(names::source::METADATA)
        .and_then(|t| t.strip_prefix(':'))
        .ok_or_else(|| format!("'{}' is not a lookup", job.task))?;
    let link = store
        .links(&item.id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|l| l.provider == provider);
    let in_linked = in_a_linked(store, &item, provider).map_err(|e| e.to_string())?;
    let reference = reference(store, providers, &library, &item).map_err(|e| e.to_string())?;
    let at: Box<dyn SourceAccess> = if item.source.is_some() {
        Box::new(pair::access(providers, &item, false).map_err(|e| e.to_string())?)
    } else {
        Box::new(Nowhere)
    };
    Ok(Ready {
        job: job.clone(),
        item: reference,
        link,
        auto_accept: library.metadata.auto_accept,
        at,
        in_linked,
    })
}

/// How long `e` asks to wait, when it says not now.
fn wait_of(e: &ProviderError) -> Option<Duration> {
    match error::retry_after(e) {
        Some(seconds) => Some(Duration::from_secs(seconds)),
        None if error::is_busy(e) => Some(BUSY_WAIT),
        None => None,
    }
}

/// The answer to a failed call: a wait when the service asked for one (every call of the provider held as long), a
/// failure otherwise.
fn refused(
    pacer: &Pacer,
    provider: &str,
    doing: &str,
    e: &ProviderError,
    link: Option<MetaLink>,
) -> Answer {
    match wait_of(e) {
        Some(wait) => {
            pacer.hold(wait.min(LONGEST_WAIT));
            Answer::Wait(
                wait,
                link,
                format!("'{provider}' asked to wait {}s: {e}", wait.as_secs()),
            )
        }
        None => Answer::Failed(link, format!("'{provider}' could not {doing}: {e}")),
    }
}

/// Runs one lookup on this thread.
fn look(provider: &dyn Metadata, version: u32, pacer: &Pacer, mut ready: Ready) -> Answer {
    let id = names::source::of(names::source::METADATA, "");
    let id = ready
        .job
        .task
        .strip_prefix(id.as_str())
        .unwrap_or_default()
        .to_string();
    let link = match plan(ready.link.as_ref(), version) {
        Plan::Nothing => return Answer::Nothing,
        Plan::Read => ready.link.clone().unwrap_or_default(),
        Plan::Search => {
            pacer.wait();
            let mut candidates = match provider.find(ready.item.clone(), &mut *ready.at) {
                Ok(candidates) => candidates,
                Err(e) => return refused(pacer, &id, "search", &e, None),
            };
            candidates.sort_by_key(|c| core::cmp::Reverse(c.confidence));
            candidates.truncate(CANDIDATES);
            let best = candidates.first().cloned().unwrap_or_else(|| Candidate {
                confidence: 0,
                ..Candidate::default()
            });
            let accepted = !best.key.is_empty() && best.confidence >= ready.auto_accept;
            let link = MetaLink {
                item: ready.item.id.clone(),
                provider: id.clone(),
                key: best.key,
                confidence: best.confidence,
                chosen_by: AUTO.to_string(),
                locked: false,
                state: if accepted {
                    link_state::LINKED
                } else {
                    link_state::PENDING
                }
                .to_string(),
                version: Some(version),
                candidates,
            };
            if !accepted {
                return Answer::Done(link, None);
            }
            link
        }
    };
    pacer.wait();
    match provider.read(ready.item.clone(), &link.key, &mut *ready.at) {
        Ok(record) => Answer::Done(link, Some(Box::new(record))),
        Err(e) => refused(pacer, &id, "read", &e, Some(link)),
    }
}

/// Marks for a new search, and queues, the lookups of `provider` on the members below `container` that found nothing:
/// those without a link and those pending with no candidate, none a person chose.
fn again_below(store: &mut dyn Store, container: &str, provider: &str) -> Result<()> {
    let mut below = Vec::new();
    let mut waiting = VecDeque::from([container.to_string()]);
    while let Some(id) = waiting.pop_front() {
        if below.len() > 10_000 {
            break;
        }
        for member in store.members(&id)? {
            if member.part_of.is_some() {
                continue;
            }
            waiting.push_back(member.id.clone());
            below.push(member.id);
        }
    }
    let mut again = Vec::new();
    for id in below {
        let link = store
            .links(&id)?
            .into_iter()
            .find(|l| l.provider == provider);
        match link {
            Some(mut link)
                if !link.locked
                    && link.state == link_state::PENDING
                    && link.candidates.is_empty() =>
            {
                link.state = link_state::SEARCH.to_string();
                store.put_link(&link)?;
                again.push(id);
            }
            None => again.push(id),
            Some(_) => {}
        }
    }
    let busy = busy(store)?;
    for id in again {
        if !busy.contains(&(id.clone(), task(provider))) {
            store.put_job(&job(&id, provider, priority::INGEST))?;
        }
    }
    Ok(())
}

/// The links of `item` to providers asked by lookups, each with its candidates.
///
/// # Errors
///
/// When the store fails.
pub fn matches(store: &dyn Store, providers: &Providers, item: &str) -> Result<Vec<MetaLink>> {
    Ok(store
        .links(item)?
        .into_iter()
        .filter(|l| {
            providers
                .metadata_provider(&l.provider)
                .is_some_and(|m| pair::deferred(&m.info))
        })
        .collect())
}

/// A person's choice among a lookup's candidates for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// This candidate, by its key: linked, locked, and read by the job queued.
    Candidate(String),
    /// None of them: nothing is linked and what the provider said goes; it is not searched again unless asked.
    None,
    /// Search again, as for a new item.
    Again,
}

/// `person` (`person:<id>`) chooses for `item` among `provider`'s candidates. A candidate must be one the lookup found.
/// Answers the link as it is now; a lookup is queued at a person's priority where one is needed.
///
/// # Errors
///
/// `Error::NotFound` for an unknown item, a provider not asked by lookups, or an item it was never asked about;
/// `Error::Invalid` for a key that is not among its candidates; when the store fails.
pub fn choose(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
    provider: &str,
    choice: &Choice,
    person: &str,
) -> Result<MetaLink> {
    if store.item(item)?.is_none() {
        return Err(Error::NotFound(format!("item '{item}'")));
    }
    if !providers
        .metadata_provider(provider)
        .is_some_and(|m| pair::deferred(&m.info))
    {
        return Err(Error::NotFound(format!("lookup provider '{provider}'")));
    }
    let mut link = store
        .links(item)?
        .into_iter()
        .find(|l| l.provider == provider)
        .ok_or_else(|| Error::NotFound(format!("a match of '{item}' from '{provider}'")))?;
    match choice {
        Choice::Candidate(key) => {
            let candidate = link
                .candidates
                .iter()
                .find(|c| c.key == *key)
                .cloned()
                .ok_or_else(|| {
                    Error::Invalid(format!("'{key}' is not a candidate of '{provider}'"))
                })?;
            link.key = candidate.key;
            link.confidence = candidate.confidence;
            link.state = link_state::LINKED.to_string();
            link.locked = true;
        }
        Choice::None => {
            link.state = link_state::DECLINED.to_string();
            link.locked = true;
            store.write_record(
                item,
                &pair::layer_of(provider),
                &LayerWrite {
                    record: None,
                    parts: Some(Vec::new()),
                    ..LayerWrite::default()
                },
            )?;
            pair::retitle(store, providers, library, item)?;
            crate::art::refresh(store, providers, library, item)?;
        }
        Choice::Again => {
            link.state = link_state::SEARCH.to_string();
            link.locked = false;
        }
    }
    link.chosen_by = person.to_string();
    store.put_link(&link)?;
    if link.state != link_state::DECLINED
        && !busy(store)?.contains(&(item.to_string(), task(provider)))
    {
        store.put_job(&job(item, provider, priority::PERSON))?;
    }
    Ok(link)
}

/// The notices the providers' terms ask to show, each once, by provider: `(provider id, notice)`.
pub fn notices(providers: &Providers) -> Vec<(String, Notice)> {
    providers
        .metadata
        .iter()
        .flat_map(|m| {
            m.info
                .notices
                .iter()
                .map(|n| (m.info.id.clone(), n.clone()))
        })
        .collect()
}

/// Whether `job` is a lookup.
pub fn is_lookup(job: &Job) -> bool {
    job.needs.service.is_some()
}
