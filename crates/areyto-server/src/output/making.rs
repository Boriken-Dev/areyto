//! Starts and joins makings, and keeps provider calls off the request and scheduling threads.
//!
//! A making runs a bounded way ahead of who watches
//! it, ends when nobody asks and makes room after a quiet spell. Who goes elsewhere in a rendition, or to another
//! rendition not played with it, leaves its making at once: two of a large film are more than a node may hold.

use alloc::sync::Arc;
use core::panic::AssertUnwindSafe;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::collections::HashMap;
use std::panic::catch_unwind;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::Instant;

extern crate alloc;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{Lent, Making, Next, Output, OutputItem};
use cibucan::Signal;
use cibucan::outlet::Piece;

use super::{digest, lock};
use crate::convert::cache::Cache;
use crate::signins::{Clock, system_clock};

use crate::error::ApiError;

/// The most bytes of one piece, or of a rendition's start.
pub(super) const MAX_BYTES: usize = 256 * 1024 * 1024;
/// The most pieces made past the furthest asked for, whatever their lengths say.
const AHEAD_PIECES: usize = 256;
/// How far ahead of the last piece asked for a making runs, in milliseconds of the item.
const AHEAD_MS: u64 = 30_000;
/// How long after its last request a making ends.
const IDLE_S: u64 = 30;
/// How long a making without a request gets to keep its place.
const ROOM_S: u64 = 10;
/// Pieces a making can be behind before seeking begins another.
const REACH: usize = 3;
/// How long a request waits for a piece.
const WAIT: Duration = Duration::from_secs(60);
/// How long a request waits for a call of a making that ended to answer.
const SETTLE: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(IDLE_S);
const ROOM: Duration = Duration::from_secs(ROOM_S);

pub(crate) type Loan = Arc<dyn Fn() -> Object<dyn Lent> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Job {
    /// What the rendition's pieces are kept under.
    pub(crate) cache_key: String,
    /// What the offer's renditions share.
    pub(crate) group: String,
    /// The renditions of the offer that are played with this one, not instead of it.
    pub(crate) beside: Vec<String>,
    pub(crate) provider: String,
    pub(crate) output: Arc<dyn Output>,
    pub(crate) item: OutputItem,
    pub(crate) key: String,
    pub(crate) rendition: String,
    pub(crate) lent: Loan,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) varies: bool,
}

/// What is asked of a rendition: its start, or the piece at a place in its list.
#[derive(Clone, Copy)]
pub(crate) enum PieceRequest {
    Start,
    Piece(usize),
}

impl PieceRequest {
    fn slot(self, pieces: &[Piece]) -> u128 {
        match self {
            Self::Start => 0,
            Self::Piece(at) => piece_slot(pieces[at].number),
        }
    }

    fn first(self) -> usize {
        match self {
            Self::Start => 0,
            Self::Piece(at) => at,
        }
    }
}

fn piece_slot(number: u64) -> u128 {
    u128::from(number) + 1
}

/// Somebody who asks for pieces.
pub(crate) struct Viewer {
    /// Their session, else their ticket: one player, which goes from place to place.
    pub(crate) who: String,
    /// Their session, else their account: whose places are freed when another item is begun.
    pub(crate) owner: String,
    pub(crate) item: String,
    /// A job: it takes a free place only, and gives it up to a person who finds none.
    pub(crate) behind: bool,
}

pub(crate) struct Makings {
    cache: Arc<Cache>,
    limit: usize,
    timeout: Duration,
    running: Mutex<Running>,
    clock: Arc<RwLock<Clock>>,
}

impl core::fmt::Debug for Makings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Makings")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Running {
    live: Vec<Live>,
    workers: Vec<(Arc<Shared>, JoinHandle<()>)>,
}

/// One who watches a making.
struct Watch {
    owner: String,
    /// Whether the last piece they asked was of another rendition.
    away: bool,
    behind: bool,
}

