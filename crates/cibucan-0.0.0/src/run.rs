//! Runs a chain of opened runs on threads: one executor of the kind among others.
//!
//! The kind is the contract: a [`Run`] never waits, so a host may drive one itself through
//! [`RunHandle`] on any thread it likes, and [`Chain`] is one way to drive several. Each run,
//! each [`Feed`] and each [`Drain`] here has a thread. Units pass between them through bounded queues made once, so a
//! running chain allocates nothing. A thread with nothing to do waits on its own [`Waker`], which a run's [`Signal`], a
//! neighbour taking from or giving to a queue, a request, or a pool given a buffer back wakes: nothing polls on a
//! timer. A full queue stops its producer, which stops taking input, back to the feed. A live chain
//! ([`Options::live`]) drops the oldest unit of a full queue instead, marking the next one
//! [`GAP`](crate::unit::flags::GAP), but only of a flow whose units stand alone
//! ([`property::ALONE`](crate::model::property::ALONE)); any other queue still makes its producer wait.
//!
//! A description travels in the queue, in its place between the units: units before it are read by the old one,
//! units after it by the new one. It is never dropped, and two in a row of one output become the later one. A stage
//! is told by [`Run::described`]; a drain by [`Drain::described`]; the first unit after a change carries
//! [`CHANGED`](crate::unit::flags::CHANGED). A stage that cannot go on with it ends the chain with
//! [`Ended::Changed`], naming itself, so a host can plan anew.
//!
//! A host reaches a running stage with [`Running::hold`] and [`Running::ask`]. A stage that asks something of what
//! feeds it ([`Run::asking`]) has it handed to the stage before; one that does not know it hands it on, and at the
//! head of the chain the feed gets it ([`Feed::asked`]).
//!
//! One output taken by several (stages or drains) is a tee: each taker has its own queue and goes at its own pace
//! within its depth, and gets its own unit, [`share`](crate::unit::Unit::share)d from the one made, or a copy when
//! its owner cannot share (memory only: a unit that can be neither ends the chain, failed). Every taker gets every
//! description. A taker whose queue is full holds the others back once their queues are full too, never more.
//!
//! However it ends (finished, cancelled, a run failing in the middle, a drain gone), every thread stops, every run
//! is cancelled and dropped, and every unit held in a queue or a slot is given back.

#![forbid(unsafe_code)]

use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use guatiao::library::{Object, ProviderError};
use guatiao::{Map, Value};

use crate::flow::RunHandle;
use crate::kinds::{Run, Signal};
use crate::model::{Limit, stands_alone};
use crate::plan::Source;
use crate::unit::{Slots, Unit, flags};

/// What a thread of a chain waits on, and what wakes it. Cheap to clone; waking never allocates.
#[derive(Clone, Default)]
pub struct Waker {
    inner: Arc<WakerInner>,
}

#[derive(Default)]
struct WakerInner {
    generation: Mutex<u64>,
    changed: Condvar,
}

impl core::fmt::Debug for Waker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Waker").finish_non_exhaustive()
    }
}

impl Waker {
    /// A waker nobody has woken.
    pub fn new() -> Waker {
        Waker::default()
    }

    /// Wakes whoever waits on it, or the next wait if nobody does yet.
    pub fn wake(&self) {
        let mut generation = self
            .inner
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *generation = generation.wrapping_add(1);
        drop(generation);
        self.inner.changed.notify_all();
    }

    /// What a later [`wait`](Waker::wait) compares with.
    pub fn generation(&self) -> u64 {
        *self
            .inner
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until woken after `seen` was read; at once if it already was.
    pub fn wait(&self, seen: u64) {
        let generation = self
            .inner
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _unused = self
            .inner
            .changed
            .wait_while(generation, |now| *now == seen)
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// The [`Signal`] a step's `open` is given: it wakes this.
    pub fn signal(&self) -> Object<dyn Signal> {
        let waker = self.clone();
        crate::flow::signal(move || waker.wake())
    }
}

/// Where a chain's units come from: a file, a socket, a device. Called from its own thread.
pub trait Feed: Send {
    /// Puts units in the empty slots of `out`, as many as it has now, and answers whether more will come. With
    /// nothing now and more to come, it arranges for `waker` to be woken (a pool's return, a reader) and answers 0
    /// units; the thread then waits.
    ///
    /// # Errors
    ///
    /// Reading failed: the chain ends, failed.
    fn feed(&mut self, out: &mut Slots, waker: &Waker) -> Result<bool, ProviderError>;

    /// Its flow's description, when it changed: it holds for the units the last [`feed`](Feed::feed) put in `out`
    /// and every one after. Asked after every `feed`; `None`, the default, when nothing changed.
    fn changed(&mut self) -> Option<Map> {
        None
    }

    /// A request a step of the chain made of what feeds it, that no stage before it knew (a decoder that lost its
    /// place asks for a point to begin from): the host's to act on, from the feed's side. Ignored by default.
    fn asked(&mut self, name: &str, value: &Value) {
        let _ = (name, value);
    }
}

/// Where a chain's units go. Called from its own thread.
pub trait Drain: Send {
    /// Takes a unit of output `output`.
    ///
    /// # Errors
    ///
    /// [`Gone`]: the reader went away, and the chain ends.
    fn take(&mut self, output: u32, unit: Unit) -> Result<(), Gone>;

    /// Output `output`'s description, before the first unit it holds for: the first one, and each change.
    fn described(&mut self, output: u32, description: &Map) {
        let _ = (output, description);
    }

    /// Output `output` has ended.
    fn end(&mut self, output: u32) {
        let _ = output;
    }
}

/// The reader of a [`Drain`] went away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone;

/// How a chain is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Units each queue between two threads holds.
    pub depth: usize,
    /// Units moved in one call.
    pub batch: usize,
    /// Live: a full queue of a flow whose units stand alone drops its oldest unit rather than stopping its
    /// producer.
    pub live: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            depth: 8,
            batch: 8,
            live: false,
        }
    }
}

