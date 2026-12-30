//! For tests: a pass-through step, a queue any test flow is built on, a mock device whose surfaces are ready late,
//! feeds and drains that count, and the contract suite every step runs. Never needed by a step at run time.

#![forbid(unsafe_code)]

use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use guatiao::Map;
use guatiao::library::{Object, ProviderError};

use crate::flow::{Flow, into_run};
use crate::kinds::{Run, Signal, Step, moved, readiness};
use crate::model::{Cost, Edge, Edges, Input, Open, Output, Progress};
use crate::run::{Drain, Feed, Gone, Waker};
use crate::unit::{Batch, Owner, Part, Pool, RawUnit, Slots, Unit, buffer, flags, unit_of_handle};

pub mod receivers;

/// A bounded queue of units between a run's input and its output: what a test flow is built on. Made once; moving
/// units through it allocates nothing.
#[derive(Debug)]
pub struct Queue {
    units: VecDeque<Unit>,
    room: usize,
    ended: bool,
    signal: Object<dyn Signal>,
    taken: u64,
    given: u64,
}

impl Queue {
    /// A queue of `room` units that wakes `signal`.
    pub fn new(room: usize, signal: Object<dyn Signal>) -> Queue {
        Queue {
            units: VecDeque::with_capacity(room.max(1)),
            room: room.max(1),
            ended: false,
            signal,
            taken: 0,
            given: 0,
        }
    }

    /// Takes units from the front of `batch`, through `each`, while there is room.
    pub fn offer(&mut self, batch: &mut Batch<'_>, mut each: impl FnMut(Unit) -> Unit) -> u64 {
        let mut count = 0u64;
        for at in 0..batch.capacity() {
            if self.units.len() >= self.room {
                break;
            }
            let Some(unit) = batch.take(at) else { break };
            self.units.push_back(each(unit));
            count += 1;
        }
        self.taken += count;
        if count > 0 {
            self.signal.wake();
        }
        let full = if self.units.len() >= self.room {
            moved::FULL
        } else {
            0
        };
        count | full
    }

    /// Fills the empty slots of `batch`; answers how many, with `ENDED` once the input ended and all is out.
    pub fn pull(&mut self, batch: &mut Batch<'_>) -> u64 {
        self.pull_most(batch, u64::MAX)
    }

    /// As [`pull`](Queue::pull), giving at most `most`.
    pub fn pull_most(&mut self, batch: &mut Batch<'_>, most: u64) -> u64 {
        let mut count = 0u64;
        for at in 0..batch.capacity() {
            if count >= most {
                break;
            }
            if batch.is_filled(at) {
                continue;
            }
            let Some(unit) = self.units.pop_front() else {
                break;
            };
            if let Err(unit) = batch.put_at(at, unit) {
                self.units.push_front(unit);
                break;
            }
            count += 1;
        }
        self.given += count;
        if count > 0 {
            self.signal.wake();
        }
        let ended = if self.ended && self.units.is_empty() {
            moved::ENDED
        } else {
            0
        };
        count | ended
    }

    /// Wakes its signal.
    pub fn wake(&self) {
        self.signal.wake();
    }

    /// No more input.
    pub fn end(&mut self) {
        self.ended = true;
        self.signal.wake();
    }

    /// What holds now.
    pub fn poll(&self) -> u32 {
        let mut bits = 0;
        if !self.units.is_empty() || self.ended {
            bits |= readiness::OUTPUT;
        }
        if self.units.len() < self.room && !self.ended {
            bits |= readiness::ROOM;
        }
        if self.ended && self.units.is_empty() {
            bits |= readiness::ENDED;
        }
        bits
    }

    /// Units taken so far.
    pub fn taken(&self) -> u64 {
        self.taken
    }

    /// Units given so far.
    pub fn given(&self) -> u64 {
        self.given
    }

    /// How far it is.
    pub fn progress(&self) -> Progress {
        Progress {
            taken: self.taken,
            given: self.given,
            ..Progress::default()
        }
    }

    /// Gives back everything it holds.
    pub fn clear(&mut self) {
        self.units.clear();
        self.ended = true;
    }
}

/// The request [`PassFlow`] knows: it counts each time it is asked.
pub const MARK: &str = "test.mark";

/// The property a [`PassStep`]'s output obeys while it runs: a limit on it changes its output's description before
/// the next unit.
pub const TURN: &str = "turn";

/// A run that hands each unit on as it came, and a change of its input's description on to its output in the
/// same place. It knows the request [`MARK`], and holds its output to limits on [`TURN`] while it runs.
#[derive(Debug)]
pub struct PassFlow {
    queue: Queue,
    description: Map,
    /// Changes not yet given: each holds from the unit that was the `n`th given.
    changes: VecDeque<(u64, Map)>,
    changed: bool,
    marks: Arc<AtomicU64>,
    ask_after: Option<u64>,
    asks: Vec<crate::model::Ask>,
}