struct Live {
    item: String,
    key: String,
    group: String,
    rendition: String,
    provider: String,
    listed_from: u64,
    listed_len: usize,
    first: usize,
    viewers: HashMap<String, Watch>,
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<Progress>,
    changed: Condvar,
    wake: AtomicU64,
    worker: OnceLock<std::thread::Thread>,
    clock: Arc<RwLock<Clock>>,
}

/// How a making ended.
enum End {
    /// It made all it was to.
    Done,
    /// Its provider failed, in words.
    Failed(String),
    /// The node ended it: nobody wanted it, or its place was wanted.
    Dropped,
    /// The request's entire wait elapsed without the provider answering.
    TimedOut,
}

struct Progress {
    /// When the making began, or last made something.
    moved: Instant,
    /// The place of the next piece to be made.
    next: usize,
    /// The furthest place asked for.
    wanted: usize,
    asked: i64,
    waiters: usize,
    /// Whether the start was made.
    start: bool,
    /// Whether a call of the provider's has not answered.
    calling: bool,
    /// All viewers have gone on to a different rendition.
    away: bool,
    end: Option<End>,
}

impl Shared {
    fn new(first: usize, clock: Arc<RwLock<Clock>>) -> Self {
        let asked = clock.read().unwrap_or_else(PoisonError::into_inner)();
        Self {
            state: Mutex::new(Progress {
                moved: Instant::now(),
                next: first,
                wanted: first,
                asked,
                waiters: 0,
                start: false,
                calling: false,
                away: false,
                end: None,
            }),
            changed: Condvar::new(),
            wake: AtomicU64::new(0),
            worker: OnceLock::new(),
            clock,
        }
    }

    fn now(&self) -> i64 {
        self.clock.read().unwrap_or_else(PoisonError::into_inner)()
    }

    fn since(&self, asked: i64) -> Duration {
        Duration::from_secs(u64::try_from(self.now().saturating_sub(asked)).unwrap_or_default())
    }

    fn poke(&self) {
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }

    fn finish(&self, end: End) {
        let mut state = lock(&self.state);
        if state.end.is_none() {
            state.end = Some(end);
        }
        self.changed.notify_all();
        self.poke();
    }
}

struct Wake(Arc<Shared>);

impl Signal for Wake {
    fn wake(&self) {
        self.0.wake.fetch_add(1, Ordering::Release);
        self.0.poke();
    }
}

fn cache_key(key: &str, first: u64, varies: bool) -> String {
    if varies {
        digest(&[key, &first.to_string()])
    } else {
        key.to_string()
    }
}