/// How a chain ended.
#[derive(Debug)]
#[non_exhaustive]
pub enum Ended {
    /// Every output ended.
    Finished,
    /// [`Running::cancel`] was called.
    Cancelled,
    /// A run or a feed failed. One that failed because a clock went back
    /// ([`is_clock_went_back`](crate::error::is_clock_went_back)) ends the chain this way only once what it made has
    /// reached the drains: the feeds end as at the end of their input, and every stage after it finishes.
    Failed {
        /// Which: a stage's place, or `None` for a feed.
        stage: Option<usize>,
        /// What it answered.
        error: ProviderError,
        /// Whether trying again could help.
        again: bool,
    },
    /// A stage could not go on with its input's new description ([`Run::described`] answered unsupported): plan
    /// anew from there.
    Changed {
        /// The stage's place.
        stage: usize,
        /// Its input.
        input: u32,
        /// The description it could not take.
        description: Map,
    },
    /// A drain's reader went away.
    ReaderGone,
}

/// Who takes from a queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taker {
    /// A stage, by its place, and its input.
    Stage {
        /// The stage.
        stage: u32,
        /// Its input.
        input: u32,
    },
    /// A drain, by the order it was added in.
    Drain(u32),
}

/// What one queue dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// What fills it.
    pub from: Source,
    /// Who takes from it.
    pub to: Taker,
    /// Units dropped from it, live, to make room.
    pub count: u64,
}

/// The count of units each queue of a chain dropped: read while it runs and after it ended.
#[derive(Clone)]
pub struct Drops {
    links: Arc<Vec<(Source, Taker, Arc<Link>)>>,
}

impl core::fmt::Debug for Drops {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.links()).finish()
    }
}

impl Drops {
    /// Every queue, with what it dropped.
    pub fn links(&self) -> Vec<Dropped> {
        self.links
            .iter()
            .map(|(from, to, link)| Dropped {
                from: *from,
                to: *to,
                count: link.dropped.load(Ordering::Acquire),
            })
            .collect()
    }

    /// Every unit dropped, in all.
    pub fn total(&self) -> u64 {
        self.links
            .iter()
            .map(|(_, _, link)| link.dropped.load(Ordering::Acquire))
            .sum()
    }
}

/// What a queue holds: a unit, or a description in its place between units, each with the output it came from.
#[expect(
    clippy::large_enum_variant,
    reason = "a unit is the common item; boxing it would allocate per unit"
)]
enum Item {
    Unit(u32, Unit),
    /// The description, and whether its units stand alone, read once when it was put in.
    Described(u32, Map, bool),
}

/// One bounded queue between two threads.
struct Link {
    queue: Mutex<LinkState>,
    producer: Waker,
    consumer: Waker,
    dropped: AtomicU64,
}

struct LinkState {
    items: VecDeque<Item>,
    /// Units among `items`: what `depth` bounds. Descriptions are never counted, nor dropped.
    units: usize,
    depth: usize,
    ended: bool,
    /// Its taker takes no more: what is put in is given back at once.
    closed: bool,
    gap: bool,
    /// The output whose next unit is marked [`flags::CHANGED`]: the unit that carried the mark was dropped.
    carry: Option<u32>,
    /// Whether the units of the description last taken out stand alone.
    read_alone: bool,
}

impl LinkState {
    /// Whether the oldest unit stands alone: by the last description before it in the queue, else the last taken.
    fn oldest_alone(&self) -> bool {
        let mut alone = self.read_alone;
        for item in &self.items {
            match item {
                Item::Described(_, _, now) => alone = *now,
                Item::Unit(..) => return alone,
            }
        }
        alone
    }

    /// Takes the oldest unit out, its [`CHANGED`](flags::CHANGED) mark kept for the next one of its output.
    fn drop_oldest(&mut self) -> Option<Unit> {
        let at = self
            .items
            .iter()
            .position(|item| matches!(item, Item::Unit(..)))?;
        let Some(Item::Unit(output, unit)) = self.items.remove(at) else {
            return None;
        };
        self.units -= 1;
        if unit.flags() & flags::CHANGED != 0 {
            let next = self.items.iter_mut().skip(at).find_map(|item| match item {
                Item::Unit(of, next) if *of == output => Some(next),
                _ => None,
            });
            match next {
                Some(next) => next.set_flags(next.flags() | flags::CHANGED),
                None => self.carry = Some(output),
            }
        }
        // Two descriptions of one output now side by side: the later holds.
        if at > 0
            && let (Some(Item::Described(a, ..)), Some(Item::Described(b, ..))) =
                (self.items.get(at - 1), self.items.get(at))
            && a == b
        {
            self.items.remove(at - 1);
        }
        Some(unit)
    }
}