impl PassFlow {
    /// Passes a flow described by `description`, holding up to `room` units.
    pub fn new(description: Map, room: usize, signal: Object<dyn Signal>) -> PassFlow {
        PassFlow {
            queue: Queue::new(room, signal),
            description,
            changes: VecDeque::new(),
            changed: false,
            marks: Arc::new(AtomicU64::new(0)),
            ask_after: None,
            asks: Vec::new(),
        }
    }

    /// The same, its output described by `description` from the `after`th unit it gives.
    #[must_use]
    pub fn changing(mut self, after: u64, description: Map) -> PassFlow {
        self.changes.push_back((after, description));
        self
    }

    /// The same, counting the [`MARK`]s it is asked in `marks`.
    #[must_use]
    pub fn counting(mut self, marks: Arc<AtomicU64>) -> PassFlow {
        self.marks = marks;
        self
    }

    /// The same, asking [`MARK`] of what feeds it once it took `after` units.
    #[must_use]
    pub fn asking_after(mut self, after: u64) -> PassFlow {
        self.ask_after = Some(after);
        self
    }

    fn change_at(&mut self, at: u64, description: Map) {
        let place = self
            .changes
            .iter()
            .position(|(from, _)| *from > at)
            .unwrap_or(self.changes.len());
        self.changes.insert(place, (at, description));
    }

    fn asks_bit(&self) -> u64 {
        if self.asks.is_empty() { 0 } else { moved::ASKS }
    }
}

impl Flow for PassFlow {
    fn poll(&mut self) -> u32 {
        let mut bits = self.queue.poll();
        if self.changed || !self.changes.is_empty() {
            bits |= readiness::OUTPUT | readiness::CHANGED;
            bits &= !readiness::ENDED;
        }
        if !self.asks.is_empty() {
            bits |= readiness::ASKS;
        }
        bits
    }

    fn offer(&mut self, _input: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let answer = self.queue.offer(units, |unit| unit);
        if let Some(after) = self.ask_after
            && self.queue.taken() >= after
        {
            self.ask_after = None;
            self.asks.push(crate::model::Ask::new(0, MARK));
            self.queue.wake();
        }
        Ok(answer | self.asks_bit())
    }

    fn pull(&mut self, _output: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        // A change whose first unit is next is given now, before it; once everything was given, every change left
        // is (a live chain may have dropped the units it was to come before).
        let over = self.queue.poll() & readiness::ENDED != 0;
        while self
            .changes
            .front()
            .is_some_and(|(from, _)| over || *from <= self.queue.given())
        {
            if let Some((_, description)) = self.changes.pop_front() {
                self.description = description;
                self.changed = true;
            }
        }
        let most = self
            .changes
            .front()
            .map_or(u64::MAX, |(from, _)| from - self.queue.given());
        let mut answer = self.queue.pull_most(units, most);
        if !self.changes.is_empty() {
            answer &= !moved::ENDED;
        }
        if core::mem::take(&mut self.changed) {
            answer |= moved::CHANGED;
        }
        Ok(answer | self.asks_bit())
    }

    fn end(&mut self, _input: u32) -> Result<(), ProviderError> {
        self.queue.end();
        Ok(())
    }

    fn described(&mut self, _input: u32, description: &Map) -> Result<(), ProviderError> {
        // Units taken and not yet given are read by the old one.
        let at = self.queue.taken();
        self.change_at(at, description.clone());
        Ok(())
    }

    fn hold(&mut self, output: u32, limit: crate::model::Limit) -> Result<(), ProviderError> {
        if output != 0 || limit.property != TURN {
            return Err(crate::error::unsupported(
                "only `turn` changes while it runs",
            ));
        }
        let mut description = self
            .changes
            .back()
            .map_or_else(|| self.description.clone(), |(_, last)| last.clone());
        limit
            .apply(&mut description)
            .ok_or_else(|| crate::error::bad_value("a comparison this step does not know"))?;
        let at = self.queue.given();
        self.change_at(at, description);
        self.queue.wake();
        Ok(())
    }