impl Makings {
    pub(crate) fn new(cache: Arc<Cache>, limit: Option<u32>) -> Self {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            cache,
            limit: capacity(limit, processors),
            timeout: WAIT,
            running: Mutex::default(),
            clock: Arc::new(RwLock::new(system_clock())),
        }
    }

    pub(crate) fn set_clock(&self, clock: Clock) {
        *self.clock.write().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    pub(crate) fn running(&self) -> usize {
        let mut running = lock(&self.running);
        running.reap();
        running.active()
    }

    /// `owner` begins `item`: what they watched of any other is left at once.
    pub(crate) fn visit(&self, owner: &str, item: &str) {
        let mut running = lock(&self.running);
        for live in &mut running.live {
            if live.item == item {
                continue;
            }
            let left: Vec<String> = live
                .viewers
                .iter()
                .filter(|(_, watch)| watch.owner == owner)
                .map(|(who, _)| who.clone())
                .collect();
            for who in left {
                live.leave(&who);
            }
        }
        running.reap();
    }

    /// `who` is done watching.
    pub(crate) fn leave(&self, who: &str) {
        let mut running = lock(&self.running);
        for live in &mut running.live {
            if live.viewers.contains_key(who) {
                live.leave(who);
            }
        }
        running.reap();
    }

    /// The bytes asked for: kept, or waited for from the making that reaches them, or from one begun there.
    ///
    /// It blocks: never call it on an async worker.
    pub(crate) fn get(
        &self,
        job: Job,
        request: PieceRequest,
        viewer: &Viewer,
        started: Instant,
    ) -> Result<Vec<u8>, ApiError> {
        let wanted = request.first();
        let slot = request.slot(&job.pieces);
        let first_key = cache_key(&job.cache_key, job.pieces[wanted].number, job.varies);
        // A rendition's start is asked beside its pieces: it moves nobody.
        let moves = matches!(request, PieceRequest::Piece(_));
        let deadline = started + self.timeout;
        loop {
            let (shared, key, first) = {
                let mut running = lock(&self.running);
                running.reap();
                if let Some(at) = running.reaching(&self.cache, &job, request, viewer) {
                    // Only a making that runs draws its viewer from others: what is merely kept moves nobody.
                    if moves && lock(&running.live[at].shared.state).end.is_none() {
                        running.relocate(viewer, &job, Some(at));
                    }
                    let live = &mut running.live[at];
                    live.watch(viewer);
                    let key = cache_key(&live.key, job.pieces[live.first].number, job.varies);
                    let mut state = lock(&live.shared.state);
                    state.waiters += 1;
                    if moves && state.end.is_none() {
                        state.wanted = state.wanted.max(wanted);
                    }
                    // A failure is told for a while and then tried again, however often it is asked.
                    if matches!(state.end, None | Some(End::Done)) {
                        state.asked = live.shared.now();
                    }
                    live.shared.changed.notify_all();
                    live.shared.poke();
                    (Arc::clone(&live.shared), key, live.first)
                } else if self.cache.has(&first_key, slot) {
                    drop(running);
                    if let Some(bytes) = self.cache.get(&first_key, slot) {
                        return Ok(bytes);
                    }
                    if Instant::now() >= deadline {
                        return Err(ApiError::Busy(1));
                    }
                    continue;
                } else {
                    if Instant::now() >= deadline {
                        return Err(ApiError::Busy(1));
                    }
                    if moves {
                        running.relocate(viewer, &job, None);
                    }
                    if running.active() >= self.limit && !viewer.behind {
                        running.release(viewer);
                    }
                    if running.active() >= self.limit && !viewer.behind {
                        running.displace();
                    }
                    if running.active() >= self.limit && !viewer.behind {
                        running.reclaim();
                    }
                    if running.active() >= self.limit
                        && !viewer.behind
                        && let Some(owing) = running.owing(viewer)
                    {
                        drop(running);
                        let left = deadline.saturating_duration_since(Instant::now());
                        let (_progress, timed) = owing
                            .changed
                            .wait_timeout_while(lock(&owing.state), left, |state| {
                                state.end.is_none() && state.waiters > 0
                            })
                            .unwrap_or_else(PoisonError::into_inner);
                        if timed.timed_out() {
                            return Err(ApiError::Busy(1));
                        }
                        continue;
                    }
                    if running.active() >= self.limit {
                        return Err(ApiError::Busy(running.retry_after()));
                    }
                    if let Some(ending) = running.blocked(&job.provider, self.limit) {
                        let after = running.retry_after();
                        drop(running);
                        let left = deadline
                            .saturating_duration_since(Instant::now())
                            .min(SETTLE);
                        let (_progress, timed) = ending
                            .changed
                            .wait_timeout_while(lock(&ending.state), left, |state| state.calling)
                            .unwrap_or_else(PoisonError::into_inner);
                        if timed.timed_out() {
                            return Err(ApiError::Busy(after));
                        }
                        continue;
                    }
                    let shared = Arc::new(Shared::new(wanted, Arc::clone(&self.clock)));
                    lock(&shared.state).waiters = 1;
                    let mut live = Live {
                        item: viewer.item.clone(),
                        key: job.cache_key.clone(),
                        group: job.group.clone(),
                        rendition: job.rendition.clone(),
                        provider: job.provider.clone(),
                        listed_from: job.pieces[0].number,
                        listed_len: job.pieces.len(),
                        first: wanted,
                        viewers: HashMap::new(),
                        shared: Arc::clone(&shared),
                    };
                    live.watch(viewer);
                    let told = Arc::clone(&shared);
                    let cache = Arc::clone(&self.cache);
                    let key = first_key.clone();
                    let started = job.clone();
                    let thread = std::thread::Builder::new()
                        .name("areyto-making".to_string())
                        .spawn(move || work(started, wanted, &told, &cache, &key))
                        .map_err(|why| {
                            ApiError::Provider(format!("could not start the making: {why}"))
                        })?;
                    running.workers.push((Arc::clone(&shared), thread));
                    running.live.push(live);
                    (shared, first_key.clone(), wanted)
                }
            };
            if let Some(bytes) = self.wait(&shared, &key, &job, request, first, deadline)? {
                return Ok(bytes);
            }
            if Instant::now() >= deadline {
                return Err(ApiError::Busy(1));
            }
        }
    }

    fn wait(
        &self,
        shared: &Shared,
        key: &str,
        job: &Job,
        request: PieceRequest,
        first: usize,
        deadline: Instant,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        let slot = request.slot(&job.pieces);
        let mut state = lock(&shared.state);
        let had = (state.next, state.start);
        let answer = loop {
            if self.cache.has(key, slot) {
                drop(state);
                let bytes = self.cache.get(key, slot);
                state = lock(&shared.state);
                if let Some(bytes) = bytes {
                    break Ok(Some(bytes));
                }
                if self.cache.has(key, slot) && Instant::now() < deadline {
                    continue;
                }
            }
            match request {
                // Made, and gone from the cache since: asked again, it is made again.
                PieceRequest::Piece(at) if state.next > at => break Ok(None),
                PieceRequest::Start if state.start => break Ok(None),
                PieceRequest::Start if !state.start && state.next > first => {
                    break Err(ApiError::NotFound(
                        "a start of this rendition, which has none".to_string(),
                    ));
                }
                _ => {}
            }
            match &state.end {
                Some(End::Failed(why)) => break Err(ApiError::Provider(why.clone())),
                Some(End::Done) => {
                    break Err(ApiError::Provider(
                        "the making ended without those bytes".to_string(),
                    ));
                }
                Some(End::Dropped | End::TimedOut) => break Err(ApiError::Busy(1)),
                None => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // One that made something meanwhile is slow.
                if (state.next, state.start) != had {
                    break Err(ApiError::Busy(5));
                }
                // A silent one is retired so that the next ask begins another; not one that a request with little of
                // its time left has only just begun.
                if state.moved.elapsed() >= self.timeout / 2 {
                    state.end = Some(End::TimedOut);
                    report(job, state.next, "the provider did not answer in time");
                }
                break Err(ApiError::Busy(1));
            }
            (state, _) = shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner);
        };
        state.waiters -= 1;
        if state.away && state.waiters == 0 && state.end.is_none() {
            state.end = Some(End::Dropped);
        }
        shared.changed.notify_all();
        shared.poke();
        answer
    }
}