impl Link {
    fn new(depth: usize, producer: Waker, consumer: Waker) -> Arc<Link> {
        let depth = depth.max(1);
        Arc::new(Link {
            queue: Mutex::new(LinkState {
                // A description at most between two units, and one more: room made once.
                items: VecDeque::with_capacity(depth * 2 + 2),
                units: 0,
                depth,
                ended: false,
                closed: false,
                gap: false,
                carry: None,
                read_alone: false,
            }),
            producer,
            consumer,
            dropped: AtomicU64::new(0),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, LinkState> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `unit` in, or hands it back when full (and not live, or of units that do not stand alone).
    fn push(&self, output: u32, mut unit: Unit, live: bool) -> Result<(), Unit> {
        let mut state = self.state();
        if state.closed {
            drop(state);
            drop(unit);
            return Ok(());
        }
        let mut oldest = None;
        if state.units >= state.depth {
            if !(live && state.oldest_alone()) {
                return Err(unit);
            }
            oldest = state.drop_oldest();
            self.dropped.fetch_add(1, Ordering::AcqRel);
            state.gap = true;
        }
        let mut set = 0;
        if core::mem::take(&mut state.gap) {
            set |= flags::GAP;
        }
        if state.carry == Some(output) {
            state.carry = None;
            set |= flags::CHANGED;
        }
        if set != 0 {
            unit.set_flags(unit.flags() | set);
        }
        state.items.push_back(Item::Unit(output, unit));
        state.units += 1;
        drop(state);
        drop(oldest);
        self.consumer.wake();
        Ok(())
    }

    /// Puts a description in after every unit there is: never refused, never dropped.
    fn push_described(&self, output: u32, description: Map) {
        let alone = stands_alone(&description);
        let mut state = self.state();
        if state.closed {
            return;
        }
        match state.items.back_mut() {
            Some(Item::Described(of, now, was)) if *of == output => {
                *now = description;
                *was = alone;
            }
            _ => state
                .items
                .push_back(Item::Described(output, description, alone)),
        }
        drop(state);
        self.consumer.wake();
    }

    /// Whether a unit would go in without waiting.
    fn has_room(&self, live: bool) -> bool {
        let state = self.state();
        state.closed || state.units < state.depth || (live && state.oldest_alone())
    }

    /// Takes the oldest item, with its output; and whether the queue has ended and is empty.
    fn pop(&self) -> (Option<Item>, bool) {
        let mut state = self.state();
        let item = state.items.pop_front();
        let unit = match &item {
            Some(Item::Unit(..)) => {
                state.units -= 1;
                true
            }
            Some(Item::Described(_, _, alone)) => {
                state.read_alone = *alone;
                false
            }
            None => false,
        };
        let over = state.ended && state.items.is_empty();
        drop(state);
        if unit {
            self.producer.wake();
        }
        (item, over)
    }

    /// Moves units out into empty `slots`, as many as fit, stopping at a description: a description first in the
    /// queue is taken out and answered instead. Answers too whether the queue has ended and is empty.
    fn pop_into(&self, slots: &mut Slots) -> (Option<Map>, bool) {
        let mut state = self.state();
        let mut moved = false;
        let mut described = None;
        if matches!(state.items.front(), Some(Item::Described(..)))
            && let Some(Item::Described(_, description, alone)) = state.items.pop_front()
        {
            state.read_alone = alone;
            described = Some(description);
        }
        while described.is_none() && !slots.is_full() {
            if !matches!(state.items.front(), Some(Item::Unit(..))) {
                break;
            }
            let Some(Item::Unit(output, unit)) = state.items.pop_front() else {
                break;
            };
            state.units -= 1;
            moved = true;
            if let Err(unit) = slots.put(unit) {
                state.items.push_front(Item::Unit(output, unit));
                state.units += 1;
                break;
            }
        }
        let over = state.ended && state.items.is_empty();
        drop(state);
        if moved {
            self.producer.wake();
        }
        (described, over)
    }

    fn end(&self) {
        self.state().ended = true;
        self.consumer.wake();
    }

    /// Takes no more: gives back what it holds, and lets whoever fills it go on.
    fn close(&self) {
        self.state().closed = true;
        self.clear();
        self.producer.wake();
    }

    fn is_closed(&self) -> bool {
        self.state().closed
    }

    fn clear(&self) {
        let items: VecDeque<Item> = {
            let mut state = self.state();
            state.units = 0;
            core::mem::take(&mut state.items)
        };
        drop(items);
    }
}

/// What a stage or a feed is asked while it runs.
enum Message {
    Hold {
        output: u32,
        limit: Limit,
        reply: Arc<Reply>,
    },
    /// From the host when `reply` is set; else from a later stage, handed on when not known.
    Ask {
        output: u32,
        name: String,
        value: Value,
        reply: Option<Arc<Reply>>,
    },
}

#[derive(Default)]
struct Reply {
    answer: Mutex<Option<Result<(), ProviderError>>>,
    done: Condvar,
}

impl Reply {
    fn give(&self, answer: Result<(), ProviderError>) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        self.done.notify_all();
    }

    fn wait(&self) -> Result<(), ProviderError> {
        let answer = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut answer = self
            .done
            .wait_while(answer, |answer| answer.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        answer
            .take()
            .unwrap_or_else(|| Err(crate::error::gone("no answer")))
    }
}

/// Where a stage's or a feed's messages wait for its thread.
struct Mailbox {
    messages: Mutex<(bool, Vec<Message>)>,
    waker: Waker,
}

impl Mailbox {
    fn new(waker: Waker) -> Arc<Mailbox> {
        Arc::new(Mailbox {
            messages: Mutex::new((false, Vec::new())),
            waker,
        })
    }

    /// Leaves `message` for the thread and wakes it; hands it back once the thread has stopped.
    fn send(&self, message: Message) -> Result<(), Message> {
        let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
        if messages.0 {
            return Err(message);
        }
        messages.1.push(message);
        drop(messages);
        self.waker.wake();
        Ok(())
    }

    fn take(&self) -> Vec<Message> {
        let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
        if messages.1.is_empty() {
            return Vec::new();
        }
        core::mem::take(&mut messages.1)
    }

    /// Takes nothing more; whatever waits is answered gone.
    fn close(&self) {
        let waiting = {
            let mut messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
            messages.0 = true;
            core::mem::take(&mut messages.1)
        };
        for message in waiting {
            refuse(message);
        }
    }
}

fn refuse(message: Message) {
    let reply = match message {
        Message::Hold { reply, .. } => Some(reply),
        Message::Ask { reply, .. } => reply,
    };
    if let Some(reply) = reply {
        reply.give(Err(crate::error::gone("that stage has stopped")));
    }
}

/// What every thread of a chain shares.
struct Shared {
    stop: AtomicBool,
    ended: Mutex<Option<Ended>>,
    /// The feeds are to end: a clock went back, and the chain is finishing what came before.
    finishing: AtomicBool,
    /// How it ends once finished, unless something ends it at once.
    later: Mutex<Option<Ended>>,
    wakers: Mutex<Vec<Waker>>,
    links: Mutex<Vec<Arc<Link>>>,
    stages: Vec<Arc<Mailbox>>,
    feeds: Vec<Arc<Mailbox>>,
}

impl Shared {
    fn end(&self, how: Ended) {
        {
            let mut ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner);
            // What fails while the chain finishes does not hide why it is finishing.
            let how = match how {
                Ended::Failed { .. } | Ended::Changed { .. } => self.take_later().unwrap_or(how),
                how => how,
            };
            if ended.is_none() {
                *ended = Some(how);
            }
        }
        self.stop.store(true, Ordering::Release);
        self.wake_all();
    }

    /// Ends the feeds, and has the chain end as `how` once what is in it has gone through.
    fn finish(&self, how: Ended) {
        {
            let mut later = self.later.lock().unwrap_or_else(PoisonError::into_inner);
            if later.is_none() {
                *later = Some(how);
            }
        }
        self.finishing.store(true, Ordering::Release);
        self.wake_all();
    }

    fn finishing(&self) -> bool {
        self.finishing.load(Ordering::Acquire)
    }

    fn take_later(&self) -> Option<Ended> {
        self.later
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn wake_all(&self) {
        for waker in self
            .wakers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            waker.wake();
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Hands a request on to what feeds through `source`.
    fn ask_of(&self, source: Source, name: &str, value: &Value) {
        let mailbox = match source.stage {
            Some(stage) => self.stages.get(stage as usize),
            None => self.feeds.get(source.at as usize),
        };
        if let Some(mailbox) = mailbox {
            let _ = mailbox.send(Message::Ask {
                output: source.at,
                name: name.to_string(),
                value: value.clone(),
                reply: None,
            });
        }
    }
}

struct StageEntry {
    run: Object<dyn Run>,
    inputs: Vec<Source>,
    waker: Waker,
    /// What each input was opened with, when known: a first description that differs is told.
    known: Vec<Option<Map>>,
}

/// A chain to run: stages, feeds and drains, wired by [`Source`]s.
#[derive(Default)]
pub struct Chain {
    feeds: Vec<(Box<dyn Feed>, Waker, Option<Map>)>,
    stages: Vec<StageEntry>,
    drains: Vec<(Source, Box<dyn Drain>, u32)>,
    options: Options,
}

impl core::fmt::Debug for Chain {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Chain")
            .field("feeds", &self.feeds.len())
            .field("stages", &self.stages.len())
            .field("drains", &self.drains.len())
            .finish()
    }
}

/// A chain running.
pub struct Running {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    drops: Drops,
}

impl core::fmt::Debug for Running {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Running")
            .field("threads", &self.threads.len())
            .finish()
    }
}

impl Chain {
    /// An empty chain run with `options`.
    pub fn new(options: Options) -> Chain {
        Chain {
            options,
            ..Chain::default()
        }
    }

    /// Adds a feed: what [`Source`]s `{ stage: None, at }` name, `at` being its place among the feeds.
    pub fn feed(&mut self, feed: Box<dyn Feed>) -> u32 {
        self.feeds.push((feed, Waker::new(), None));
        (self.feeds.len() - 1) as u32
    }

    /// Adds a feed whose flow is described by `description` from the start: its takers get it before its first
    /// unit, and a live chain knows from it whether its units stand alone.
    pub fn described_feed(&mut self, feed: Box<dyn Feed>, description: Map) -> u32 {
        self.feeds.push((feed, Waker::new(), Some(description)));
        (self.feeds.len() - 1) as u32
    }

    /// Adds a stage: `run`, opened with `waker`'s [`signal`](Waker::signal), taking each input from where `inputs`
    /// says. Answers its place. The first description each input gets is taken as the one it was opened with.
    pub fn stage(&mut self, run: Object<dyn Run>, inputs: Vec<Source>, waker: Waker) -> u32 {
        let known = alloc::vec![None; inputs.len()];
        self.stages.push(StageEntry {
            run,
            inputs,
            waker,
            known,
        });
        (self.stages.len() - 1) as u32
    }

    /// Sends what `from` names to `drain`, under `output` (what the drain is told). A stage's outputs that nothing
    /// takes are given back as they come.
    pub fn drain(&mut self, from: Source, drain: Box<dyn Drain>, output: u32) {
        self.drains.push((from, drain, output));
    }

    /// Sends every output of `stage` that no other stage or drain takes to `drain`, under its own number: for a
    /// stage whose outputs are known only while it runs.
    pub fn drain_rest(&mut self, stage: u32, drain: Box<dyn Drain>) {
        self.drains.push((
            Source {
                stage: Some(stage),
                at: u32::MAX,
            },
            drain,
            u32::MAX,
        ));
    }

    /// A chain of `plan`'s stages, each opened on `steps` (by its place in the request's steps), taking the flows
    /// there are from `feeds` (by their place in [`Request::have`](crate::plan::Request::have)). The flows wanted
    /// are at [`Plan::outputs`](crate::plan::Plan::outputs); give each a [`drain`](Chain::drain). A stage whose
    /// input turns out to say more than the plan expected is told before its first unit.
    ///
    /// # Errors
    ///
    /// A step refused to open; what was opened is dropped.
    pub fn of_plan(
        plan: &crate::plan::Plan,
        have: &[crate::model::Described],
        steps: &[&dyn crate::kinds::Step],
        feeds: Vec<Box<dyn Feed>>,
        options: Options,
    ) -> Result<Chain, ProviderError> {
        let mut chain = Chain::new(options);
        for (at, feed) in feeds.into_iter().enumerate() {
            match have.get(at) {
                Some(flow) if !flow.description.is_empty() => {
                    chain.described_feed(feed, flow.description.clone())
                }
                _ => chain.feed(feed),
            };
        }
        for stage in &plan.stages {
            let inputs: Vec<crate::model::Described> = stage
                .inputs
                .iter()
                .map(|source| match source.stage {
                    None => have.get(source.at as usize).cloned().unwrap_or_default(),
                    Some(at) => plan.stages[at as usize].gives[source.at as usize].clone(),
                })
                .collect();
            let step = steps
                .get(stage.step as usize)
                .ok_or_else(|| crate::error::not_found("a stage names a step that is not given"))?;
            let waker = Waker::new();
            let known = inputs
                .iter()
                .map(|flow| Some(flow.description.clone()))
                .collect();
            let open = crate::model::Open {
                edges: stage.edges.clone(),
                inputs,
                holds: stage.holds.clone(),
                ..crate::model::Open::default()
            };
            let run = step.open(open, waker.signal())?;
            let at = chain.stage(run, stage.inputs.clone(), waker);
            chain.stages[at as usize].known = known;
        }
        Ok(chain)
    }

    /// Starts every thread.
    ///
    /// # Errors
    ///
    /// A thread could not be started; nothing runs.
    pub fn start(self) -> Result<Running, ProviderError> {
        let options = self.options;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            ended: Mutex::new(None),
            finishing: AtomicBool::new(false),
            later: Mutex::new(None),
            wakers: Mutex::new(Vec::new()),
            links: Mutex::new(Vec::new()),
            stages: self
                .stages
                .iter()
                .map(|stage| Mailbox::new(stage.waker.clone()))
                .collect(),
            feeds: self
                .feeds
                .iter()
                .map(|(_, waker, _)| Mailbox::new(waker.clone()))
                .collect(),
        });
        let drain_wakers: Vec<Waker> = self.drains.iter().map(|_| Waker::new()).collect();
        let waker_of = |source: &Source| match source.stage {
            Some(stage) => self.stages[stage as usize].waker.clone(),
            None => self.feeds[source.at as usize].1.clone(),
        };
        // Each consumer's link, by the source it takes.
        let mut outgoing: Vec<(Source, Arc<Link>)> = Vec::new();
        let mut named: Vec<(Source, Taker, Arc<Link>)> = Vec::new();
        let mut stage_inputs: Vec<Vec<Arc<Link>>> = Vec::new();
        for (at, stage) in self.stages.iter().enumerate() {
            let mut links = Vec::new();
            for (input, source) in stage.inputs.iter().enumerate() {
                let link = Link::new(options.depth, waker_of(source), stage.waker.clone());
                outgoing.push((*source, Arc::clone(&link)));
                named.push((
                    *source,
                    Taker::Stage {
                        stage: at as u32,
                        input: input as u32,
                    },
                    Arc::clone(&link),
                ));
                links.push(link);
            }
            stage_inputs.push(links);
        }
        let mut drain_links = Vec::new();
        for (at, ((source, _, _), waker)) in self.drains.iter().zip(&drain_wakers).enumerate() {
            let link = Link::new(options.depth, waker_of(source), waker.clone());
            outgoing.push((*source, Arc::clone(&link)));
            named.push((*source, Taker::Drain(at as u32), Arc::clone(&link)));
            drain_links.push(link);
        }
        {
            let mut wakers = shared.wakers.lock().unwrap_or_else(PoisonError::into_inner);
            wakers.extend(self.feeds.iter().map(|(_, waker, _)| waker.clone()));
            wakers.extend(self.stages.iter().map(|stage| stage.waker.clone()));
            wakers.extend(drain_wakers.iter().cloned());
            let mut links = shared.links.lock().unwrap_or_else(PoisonError::into_inner);
            links.extend(outgoing.iter().map(|(_, link)| Arc::clone(link)));
        }
        let drops = Drops {
            links: Arc::new(named),
        };
        let links_from = |stage: Option<u32>, at: u32| -> Vec<Arc<Link>> {
            outgoing
                .iter()
                .filter(|(source, _)| source.stage == stage && source.at == at)
                .map(|(_, link)| Arc::clone(link))
                .collect()
        };

        let mut threads = Vec::new();
        let mut spawn =
            |name: String, work: Box<dyn FnOnce() + Send>| -> Result<(), ProviderError> {
                let handle = std::thread::Builder::new()
                    .name(name)
                    .spawn(work)
                    .map_err(|_| {
                        crate::error::internal("a thread of the chain could not be started")
                    })?;
                threads.push(handle);
                Ok(())
            };
        for (at, (feed, waker, initial)) in self.feeds.into_iter().enumerate() {
            let link = links_from(None, at as u32);
            let shared = Arc::clone(&shared);
            spawn(
                alloc::format!("cibucan feed {at}"),
                Box::new(move || run_feed(at, feed, waker, initial, link, &shared, options)),
            )?;
        }
        for (at, (stage, inputs)) in self.stages.into_iter().zip(stage_inputs).enumerate() {
            let rest = outgoing
                .iter()
                .find(|(source, _)| source.stage == Some(at as u32) && source.at == u32::MAX)
                .map(|(_, link)| Arc::clone(link));
            let outputs: Vec<(u32, Arc<Link>)> = outgoing
                .iter()
                .filter(|(source, _)| source.stage == Some(at as u32) && source.at != u32::MAX)
                .map(|(source, link)| (source.at, Arc::clone(link)))
                .collect();
            let shared = Arc::clone(&shared);
            let work = StageWork {
                at,
                run: RunHandle::new(stage.run),
                waker: stage.waker,
                inputs,
                sources: stage.inputs,
                known: stage.known,
                outputs,
                rest,
            };
            spawn(
                alloc::format!("cibucan stage {at}"),
                Box::new(move || run_stage(work, &shared, options)),
            )?;
        }
        for (((_, drain, output), waker), link) in
            self.drains.into_iter().zip(drain_wakers).zip(drain_links)
        {
            let shared = Arc::clone(&shared);
            spawn(
                String::from("cibucan drain"),
                Box::new(move || run_drain(drain, output, waker, link, &shared)),
            )?;
        }
        Ok(Running {
            shared,
            threads,
            drops,
        })
    }
}