    fn ask(
        &mut self,
        _output: u32,
        name: &str,
        _value: &guatiao::Value,
    ) -> Result<(), ProviderError> {
        if name != MARK {
            return Err(crate::error::unsupported(
                "a request this step does not know",
            ));
        }
        self.marks.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn asking(&mut self) -> Vec<crate::model::Ask> {
        core::mem::take(&mut self.asks)
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, output: u32) -> Result<Map, ProviderError> {
        match output {
            0 => Ok(self.description.clone()),
            _ => Err(crate::error::not_found("a pass-through has one output")),
        }
    }

    fn progress(&mut self) -> Progress {
        self.queue.progress()
    }

    fn cancel(&mut self) {
        self.queue.clear();
        self.changes.clear();
    }
}

/// A step that passes a flow of one form through unchanged.
#[derive(Debug, Clone)]
pub struct PassStep {
    /// The form it passes.
    pub form: String,
    /// Its edge's name.
    pub name: String,
    /// The group it joins.
    pub joins: Option<String>,
    /// What it costs.
    pub cost: f32,
    /// After this many units, its output's description gains these properties.
    pub change: Option<(u64, Map)>,
    /// Its output says its units stand alone.
    pub alone: bool,
    /// It asks [`MARK`] of what feeds it once it took this many units.
    pub asks_after: Option<u64>,
    /// The [`MARK`]s it was asked, by every run of it.
    pub marks: Arc<AtomicU64>,
}

impl PassStep {
    /// Passes `form`.
    pub fn new(form: &str) -> PassStep {
        PassStep {
            form: form.to_string(),
            name: "pass".to_string(),
            joins: None,
            cost: 1.0,
            change: None,
            alone: false,
            asks_after: None,
            marks: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Step for PassStep {
    fn edges(&self) -> Result<Edges, ProviderError> {
        Ok(Edges {
            step: "pass".to_string(),
            edges: alloc::vec![Edge {
                name: self.name.clone(),
                takes: alloc::vec![Input::of(&self.form)],
                gives: alloc::vec![
                    Output::of(&self.form)
                        .keeping(0)
                        .obeying_changes(TURN, &[crate::model::compare::EXACTLY])
                ],
                cost: Cost {
                    per_unit: self.cost,
                    ..Cost::default()
                },
                streams: true,
                joins: self.joins.clone(),
                ..Edge::default()
            }],
            why: None,
        })
    }

    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        let mut description = open
            .inputs
            .first()
            .map(|flow| flow.description.clone())
            .unwrap_or_default();
        if self.alone {
            description.set(crate::model::property::ALONE, true);
        }
        let mut flow =
            PassFlow::new(description.clone(), 16, signal).counting(Arc::clone(&self.marks));
        if let Some((after, more)) = &self.change {
            for entry in more.iter() {
                description.set(entry.key(), entry.value().clone());
            }
            flow = flow.changing(*after, description);
        }
        if let Some(after) = self.asks_after {
            flow = flow.asking_after(after);
        }
        Ok(into_run(flow))
    }
}

/// A run that holds every unit it takes until its input ends, then gives them all, in the order of their `start`:
/// what a step that reorders does (units handled in one order, placed in another). Before the end it answers
/// "nothing yet", never "ended".
#[derive(Debug)]
pub struct HoldFlow {
    held: Vec<Unit>,
    room: usize,
    ended: bool,
    /// Asked to give what it holds without ending ([`GIVE_HELD`](crate::model::request::GIVE_HELD)).
    giving: bool,
    sorted: bool,
    description: Map,
    signal: Object<dyn Signal>,
}

impl Flow for HoldFlow {
    fn poll(&mut self) -> u32 {
        let mut bits = 0;
        if self.giving {
            bits |= readiness::OUTPUT;
        } else if self.ended {
            bits |= readiness::OUTPUT;
            if self.held.is_empty() {
                bits |= readiness::ENDED;
            }
        } else if self.held.len() < self.room {
            bits |= readiness::ROOM;
        }
        bits
    }

    fn offer(&mut self, _input: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut count = 0;
        for at in 0..units.capacity() {
            if self.held.len() >= self.room || self.giving {
                break;
            }
            let Some(unit) = units.take(at) else { break };
            self.held.push(unit);
            count += 1;
        }
        let full = if self.held.len() >= self.room || self.giving {
            moved::FULL
        } else {
            0
        };
        Ok(count | full)
    }

    fn pull(&mut self, _output: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        if !self.ended && !self.giving {
            return Ok(0);
        }
        if !self.sorted {
            // Latest first, so the earliest is popped from the back first.
            self.held
                .sort_by_key(|unit| core::cmp::Reverse(unit.start()));
            self.sorted = true;
        }
        let mut count = 0u64;
        for at in 0..units.capacity() {
            if units.is_filled(at) {
                continue;
            }
            let Some(unit) = self.held.pop() else { break };
            if let Err(unit) = units.put_at(at, unit) {
                self.held.push(unit);
                break;
            }
            count += 1;
        }
        if count > 0 {
            self.signal.wake();
        }
        if self.giving && self.held.is_empty() {
            // Given: it takes input again.
            self.giving = false;
            self.sorted = false;
            self.signal.wake();
        }
        let ended = if self.ended && self.held.is_empty() {
            moved::ENDED
        } else {
            0
        };
        Ok(count | ended)
    }

    fn end(&mut self, _input: u32) -> Result<(), ProviderError> {
        self.ended = true;
        self.signal.wake();
        Ok(())
    }

    fn ask(
        &mut self,
        _output: u32,
        name: &str,
        _value: &guatiao::Value,
    ) -> Result<(), ProviderError> {
        if name != crate::model::request::GIVE_HELD {
            return Err(crate::error::unsupported("a request it does not know"));
        }
        if !self.ended && !self.held.is_empty() {
            self.giving = true;
            self.signal.wake();
        }
        Ok(())
    }

    fn described(&mut self, _input: u32, description: &Map) -> Result<(), ProviderError> {
        if self.held.is_empty() {
            self.description = description.clone();
            Ok(())
        } else {
            Err(crate::error::unsupported("a change while units are held"))
        }
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, _output: u32) -> Result<Map, ProviderError> {
        Ok(self.description.clone())
    }

    fn cancel(&mut self) {
        self.held.clear();
        self.ended = true;
    }
}

/// A step of one edge, `hold`, that runs a [`HoldFlow`] of `form` holding up to `room` units.
#[derive(Debug, Clone)]
pub struct HoldStep {
    /// The form it holds.
    pub form: String,
    /// The most units it holds.
    pub room: usize,
}

impl Step for HoldStep {
    fn edges(&self) -> Result<Edges, ProviderError> {
        Ok(Edges {
            step: "hold".to_string(),
            edges: alloc::vec![Edge {
                name: "hold".to_string(),
                takes: alloc::vec![Input::of(&self.form)],
                gives: alloc::vec![Output::of(&self.form).keeping(0)],
                ..Edge::default()
            }],
            why: None,
        })
    }

    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        Ok(into_run(HoldFlow {
            held: Vec::with_capacity(self.room),
            room: self.room.max(1),
            ended: false,
            giving: false,
            sorted: false,
            description: open
                .inputs
                .first()
                .map(|flow| flow.description.clone())
                .unwrap_or_default(),
            signal,
        }))
    }
}

/// A feed of `count` units from a pool of `size`-byte buffers, each filled with its number's low byte, the last
/// marked [`LAST`](flags::LAST). Waits for the pool when every buffer is out.
#[derive(Debug)]
pub struct PoolFeed {
    pool: Pool,
    waiting: Arc<Mutex<Option<Waker>>>,
    sent: u64,
    count: u64,
    len: usize,
}

impl PoolFeed {
    /// `count` units of `len` bytes from a pool of `buffers` buffers.
    pub fn new(buffers: usize, len: usize, count: u64) -> PoolFeed {
        let waiting: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let told = Arc::clone(&waiting);
        let pool = Pool::with_return(
            buffers,
            len,
            Arc::new(move || {
                if let Some(waker) = told.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                    waker.wake();
                }
            }),
        );
        PoolFeed {
            pool,
            waiting,
            sent: 0,
            count,
            len,
        }
    }