pub(super) fn capacity(configured: Option<u32>, processors: usize) -> usize {
    configured.map_or((processors / 4).max(2), |value| (value as usize).max(1))
}

impl Running {
    fn active(&self) -> usize {
        self.live
            .iter()
            .filter(|live| lock(&live.shared.state).end.is_none())
            .count()
    }

    fn owing(&self, viewer: &Viewer) -> Option<Arc<Shared>> {
        self.live.iter().find_map(|live| {
            let state = lock(&live.shared.state);
            (live.item == viewer.item
                && state.end.is_none()
                && state.waiters > 0
                && live
                    .viewers
                    .get(&viewer.who)
                    .is_some_and(|watch| watch.away))
            .then(|| Arc::clone(&live.shared))
        })
    }

    fn retry_after(&self) -> u64 {
        self.live
            .iter()
            .filter_map(|live| {
                let state = lock(&live.shared.state);
                state.end.is_none().then(|| {
                    ROOM.saturating_sub(live.shared.since(state.asked))
                        .as_secs()
                })
            })
            .min()
            .unwrap_or(1)
            .max(1)
    }

    /// The last begun of `provider`'s makings that ended with a call not answered, once they are as many as may run.
    fn blocked(&self, provider: &str, limit: usize) -> Option<Arc<Shared>> {
        let ending: Vec<_> = self
            .live
            .iter()
            .filter(|live| live.provider == provider)
            .filter(|live| {
                let state = lock(&live.shared.state);
                state.calling && state.end.is_some()
            })
            .collect();
        (ending.len() >= limit.max(2))
            .then(|| ending.last().map(|live| Arc::clone(&live.shared)))
            .flatten()
    }