impl Running {
    /// Ends the chain now: every run is cancelled and every unit given back.
    pub fn cancel(&self) {
        self.shared.end(Ended::Cancelled);
    }

    /// The count of units each queue dropped, live: valid after the chain ended too.
    pub fn drops(&self) -> Drops {
        self.drops.clone()
    }

    /// Holds output `output` of stage `stage` to `limit` from now on ([`Run::hold`]), handed to the stage's
    /// thread and answered by it.
    ///
    /// # Errors
    ///
    /// Not found for a stage there is not; gone once it stopped; else what the run answered (unsupported for a
    /// property it cannot change while it runs).
    pub fn hold(&self, stage: usize, output: u32, limit: Limit) -> Result<(), ProviderError> {
        let reply = Arc::new(Reply::default());
        self.send(
            stage,
            Message::Hold {
                output,
                limit,
                reply: Arc::clone(&reply),
            },
        )?;
        reply.wait()
    }

    /// Asks `name` of output `output` of stage `stage` ([`Run::ask`]), with `value`.
    ///
    /// # Errors
    ///
    /// As [`hold`](Running::hold): unsupported for a name the run does not know.
    pub fn ask(
        &self,
        stage: usize,
        output: u32,
        name: &str,
        value: &Value,
    ) -> Result<(), ProviderError> {
        let reply = Arc::new(Reply::default());
        self.send(
            stage,
            Message::Ask {
                output,
                name: name.to_string(),
                value: value.clone(),
                reply: Some(Arc::clone(&reply)),
            },
        )?;
        reply.wait()
    }