    /// How many of its buffers are out: zero once every unit was given back.
    pub fn out(&self) -> Arc<dyn Fn() -> usize + Send + Sync> {
        let pool = self.pool.share();
        Arc::new(move || pool.out())
    }
}

impl Feed for PoolFeed {
    fn feed(&mut self, out: &mut Slots, waker: &Waker) -> Result<bool, ProviderError> {
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.is_none() {
                *waiting = Some(waker.clone());
            }
        }
        while self.sent < self.count && !out.is_full() {
            let Some(mut unit) = self.pool.take() else {
                break;
            };
            let byte = self.sent as u8;
            if let Some(bytes) = unit.bytes_mut(0) {
                bytes[..self.len].fill(byte);
            }
            unit.set_len(0, self.len as u64);
            unit.set_place(self.sent as i64, 1);
            let mut set = flags::BEGINS;
            if self.sent + 1 == self.count {
                set |= flags::LAST;
            }
            unit.set_flags(set);
            self.sent += 1;
            if let Err(unit) = out.put(unit) {
                drop(unit);
                break;
            }
        }
        Ok(self.sent < self.count)
    }
}

/// A drain that counts what it is given and keeps nothing, or gives up after `stop_after` units (its reader gone).
#[derive(Debug, Clone, Default)]
pub struct CountingDrain {
    /// Units taken.
    pub units: Arc<AtomicU64>,
    /// The sum of every byte taken, to check what came through.
    pub sum: Arc<AtomicU64>,
    /// Outputs ended.
    pub ended: Arc<AtomicU64>,
    /// The output each unit came from, in order, when kept.
    pub outputs: Arc<Mutex<Vec<u32>>>,
    /// After this many units the reader is gone.
    pub stop_after: Option<u64>,
    /// The flags of the last unit.
    pub last_flags: Arc<AtomicU64>,
}

impl Drain for CountingDrain {
    fn take(&mut self, output: u32, unit: Unit) -> Result<(), Gone> {
        let had = self.units.fetch_add(1, Ordering::AcqRel);
        if self.stop_after.is_some_and(|most| had >= most) {
            return Err(Gone);
        }
        if let Some(bytes) = unit.bytes(0) {
            let sum: u64 = bytes.iter().map(|byte| u64::from(*byte)).sum();
            self.sum.fetch_add(sum, Ordering::AcqRel);
        }
        self.last_flags
            .store(u64::from(unit.flags()), Ordering::Release);
        if let Ok(mut outputs) = self.outputs.try_lock()
            && outputs.len() < outputs.capacity()
        {
            outputs.push(output);
        }
        Ok(())
    }