    /// The making that has what is asked, or soon makes it: the viewer's own before another's.
    fn reaching(
        &self,
        cache: &Cache,
        job: &Job,
        request: PieceRequest,
        viewer: &Viewer,
    ) -> Option<usize> {
        let slot = request.slot(&job.pieces);
        let first_key = cache_key(
            &job.cache_key,
            job.pieces[request.first()].number,
            job.varies,
        );
        let kept = cache.has(&first_key, slot);
        let found = |live: &Live| {
            if live.key != job.cache_key
                || live.listed_from != job.pieces[0].number
                || live.first >= job.pieces.len()
                || request.first() >= live.listed_len
            {
                return false;
            }
            let state = lock(&live.shared.state);
            let failed =
                matches!(state.end, Some(End::Failed(_))) && live.shared.since(state.asked) < ROOM;
            let running = state.end.is_none();
            let has = || {
                cache.has(
                    &cache_key(&live.key, job.pieces[live.first].number, job.varies),
                    slot,
                )
            };
            match request {
                PieceRequest::Start => {
                    let fresh = !state.start && state.next == live.first;
                    has() || (!kept && fresh && (running || failed))
                }
                PieceRequest::Piece(at) => {
                    at >= live.first
                        && ((running && at >= state.next && at - state.next <= REACH)
                            || (failed && state.next == at)
                            || ((job.varies || at < state.next) && has()))
                }
            }
        };
        let own = |live: &Live| live.viewers.contains_key(&viewer.who);
        self.live
            .iter()
            .position(|live| own(live) && found(live))
            .or_else(|| self.live.iter().position(found))
    }

    /// The viewer asked a piece of `job`'s rendition, in the making `here`: any other making of that rendition they
    /// have left, and one of a rendition played instead of it is left once it answered what it was asked.
    fn relocate(&mut self, viewer: &Viewer, job: &Job, here: Option<usize>) {
        for (at, live) in self.live.iter_mut().enumerate() {
            if here == Some(at)
                || live.item != viewer.item
                || (live.group == job.group && job.beside.contains(&live.rendition))
            {
                continue;
            }
            let Some(watch) = live.viewers.get_mut(&viewer.who) else {
                continue;
            };
            watch.away = true;
            if live.key == job.cache_key {
                live.leave(&viewer.who);
            } else {
                live.check_away();
            }
        }
    }

    /// There is no place: what the viewer watched of another item gives its own up.
    fn release(&mut self, viewer: &Viewer) {
        for live in &mut self.live {
            if live.item != viewer.item {
                live.leave(&viewer.who);
            }
        }
    }

    /// Ends one making that only jobs watch: its place was free when they took it, and a person wants it now.
    fn displace(&self) {
        let jobs = self.live.iter().find(|live| {
            lock(&live.shared.state).end.is_none()
                && live.viewers.values().all(|watch| watch.behind)
        });
        if let Some(live) = jobs {
            live.shared.finish(End::Dropped);
        }
    }

    /// Ends one making to make room: one everybody went on from, else the longest unasked past [`ROOM_S`].
    fn reclaim(&self) {
        let quiet = self.live.iter().filter_map(|live| {
            let state = lock(&live.shared.state);
            let away = live.viewers.values().all(|watch| watch.away);
            (state.end.is_none()
                && state.waiters == 0
                && (away || live.shared.since(state.asked) >= ROOM))
                .then_some((!away, state.asked, &live.shared))
        });
        if let Some((_, _, shared)) = quiet.min_by_key(|(stays, asked, _)| (*stays, *asked)) {
            shared.finish(End::Dropped);
        }
    }