    fn send(&self, stage: usize, message: Message) -> Result<(), ProviderError> {
        let mailbox = self
            .shared
            .stages
            .get(stage)
            .ok_or_else(|| crate::error::not_found("no such stage"))?;
        mailbox.send(message).map_err(|message| {
            drop(message);
            crate::error::gone("that stage has stopped")
        })
    }

    /// Waits for every thread, and answers how it ended.
    pub fn wait(mut self) -> Ended {
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        for link in self
            .shared
            .links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            link.clear();
        }
        let ended = self
            .shared
            .ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        ended
            .or_else(|| self.shared.take_later())
            .unwrap_or(Ended::Finished)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.shared.end(Ended::Cancelled);
            for thread in self.threads.drain(..) {
                let _ = thread.join();
            }
        }
        for link in self
            .shared
            .links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            link.clear();
        }
    }
}

fn failed(stage: Option<usize>, error: ProviderError) -> Ended {
    let again = crate::error::may_help_again(&error);
    Ended::Failed {
        stage,
        error,
        again,
    }
}

/// Whether everything that read from `links` is over: what is made for them is made for nobody.
fn nobody_reads(links: &[Arc<Link>]) -> bool {
    !links.is_empty() && links.iter().all(|link| link.is_closed())
}

fn run_feed(
    at: usize,
    mut feed: Box<dyn Feed>,
    waker: Waker,
    initial: Option<Map>,
    links: Vec<Arc<Link>>,
    shared: &Shared,
    options: Options,
) {
    let mailbox = Arc::clone(&shared.feeds[at]);
    if let Some(description) = initial {
        for link in &links {
            link.push_described(0, description.clone());
        }
    }
    let mut slots = Slots::new(options.batch);
    let mut more = true;
    let mut given = false;
    let mut mark = false;
    while !shared.stopped() {
        let seen = waker.generation();
        let mut moved = false;
        for message in mailbox.take() {
            moved = true;
            if let Message::Ask { name, value, .. } = message {
                feed.asked(&name, &value);
            }
        }
        if shared.finishing() {
            for link in &links {
                link.end();
            }
            break;
        }
        if nobody_reads(&links) {
            break;
        }
        if more && slots.is_empty() {
            match feed.feed(&mut slots, &waker) {
                Ok(still) => more = still,
                Err(error) => {
                    shared.end(failed(None, error));
                    break;
                }
            }
            if let Some(description) = feed.changed() {
                mark = given;
                for link in &links {
                    link.push_described(0, description.clone());
                }
                moved = true;
            }
        }
        let handed = (|| -> Result<(), ProviderError> {
            while let Some(mut unit) = slots.take() {
                if links.is_empty() {
                    drop(unit);
                    continue;
                }
                if mark {
                    unit.set_flags(unit.flags() | flags::CHANGED);
                }
                match push_all(links.iter(), 0, unit, options.live)? {
                    None => {
                        moved = true;
                        given = true;
                        mark = false;
                    }
                    Some(unit) => {
                        let _ = slots.put(unit);
                        break;
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = handed {
            shared.end(failed(None, error));
            break;
        }
        if !more && slots.is_empty() {
            for link in &links {
                link.end();
            }
            break;
        }
        if !moved {
            waker.wait(seen);
        }
    }
    mailbox.close();
}

/// A stage's thread: its run, and the links around it.
struct StageWork {
    at: usize,
    run: RunHandle,
    waker: Waker,
    inputs: Vec<Arc<Link>>,
    sources: Vec<Source>,
    known: Vec<Option<Map>>,
    outputs: Vec<(u32, Arc<Link>)>,
    rest: Option<Arc<Link>>,
}

/// One output of a stage, as its thread sees it.
#[derive(Default)]
struct Out {
    ended: bool,
    /// The description last handed on.
    last: Option<Map>,
    /// Whether a unit was handed on.
    given: bool,
    /// The next unit handed on is the first after a change.
    mark: bool,
}

/// Why a stage's thread stopped early.
enum Stop {
    Failed(ProviderError),
    Changed { input: u32, description: Map },
}

impl From<ProviderError> for Stop {
    fn from(error: ProviderError) -> Stop {
        Stop::Failed(error)
    }
}

fn run_stage(work: StageWork, shared: &Shared, options: Options) {
    let StageWork {
        at,
        mut run,
        waker,
        inputs,
        sources,
        mut known,
        outputs,
        rest,
    } = work;
    let mailbox = Arc::clone(&shared.stages[at]);
    let mut pending: Vec<Slots> = inputs.iter().map(|_| Slots::new(options.batch)).collect();
    let mut input_ended: Vec<bool> = alloc::vec![false; inputs.len()];
    let readers: Vec<Arc<Link>> = outputs
        .iter()
        .map(|(_, link)| link)
        .chain(rest.as_ref())
        .cloned()
        .collect();
    let mut out_slots = Slots::new(options.batch);
    let mut outs: Vec<Out> = Vec::with_capacity(64);
    // The output whose units in `out_slots` wait for room downstream: they stay there, so nothing is allocated.
    let mut held: Option<u32> = None;
    let mut count = 0u32;
    let outcome: Result<bool, Stop> = (|| {
        while !shared.stopped() {
            let seen = waker.generation();
            let mut moved = false;
            for message in mailbox.take() {
                moved = true;
                answer(&mut run, message, &sources, shared)?;
            }
            if nobody_reads(&readers) {
                let _ = run.cancel();
                return Ok(true);
            }
            for (index, link) in inputs.iter().enumerate() {
                let slots = &mut pending[index];
                let (described, over) = if slots.is_empty() {
                    link.pop_into(slots)
                } else {
                    (None, false)
                };
                if let Some(description) = described {
                    moved = true;
                    match &known[index] {
                        Some(now) if *now == description => {}
                        None => known[index] = Some(description),
                        Some(_) => match run.described(index as u32, &description) {
                            Ok(()) => known[index] = Some(description),
                            Err(error) if crate::error::is_unsupported(&error) => {
                                return Err(Stop::Changed {
                                    input: index as u32,
                                    description,
                                });
                            }
                            Err(error) => return Err(Stop::Failed(error)),
                        },
                    }
                    continue;
                }
                if !slots.is_empty() {
                    let answer = run.offer(index as u32, slots)?;
                    moved |= answer.count > 0;
                    if answer.asks {
                        hand_on_asks(&mut run, &sources, shared)?;
                    }
                } else if over && !input_ended[index] {
                    run.end(index as u32)?;
                    input_ended[index] = true;
                    moved = true;
                }
            }
            // What waited for room goes first.
            if let Some(output) = held {
                let out = &mut outs[output as usize];
                moved |= deliver(
                    output,
                    &mut out_slots,
                    out,
                    &outputs,
                    rest.as_ref(),
                    options,
                )?;
                if out_slots.is_empty() {
                    held = None;
                }
            }
            if held.is_none() {
                let now = run.outputs()?;
                if now > count {
                    count = now;
                    while outs.len() < count as usize {
                        outs.push(Out::default());
                    }
                }
                for output in 0..count {
                    let out = &mut outs[output as usize];
                    if out.ended {
                        continue;
                    }
                    let answer = run.pull(output, &mut out_slots)?;
                    if answer.asks {
                        hand_on_asks(&mut run, &sources, shared)?;
                    }
                    if (answer.changed || (answer.count > 0 && out.last.is_none()))
                        && let Ok(description) = run.describe(output)
                        && out.last.as_ref() != Some(&description)
                    {
                        out.mark = out.given;
                        for link in links_of(output, &outputs, rest.as_ref()) {
                            link.push_described(output, description.clone());
                        }
                        out.last = Some(description);
                        moved = true;
                    }
                    if answer.count > 0 {
                        moved = true;
                        deliver(
                            output,
                            &mut out_slots,
                            out,
                            &outputs,
                            rest.as_ref(),
                            options,
                        )?;
                    }
                    if answer.ended {
                        out.ended = true;
                        moved = true;
                    }
                    if !out_slots.is_empty() {
                        held = Some(output);
                        break;
                    }
                }
            }
            if held.is_none() && count > 0 && outs.iter().all(|out| out.ended) {
                for (_, link) in &outputs {
                    link.end();
                }
                if let Some(rest) = &rest {
                    rest.end();
                }
                return Ok(true);
            }
            if !moved {
                waker.wait(seen);
            }
        }
        Ok(false)
    })();
    mailbox.close();
    // How the stage failed, and whether what it made goes through the chain before the chain ends.
    let failure = match outcome {
        Err(Stop::Failed(error)) => {
            let through = crate::error::is_clock_went_back(&error);
            Some((failed(Some(at), error), through))
        }
        Err(Stop::Changed { input, description }) => {
            let how = Ended::Changed {
                stage: at,
                input,
                description,
            };
            Some((how, false))
        }
        Ok(_) => None,
    };
    match failure {
        // While the chain finishes, a stage that fails ends its own part alone: what is queued still goes on.
        Some((how, through)) if through || shared.finishing() => {
            // What waited for room is the last it gives; its outputs then end as ever.
            if let Some(output) = held {
                while !out_slots.is_empty() && !shared.stopped() {
                    let seen = waker.generation();
                    let out = &mut outs[output as usize];
                    match deliver(
                        output,
                        &mut out_slots,
                        out,
                        &outputs,
                        rest.as_ref(),
                        options,
                    ) {
                        Ok(true) => {}
                        Ok(false) => waker.wait(seen),
                        Err(_) => break,
                    }
                }
            }
            for link in &inputs {
                link.close();
            }
            shared.finish(how);
            for (_, link) in &outputs {
                link.end();
            }
            if let Some(rest) = &rest {
                rest.end();
            }
            let _ = run.cancel();
        }
        Some((how, _)) => shared.end(how),
        // It may have ended before its input did: whoever fills that is let go.
        None => {
            for link in &inputs {
                link.close();
            }
        }
    }
    if shared.stopped() {
        let _ = run.cancel();
    }
    drop(pending);
    drop(out_slots);
    drop(run);
}

/// Answers a message on the stage's own thread.
fn answer(
    run: &mut RunHandle,
    message: Message,
    sources: &[Source],
    shared: &Shared,
) -> Result<(), ProviderError> {
    match message {
        Message::Hold {
            output,
            limit,
            reply,
        } => reply.give(run.hold(output, limit)),
        Message::Ask {
            output,
            name,
            value,
            reply: Some(reply),
        } => reply.give(run.ask(output, &name, &value)),
        Message::Ask {
            output,
            name,
            value,
            reply: None,
        } => match run.ask(output, &name, &value) {
            Ok(()) => {}
            Err(error) if crate::error::is_unsupported(&error) => {
                for source in sources {
                    shared.ask_of(*source, &name, &value);
                }
            }
            Err(error) => return Err(error),
        },
    }
    Ok(())
}

/// Hands what the run asks of what feeds it to the stages or feeds before it.
fn hand_on_asks(
    run: &mut RunHandle,
    sources: &[Source],
    shared: &Shared,
) -> Result<(), ProviderError> {
    for ask in run.asking()? {
        if let Some(source) = sources.get(ask.input as usize) {
            shared.ask_of(*source, &ask.name, &ask.value);
        }
    }
    Ok(())
}

/// The links of `output`: every taker named for it, else the rest's.
fn links_of<'a>(
    output: u32,
    outputs: &'a [(u32, Arc<Link>)],
    rest: Option<&'a Arc<Link>>,
) -> Vec<&'a Arc<Link>> {
    let named: Vec<&Arc<Link>> = outputs
        .iter()
        .filter(|(at, _)| *at == output)
        .map(|(_, link)| link)
        .collect();
    if named.is_empty() {
        rest.into_iter().collect()
    } else {
        named
    }
}

/// Hands the units of `slots` to the links of `output` (every one of them: a tee), as many as there is room for.
/// Answers whether any moved.
fn deliver(
    output: u32,
    slots: &mut Slots,
    out: &mut Out,
    outputs: &[(u32, Arc<Link>)],
    rest: Option<&Arc<Link>>,
    options: Options,
) -> Result<bool, ProviderError> {
    let named = outputs.iter().any(|(at, _)| *at == output);
    let mut moved = false;
    while let Some(mut unit) = slots.take() {
        if out.mark {
            unit.set_flags(unit.flags() | flags::CHANGED);
        }
        let left = if named {
            let links = outputs
                .iter()
                .filter(|(at, _)| *at == output)
                .map(|(_, link)| link);
            push_all(links, output, unit, options.live)?
        } else if let Some(rest) = rest {
            rest.push(output, unit, options.live).err()
        } else {
            drop(unit);
            None
        };
        match left {
            None => {
                moved = true;
                out.given = true;
                out.mark = false;
            }
            Some(unit) => {
                let _ = slots.put(unit);
                break;
            }
        }
    }
    Ok(moved)
}

/// Puts `unit` in every link of `links`: the unit itself in the first, and a share of it (or a copy) in each other.
/// Hands it back untouched when one of them has no room; only this thread puts into them, so room seen stays.
///
/// # Errors
///
/// Bad value: the unit must go to several and can be neither shared nor copied.
fn push_all<'a>(
    links: impl Iterator<Item = &'a Arc<Link>> + Clone,
    output: u32,
    mut unit: Unit,
    live: bool,
) -> Result<Option<Unit>, ProviderError> {
    if !links.clone().all(|link| link.has_room(live)) {
        return Ok(Some(unit));
    }
    let mut links = links;
    let Some(first) = links.next() else {
        drop(unit);
        return Ok(None);
    };
    for link in links {
        let another = match unit.share() {
            Some(another) => another,
            None => unit.copy().ok_or_else(|| {
                crate::error::bad_value(
                    "a unit fed to several steps can be neither shared by its owner nor copied",
                )
            })?,
        };
        if let Err(back) = link.push(output, another, live) {
            drop(back);
        }
    }
    Ok(first.push(output, unit, live).err())
}

fn run_drain(
    mut drain: Box<dyn Drain>,
    output: u32,
    waker: Waker,
    link: Arc<Link>,
    shared: &Shared,
) {
    while !shared.stopped() {
        let seen = waker.generation();
        let (item, over) = link.pop();
        match item {
            Some(Item::Unit(from, unit)) => {
                let named = if output == u32::MAX { from } else { output };
                if drain.take(named, unit).is_err() {
                    shared.end(Ended::ReaderGone);
                    return;
                }
                continue;
            }
            Some(Item::Described(from, description, _)) => {
                let named = if output == u32::MAX { from } else { output };
                drain.described(named, &description);
                continue;
            }
            None => {}
        }
        if over {
            drain.end(output);
            break;
        }
        waker.wait(seen);
    }
}