    fn end(&mut self, _output: u32) {
        self.ended.fetch_add(1, Ordering::AcqRel);
    }
}

/// A mock device: surfaces that are ready only after they are asked a number of times, counted while out.
#[derive(Debug, Default)]
pub struct MockDevice {
    /// Surfaces out now.
    pub out: AtomicI64,
    /// Surfaces made.
    pub made: AtomicU64,
    /// How often a surface was asked before it was ready.
    pub early: AtomicU64,
    /// How many asks a surface needs before it is ready.
    pub late_by: AtomicUsize,
    /// Whether its surfaces may be shared: each share counts as one more out.
    pub shares: core::sync::atomic::AtomicBool,
    /// Whether its surfaces are shown rather than read ([`Unit::present`]): each shown is given back.
    pub shows: core::sync::atomic::AtomicBool,
    /// Surfaces shown.
    pub shown: AtomicU64,
}

/// The surface kind of [`MockDevice`].
pub const MOCK_SURFACE: &str = "mock.surface";

/// A surface's own count of asks, kept in its part's `offset`'s place: the token says which.
#[derive(Debug, Default)]
struct Asks(Mutex<Vec<usize>>);

/// The owner of a [`MockDevice`]'s surfaces.
#[derive(Debug)]
pub struct MockSurfaces {
    device: Arc<MockDevice>,
    asks: Asks,
}

impl Owner for MockSurfaces {
    fn release(&self, _unit: &RawUnit) {
        self.device.out.fetch_sub(1, Ordering::AcqRel);
    }

    fn ready(&self, unit: &RawUnit) -> i32 {
        let mut asks = self.asks.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = unit.token as usize;
        if at >= asks.len() {
            return 1;
        }
        asks[at] += 1;
        if asks[at] > self.device.late_by.load(Ordering::Acquire) {
            1
        } else {
            self.device.early.fetch_add(1, Ordering::AcqRel);
            0
        }
    }

    fn share(&self, unit: &RawUnit) -> Option<RawUnit> {
        if !self.device.shares.load(Ordering::Acquire) {
            return None;
        }
        self.device.out.fetch_add(1, Ordering::AcqRel);
        Some(*unit)
    }

    fn present(&self, _unit: &RawUnit) -> bool {
        if !self.device.shows.load(Ordering::Acquire) {
            return false;
        }
        self.device.shown.fetch_add(1, Ordering::AcqRel);
        self.device.out.fetch_sub(1, Ordering::AcqRel);
        true
    }
}

impl MockDevice {
    /// A device whose surfaces are ready after `late_by` asks.
    pub fn new(late_by: usize) -> Arc<MockDevice> {
        Arc::new(MockDevice {
            late_by: AtomicUsize::new(late_by),
            ..MockDevice::default()
        })
    }

    /// The owner its surfaces are given back to, with room to count asks for `most` surfaces.
    pub fn surfaces(self: &Arc<MockDevice>, most: usize) -> Arc<MockSurfaces> {
        Arc::new(MockSurfaces {
            device: Arc::clone(self),
            asks: Asks(Mutex::new(alloc::vec![0; most])),
        })
    }

    /// A new surface of `owner`, numbered `token` (below the `most` it was made for).
    pub fn surface(&self, owner: &Arc<MockSurfaces>, token: u64) -> Unit {
        self.out.fetch_add(1, Ordering::AcqRel);
        self.made.fetch_add(1, Ordering::AcqRel);
        if let Some(asks) = owner
            .asks
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(token as usize)
        {
            *asks = 0;
        }
        unit_of_handle(owner, buffer::SURFACE, &[Part::EMPTY], 1, token)
    }
}

/// Runs a test's `body` on a thread of its own, failing with words when it has not finished within `seconds`: a
/// test that joins a chain fails rather than hangs.
///
/// # Panics
///
/// When `body` panics (its panic, carried on), or when it has not finished in time.
pub fn within(seconds: u64, body: impl FnOnce() + Send + 'static) {
    use std::sync::mpsc::RecvTimeoutError;
    let (done, finished) = std::sync::mpsc::channel();
    // Named as the test's own thread, so what a thread says of itself names the test.
    let mut builder = std::thread::Builder::new();
    if let Some(name) = std::thread::current().name() {
        builder = builder.name(name.to_string());
    }
    let thread = builder
        .spawn(move || {
            body();
            let _ = done.send(());
        })
        .expect("a thread for the test's body");
    // Under Miri, time passes by instructions run, a hundred times slower or more: the deadline is that much later.
    let limit = if cfg!(miri) {
        seconds.saturating_mul(100)
    } else {
        seconds
    };
    match finished.recv_timeout(core::time::Duration::from_secs(limit)) {
        Ok(()) => thread.join().expect("the test's body"),
        Err(RecvTimeoutError::Disconnected) => match thread.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("the test's body ended without saying so"),
        },
        Err(RecvTimeoutError::Timeout) => {
            panic!("hung: not finished within {limit} s")
        }
    }
}