    fn reap(&mut self) {
        self.live.retain(|live| {
            let state = lock(&live.shared.state);
            // One that made everything is kept while it is watched: an offer that varies is found through it alone.
            let kept = match state.end {
                Some(End::Done) => IDLE,
                _ => ROOM,
            };
            let elapsed = live.shared.since(state.asked);
            if state.end.is_none() && state.waiters == 0 && (elapsed >= IDLE || state.away) {
                live.shared.poke();
            }
            state.end.is_none() || state.calling || elapsed < kept
        });
        let (over, active): (Vec<_>, Vec<_>) = core::mem::take(&mut self.workers)
            .into_iter()
            .partition(|(_, thread)| thread.is_finished());
        self.workers = active;
        for (_, thread) in over {
            let _ = thread.join();
        }
    }
}

impl Live {
    fn watch(&mut self, viewer: &Viewer) {
        let watch = Watch {
            owner: viewer.owner.clone(),
            away: false,
            behind: viewer.behind,
        };
        self.viewers.insert(viewer.who.clone(), watch);
        self.check_away();
    }

    fn check_away(&self) {
        let away = self.viewers.values().all(|watch| watch.away);
        let mut state = lock(&self.shared.state);
        state.away = away;
        if away && state.waiters == 0 && state.end.is_none() {
            state.end = Some(End::Dropped);
            self.shared.changed.notify_all();
        }
        self.shared.poke();
    }

    fn leave(&mut self, who: &str) {
        if self.viewers.remove(who).is_some() && self.viewers.is_empty() {
            self.shared.finish(End::Dropped);
        } else {
            self.check_away();
        }
    }
}

impl Drop for Makings {
    fn drop(&mut self) {
        let mut running = lock(&self.running);
        for (shared, thread) in running.workers.drain(..) {
            shared.finish(End::Dropped);
            // One still inside its provider is left to end on its own: it cannot be stopped from here.
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

fn work(job: Job, first: usize, shared: &Arc<Shared>, cache: &Cache, key: &str) {
    let _ = shared.worker.set(std::thread::current());
    let result = catch_unwind(AssertUnwindSafe(|| {
        {
            let mut state = lock(&shared.state);
            if state.end.is_some() {
                return Ok(End::Dropped);
            }
            state.calling = true;
        }
        let signal = Wake(Arc::clone(shared)).into_object();
        let opened = job.output.make(
            job.item.clone(),
            job.key.clone(),
            job.rendition.clone(),
            job.pieces[first].number,
            (job.lent)(),
            signal,
        );
        lock(&shared.state).calling = false;
        let mut making = opened.map_err(|why| provider_failure("starting the making", &why))?;
        let result = drive(&mut *making, &job.pieces, shared, cache, key);
        if let Err(why) = &result {
            failed(&job, shared, why.clone());
        } else {
            shared.finish(if matches!(result, Ok(End::Done)) {
                End::Done
            } else {
                End::Dropped
            });
        }
        lock(&shared.state).calling = true;
        let _ = making.cancel();
        result
    }));
    lock(&shared.state).calling = false;
    shared.changed.notify_all();
    let end = match result {
        Ok(Ok(end)) => end,
        Ok(Err(why)) => End::Failed(why),
        Err(_) => End::Failed("the making panicked".to_string()),
    };
    match end {
        End::Failed(why) => failed(&job, shared, why),
        end => shared.finish(end),
    }
}

fn failed(job: &Job, shared: &Shared, why: String) {
    let mut state = lock(&shared.state);
    if state.end.is_some() {
        return;
    }
    let place = state.next;
    state.end = Some(End::Failed(why.clone()));
    shared.changed.notify_all();
    drop(state);
    report(job, place, &why);
}

/// The one line a making that gave no piece leaves in the log. It names no address, and a ticket in the provider's
/// own words is taken out.
fn report(job: &Job, place: usize, why: &str) {
    let number = job
        .pieces
        .get(place)
        .map_or_else(|| "end".to_string(), |piece| piece.number.to_string());
    eprintln!(
        "areyto: item {:?}, way {:?}/{:?}/{:?}, piece {number}: {:?}",
        job.item.id,
        job.provider,
        job.key,
        job.rendition,
        crate::api::scrub(why)
    );
}

fn drive(
    making: &mut dyn Making,
    pieces: &[Piece],
    shared: &Shared,
    cache: &Cache,
    key: &str,
) -> Result<End, String> {
    let first = lock(&shared.state).next;
    let starts: Vec<_> = pieces
        .iter()
        .scan(0_u64, |start, piece| {
            let at = *start;
            *start = start.saturating_add(piece.length_ms);
            Some(at)
        })
        .collect();
    let mut waiting = None;
    loop {
        let mut state = lock(&shared.state);
        // A later listing of a growing item may be longer than the one this making began with.
        let ahead = |state: &Progress| {
            if state.away {
                return state.next > state.wanted;
            }
            let wanted = starts.get(state.wanted).or(starts.last());
            starts
                .get(state.next)
                .zip(wanted)
                .is_some_and(|(next, from)| {
                    state.next > state.wanted
                        && (next.saturating_sub(*from) > AHEAD_MS
                            || state.next - state.wanted > AHEAD_PIECES)
                })
        };
        while state.end.is_none()
            && (ahead(&state) || waiting == Some(shared.wake.load(Ordering::Acquire)))
        {
            let keep = if state.away { ROOM } else { IDLE };
            let idle = keep.saturating_sub(shared.since(state.asked));
            if idle.is_zero() && state.waiters == 0 {
                return Ok(End::Dropped);
            }
            let pause = if idle.is_zero() { WAIT } else { idle };
            drop(state);
            std::thread::park_timeout(pause);
            state = lock(&shared.state);
        }
        if state.end.is_some() {
            return Ok(End::Dropped);
        }
        let wake = shared.wake.load(Ordering::Acquire);
        state.calling = true;
        drop(state);
        let next = making.next();
        let mut state = lock(&shared.state);
        state.calling = false;
        if state.end.is_some() {
            return Ok(End::Dropped);
        }
        waiting = None;
        match next.map_err(|why| provider_failure("making the next piece", &why))? {
            Next::Wait => waiting = Some(wake),
            Next::Ended if state.next == pieces.len() => return Ok(End::Done),
            Next::Ended => return Err("the making ended before its listed pieces".to_string()),
            Next::Start { bytes } if !state.start && state.next == first => {
                drop(state);
                keep(cache, key, 0, bytes.as_ref())?;
                state = lock(&shared.state);
                state.start = true;
                state.moved = Instant::now();
            }
            Next::Start { .. } => {
                return Err("the making gave its start twice or after a piece".to_string());
            }
            Next::Piece { number, bytes } => {
                if pieces
                    .get(state.next)
                    .is_none_or(|piece| piece.number != number)
                {
                    return Err(format!("the making gave piece {number} out of order"));
                }
                let slot = piece_slot(number);
                drop(state);
                keep(cache, key, slot, bytes.as_ref())?;
                state = lock(&shared.state);
                state.next += 1;
                state.moved = Instant::now();
            }
        }
        shared.changed.notify_all();
    }
}

fn provider_failure(operation: &str, why: &ProviderError) -> String {
    if why.message().is_empty() {
        format!("the provider failed while {operation}")
    } else {
        why.message().to_string()
    }
}

fn keep(cache: &Cache, key: &str, slot: u128, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!(
            "a piece exceeds the {} MiB bound",
            MAX_BYTES / (1024 * 1024)
        ));
    }
    cache
        .put(key, slot, bytes)
        .map_err(|why| format!("could not keep a piece: {why}"))
}

#[cfg(test)]
mod tests;