/// The rules every step keeps, checked on one of its edges: what any engine is accepted by, wherever its crate lives,
/// in one call. `open` opens the edge; `input` makes the units it is offered, fresh each time the suite asks. Every
/// unit offered is [counted](crate::unit::counted), so a unit kept or given back twice is caught. Half-way through
/// its input it is asked to [give what it holds](crate::model::request::GIVE_HELD): done or unsupported, and no
/// output ends before its input does. Units it gives are held until it gives no more, and the oldest then let go: a
/// run may stop at a number held outside, and goes on when one is given back.
///
/// It checks that the step says what it does (an edge by each name opened, or why there is none); that a run answers
/// at once; that, driven on the caller's own thread one unit at a time, it gives everything it holds after its input
/// ends and only then says it ended, never "nothing yet" for "finished", and gives nothing after; that units it gave
/// stay readable after the run is dropped and may be given back from another thread; that a chain at depth 1 and
/// batch 1, live and not, finishes; that cancelling half-way gives back everything; that a changed description of its
/// input is taken or refused as unsupported; that a limit on a property it does not change while it runs, and a
/// request it does not know, are refused as unsupported; and that every unit offered was given back, every time.
///
/// # Errors
///
/// What failed, for a person.
pub fn suite(step: &dyn Step, open: &Open, input: &dyn Fn() -> Vec<Unit>) -> Result<(), String> {
    use crate::error::is_unsupported;
    let edges = step
        .edges()
        .map_err(|error| alloc::format!("edges: {error:?}"))?;
    if edges.edges.is_empty() && edges.why.is_none() {
        return Err("a step with no edge says why".to_string());
    }
    let mut opened = Vec::new();
    for name in &open.edges {
        let edge = edges
            .edges
            .iter()
            .find(|edge| edge.name == *name)
            .ok_or_else(|| alloc::format!("no edge `{name}`"))?;
        opened.push(edge.clone());
    }
    let out = Arc::new(AtomicI64::new(0));
    let counted = |units: Vec<Unit>| -> Vec<Unit> {
        units
            .into_iter()
            .map(|unit| crate::unit::counted(unit, &out))
            .collect()
    };
    let given_back = |when: &str| -> Result<(), String> {
        match out.load(Ordering::Acquire) {
            0 => Ok(()),
            held => Err(alloc::format!(
                "{when}: {held} units offered were not given back"
            )),
        }
    };

    // On the caller's own thread, one unit at a time.
    let (kept, given) = {
        let (signal, woken) = Woken::new();
        let mut run = crate::flow::RunHandle::new(
            step.open(open.clone(), signal)
                .map_err(|error| alloc::format!("open: {error:?}"))?,
        );
        run.poll()
            .map_err(|error| alloc::format!("poll: {error:?}"))?;
        let outputs = run
            .outputs()
            .map_err(|error| alloc::format!("outputs: {error:?}"))?;
        for output in 0..outputs {
            if let Err(error) = run.describe(output)
                && error.status != guatiao::Status::GUATIAO_ERR_NOT_FOUND
            {
                return Err(alloc::format!(
                    "describe {output}: not yet described is not found, not {error:?}"
                ));
            }
        }
        let driven = drive(&mut run, counted(input()), &woken)?;
        drop(run);
        driven
    };
    if given == 0 {
        return Err("the edge gave nothing for the input given".to_string());
    }
    for unit in &kept {
        if unit.buffer() == buffer::MEMORY && !unit.parts().is_empty() && unit.bytes(0).is_none() {
            return Err("a unit given is not readable after the run was dropped".to_string());
        }
    }
    std::thread::spawn(move || drop(kept))
        .join()
        .map_err(|_| "giving units back from another thread panicked".to_string())?;
    given_back("driven by hand")?;

    // Through a chain at depth 1 and batch 1, live and not.
    for live in [false, true] {
        let waker = Waker::new();
        let run = step
            .open(open.clone(), waker.signal())
            .map_err(|error| alloc::format!("open: {error:?}"))?;
        let mut chain = crate::run::Chain::new(crate::run::Options {
            depth: 1,
            batch: 1,
            live,
        });
        let fed = chain.feed(Box::new(Given(counted(input()).into())));
        let stage = chain.stage(
            run,
            alloc::vec![crate::plan::Source {
                stage: None,
                at: fed,
            }],
            waker,
        );
        chain.drain_rest(stage, Box::new(CountingDrain::default()));
        let running = chain
            .start()
            .map_err(|error| alloc::format!("start: {error:?}"))?;
        match running.wait() {
            crate::run::Ended::Finished => {}
            other => return Err(alloc::format!("a chain at depth 1, live {live}: {other:?}")),
        }
        given_back(if live { "a live chain" } else { "a chain" })?;
    }

    // Cancelled half-way.
    {
        let mut run = crate::flow::RunHandle::new(
            step.open(open.clone(), crate::flow::no_signal())
                .map_err(|error| alloc::format!("open: {error:?}"))?,
        );
        let units = counted(input());
        let half = units.len().div_ceil(2);
        let mut slots = Slots::new(half.max(1));
        for unit in units.into_iter().take(half) {
            let _ = slots.put(unit);
        }
        run.offer(0, &mut slots)
            .map_err(|error| alloc::format!("offer: {error:?}"))?;
        drop(slots);
        run.cancel()
            .map_err(|error| alloc::format!("cancel: {error:?}"))?;
        drop(run);
        given_back("cancelled")?;
    }

    // A changed description, a limit and a request it does not know.
    {
        let mut run = crate::flow::RunHandle::new(
            step.open(open.clone(), crate::flow::no_signal())
                .map_err(|error| alloc::format!("open: {error:?}"))?,
        );
        let mut changed = open
            .inputs
            .first()
            .map(|flow| flow.description.clone())
            .unwrap_or_default();
        changed.set("cibucan.suite", 1u64);
        if let Err(error) = run.described(0, &changed)
            && !is_unsupported(&error)
        {
            return Err(alloc::format!(
                "a changed description is taken or refused as unsupported, not {error:?}"
            ));
        }
        let refused = |answer: Result<(), ProviderError>, what: &str| match answer {
            Err(error) if is_unsupported(&error) => Ok(()),
            other => Err(alloc::format!("{what}: unsupported, not {other:?}")),
        };
        refused(
            run.hold(0, crate::model::Limit::at_most("cibucan.suite.none", 1)),
            "a limit on a property it does not obey",
        )?;
        for edge in &opened {
            for output in &edge.gives {
                for obeys in output.obeys.iter().filter(|obeys| !obeys.changes) {
                    let compare = obeys.compare.first().map_or("at_most", String::as_str);
                    refused(
                        run.hold(0, crate::model::Limit::new(&obeys.property, compare, 1u64)),
                        &alloc::format!(
                            "`{}`, which does not change while it runs",
                            obeys.property
                        ),
                    )?;
                }
            }
        }
        refused(
            run.ask(0, "cibucan.suite.unknown", &guatiao::Value::null()),
            "a request it does not know",
        )?;
        run.asking()
            .map_err(|error| alloc::format!("asking: {error:?}"))?;
        run.cancel()
            .map_err(|error| alloc::format!("cancel: {error:?}"))?;
    }
    given_back("at the end")
}

/// A signal that counts its wakes and lets a caller wait for the next.
struct Woken {
    count: Mutex<u64>,
    changed: std::sync::Condvar,
}

impl Woken {
    fn new() -> (Object<dyn Signal>, Arc<Woken>) {
        let woken = Arc::new(Woken {
            count: Mutex::new(0),
            changed: std::sync::Condvar::new(),
        });
        let told = Arc::clone(&woken);
        let signal = crate::flow::signal(move || {
            *told.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            told.changed.notify_all();
        });
        (signal, woken)
    }

    fn seen(&self) -> u64 {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a wake after `seen`: `false` when none came within a minute, a bound for a test, never a run's.
    fn wait(&self, seen: u64) -> bool {
        self.within(seen, core::time::Duration::from_secs(60))
    }

    /// Waits for a wake after `seen`, or gives back the oldest of `kept` when none comes soon: the run may wait for
    /// that. `false` when nothing is held and none came.
    fn wait_or_let_go(&self, seen: u64, kept: &mut VecDeque<Unit>) -> bool {
        if kept.is_empty() {
            return self.wait(seen);
        }
        if !self.within(seen, core::time::Duration::from_millis(200)) {
            drop(kept.pop_front());
        }
        true
    }

    fn within(&self, seen: u64, most: core::time::Duration) -> bool {
        let count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let (_count, timeout) = self
            .changed
            .wait_timeout_while(count, most, |now| *now == seen)
            .unwrap_or_else(PoisonError::into_inner);
        !timeout.timed_out()
    }
}

/// Offers `units` one at a time, ends the input, and pulls every output until it ends: the last units that came out,
/// as many as the run let be held, and how many came in all.
fn drive(
    run: &mut crate::flow::RunHandle,
    units: Vec<Unit>,
    woken: &Woken,
) -> Result<(VecDeque<Unit>, u64), String> {
    // Half-way it is asked to give what it holds; known or not, nothing ends before the input does.
    let give_at = units.len() / 2;
    let mut asked = false;
    let mut kept = VecDeque::new();
    let mut given = 0u64;
    let mut one = Slots::new(1);
    let mut ended: Vec<bool> = Vec::new();
    let mut pull = |run: &mut crate::flow::RunHandle,
                    kept: &mut VecDeque<Unit>,
                    ended: &mut Vec<bool>|
     -> Result<bool, String> {
        let outputs = run
            .outputs()
            .map_err(|error| alloc::format!("outputs: {error:?}"))?;
        ended.resize(outputs as usize, false);
        let mut moved = false;
        for output in 0..outputs {
            let mut out = Slots::new(1);
            let answer = run
                .pull(output, &mut out)
                .map_err(|error| alloc::format!("pull {output}: {error:?}"))?;
            if answer.count > 0 && ended[output as usize] {
                return Err(alloc::format!(
                    "output {output} gave a unit after it said it ended"
                ));
            }
            while let Some(unit) = out.take() {
                kept.push_back(unit);
                given += 1;
                moved = true;
            }
            if answer.ended && !ended[output as usize] {
                ended[output as usize] = true;
                moved = true;
            }
        }
        Ok(moved)
    };
    for (at, unit) in units.into_iter().enumerate() {
        if at == give_at && at > 0 {
            match run.ask(0, crate::model::request::GIVE_HELD, &guatiao::Value::null()) {
                Ok(()) => asked = true,
                Err(error) if crate::error::is_unsupported(&error) => {}
                Err(error) => {
                    return Err(alloc::format!(
                        "asked to give what it holds: done or unsupported, not {error:?}"
                    ));
                }
            }
        }
        let _ = one.put(unit);
        while !one.is_empty() {
            let seen = woken.seen();
            let answer = run
                .offer(0, &mut one)
                .map_err(|error| alloc::format!("offer: {error:?}"))?;
            let moved = pull(run, &mut kept, &mut ended)?;
            if asked && ended.iter().any(|over| *over) {
                return Err(
                    "asked to give what it holds, an output ended before its input did".to_string(),
                );
            }
            if answer.count == 0 && !moved && !woken.wait_or_let_go(seen, &mut kept) {
                return Err("it took nothing, gave nothing, and never woke its caller".to_string());
            }
        }
    }
    run.end(0)
        .map_err(|error| alloc::format!("end: {error:?}"))?;
    loop {
        let seen = woken.seen();
        let moved = pull(run, &mut kept, &mut ended)?;
        if !ended.is_empty() && ended.iter().all(|over| *over) {
            break;
        }
        if !moved && !woken.wait_or_let_go(seen, &mut kept) {
            return Err(
                "after its input ended it said \"nothing yet\" and never woke its caller again"
                    .to_string(),
            );
        }
    }
    // Ended is ended: nothing more, and it says so again.
    let mut out = Slots::new(1);
    for output in 0..ended.len() as u32 {
        let answer = run
            .pull(output, &mut out)
            .map_err(|error| alloc::format!("pull after the end: {error:?}"))?;
        if answer.count > 0 || !answer.ended {
            return Err(alloc::format!("output {output} after its end: {answer:?}"));
        }
    }
    Ok((kept, given))
}

/// A feed of units given beforehand.
struct Given(VecDeque<Unit>);

impl Feed for Given {
    fn feed(&mut self, out: &mut Slots, _waker: &Waker) -> Result<bool, ProviderError> {
        while !out.is_full() {
            let Some(unit) = self.0.pop_front() else {
                break;
            };
            let _ = out.put(unit);
        }
        Ok(!self.0.is_empty())
    }
}

/// A folder of a test's own in the system's temporary folder, made empty and removed with all it holds when this is
/// dropped, whether the test passed or not. Declared before what runs from it, it goes after that ended.
#[derive(Debug)]
pub struct Folder(std::path::PathBuf);

impl Folder {
    /// The folder `cibucan-<name>-<process>-<number>`.
    ///
    /// # Panics
    ///
    /// When it cannot be made.
    pub fn new(name: &str) -> Folder {
        use core::sync::atomic::{AtomicU32, Ordering};
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("cibucan-{name}-{}-{number}", std::process::id()));
        // A process of this number may have been killed before it removed its own.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a folder of the test's own");
        Folder(path)
    }
}

impl core::ops::Deref for Folder {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A program that was just ended may be held for a moment more, and is not removed until it is let go.
        for _ in 0..40 {
            match std::fs::remove_dir_all(&self.0) {
                Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(core::time::Duration::from_millis(50));
                }
                _ => return,
            }
        }
    }
}

#[cfg(test)]
mod folder_tests {
    use super::Folder;

    #[test]
    fn a_tests_folder_goes_with_it_whether_it_passed_or_not() {
        let folder = Folder::new("folder");
        let path = folder.to_path_buf();
        std::fs::create_dir(folder.join("within")).expect("made");
        std::fs::write(folder.join("within/file"), b"left").expect("written");
        drop(folder);
        assert!(!path.exists());

        let failed = Folder::new("folder");
        let path = failed.to_path_buf();
        let test = std::thread::spawn(move || {
            let _folder = failed;
            std::panic::resume_unwind(alloc::boxed::Box::new("a test that fails"));
        });
        assert!(test.join().is_err());
        assert!(!path.exists());
    }
}
