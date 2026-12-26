//! One conversion: an item read from one of its segments on, through an engine, cut and kept.
//!
//! It is driven on one thread of its own, which reads the item, offers it to the engine and cuts what comes out. When
//! it is far enough ahead of who watches it stops taking the output, and the engine, its output not taken, stops
//! taking input: nothing polls and nothing is thrown away.

use alloc::sync::Arc;
use std::io::Read;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use cibucan::unit::unit_of_vec;
use cibucan::{RunHandle, Slots, Step, Waker};
use cibucan_kit::{Cutter, Segment, slice};
use cibucan_media::{Spec, edges};

use super::cache::Cache;
use super::reader::Reader;
use super::ways::SEGMENT;

extern crate alloc;

/// How far ahead of the last segment asked for a conversion goes, in milliseconds of the item.
pub const AHEAD_MS: u64 = 30_000;
/// The most of an item's end that may hold no picture before that is taken for a failure, in milliseconds.
const EMPTY_END_MS: u64 = 30_000;
/// The bytes offered to an engine at a time.
const UNIT: usize = 64 * 1024;
/// Units offered, and taken, at a time.
const UNITS: usize = 4;

/// What a conversion makes and of what.
pub struct Work {
    /// What its segments are kept under.
    pub key: String,
    /// What the engine is opened with, but for where it begins.
    pub spec: Spec,
    /// The engine.
    pub step: Arc<dyn Step>,
    /// The engine's ability.
    pub ability: usize,
    /// Each segment's time and length.
    pub segments: Vec<(u64, u64)>,
    /// Whether pictures are handed on ([`super::ways::Made::handed_on`]).
    pub handed_on: bool,
    /// Opens the item's bytes.
    pub open: Box<dyn FnOnce() -> std::io::Result<Reader> + Send>,
}

impl core::fmt::Debug for Work {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Work")
            .field("key", &self.key)
            .field("spec", &self.spec)
            .field("segments", &self.segments.len())
            .finish_non_exhaustive()
    }
}

/// How far a conversion is.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// The next segment it makes: every one from its first to this is kept.
    pub made: usize,
    /// The last segment asked for.
    pub wanted: usize,
    /// How it ended, once it has.
    pub ended: Option<Result<(), String>>,
    /// Whether it was told to end.
    pub closed: bool,
    /// Whether everybody who watched it has gone on to another size: it goes no further than what they asked for.
    pub left: bool,
}

/// What a conversion's thread shares with those who ask for its segments.
#[derive(Debug, Default)]
pub struct Shared {
    state: Mutex<State>,
    /// Told when a segment is made and when it ends.
    pub moved: Condvar,
    waker: Waker,
}

impl Shared {
    /// One that begins at segment `first`.
    pub fn new(first: usize) -> Shared {
        Shared {
            state: Mutex::new(State {
                made: first,
                wanted: first,
                ..State::default()
            }),
            ..Shared::default()
        }
    }

    /// The state, locked.
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Segment `number` is asked for: it goes on to as far ahead of that.
    pub fn want(&self, number: usize) {
        let mut state = self.state();
        if state.wanted < number {
            state.wanted = number;
            drop(state);
            self.waker.wake();
        }
    }

    /// Whether everybody who watched it has gone on to another size, or somebody is back.
    pub fn leave(&self, left: bool) {
        let mut state = self.state();
        if state.left != left {
            state.left = left;
            drop(state);
            self.waker.wake();
        }
    }

    /// Has it end; its thread does soon after.
    pub fn close(&self) {
        self.state().closed = true;
        self.moved.notify_all();
        self.waker.wake();
    }
}

/// Makes segments of `work` from `first` on until the item ends, it is closed, or it fails; how it ended is in
/// `shared`, and in words in the log when it failed.
pub fn convert(work: Work, first: usize, shared: &Shared, cache: &Cache, said: &str) {
    let ended = make(work, first, shared, cache);
    let mut state = shared.state();
    if let Err(why) = &ended
        && !state.closed
    {
        eprintln!(
            "areyto: the conversion of {said} failed at segment {}: {why}",
            state.made
        );
    }
    state.ended = Some(ended);
    drop(state);
    shared.moved.notify_all();
}

/// Keeps the segments cut, in order.
struct Keeping<'a> {
    key: String,
    segments: Vec<(u64, u64)>,
    first: usize,
    shared: &'a Shared,
    cache: &'a Cache,
}

impl Keeping<'_> {
    fn keep(&self, number: usize, bytes: &[u8]) -> Result<(), String> {
        self.cache
            .put(&self.key, number, bytes)
            .map_err(|why| format!("a segment could not be kept: {why}"))?;
        self.shared.state().made = number + 1;
        self.shared.moved.notify_all();
        Ok(())
    }

    /// Keeps `segment`, and for each listed before it that has no picture of its own (its time is in the one
    /// before) the tables alone.
    fn cut(&self, segment: &Segment, preamble: &[u8]) -> Result<(), String> {
        let number = usize::try_from(segment.number).unwrap_or(usize::MAX);
        // What comes before the first is of a segment begun part of the way through.
        if number < self.first || number >= self.segments.len() {
            return Ok(());
        }
        let made = self.shared.state().made;
        if number < made {
            return Err(format!("segment {number} was cut twice"));
        }
        for empty in made..number {
            self.keep(empty, preamble)?;
        }
        self.keep(number, &segment.bytes)
    }

    /// The item ended: what is listed after the last segment is empty, when that is no more than its end without
    /// pictures. A conversion begun there keeps nothing, and has `cut` only what comes before.
    fn finish(&self, preamble: &[u8], cut: bool) -> Result<(), String> {
        let made = self.shared.state().made;
        let missing: u64 = self
            .segments
            .iter()
            .skip(made)
            .map(|(_, length)| length)
            .sum();
        if missing > EMPTY_END_MS || !cut {
            let (time, _) = self.segments.get(made).copied().unwrap_or_default();
            return Err(format!(
                "it ended at {} s, {} s before the item does",
                time / 1_000,
                missing / 1_000
            ));
        }
        for empty in made..self.segments.len() {
            self.keep(empty, preamble)?;
        }
        Ok(())
    }

    /// Whether it is far enough ahead of the last segment asked for.
    fn ahead(&self) -> bool {
        let state = self.shared.state();
        if state.left {
            return state.made > state.wanted;
        }
        let time = |at: usize| self.segments.get(at).map(|(time, _)| *time);
        match (time(state.made), time(state.wanted)) {
            (Some(made), Some(wanted)) => made > wanted + AHEAD_MS,
            _ => false,
        }
    }
}

fn make(work: Work, first: usize, shared: &Shared, cache: &Cache) -> Result<(), String> {
    let Work {
        key,
        mut spec,
        step,
        ability,
        segments,
        handed_on,
        open,
    } = work;
    // A picture handed on may be shown after others that follow it in the file, and the sound of its first moments
    // then lies before its place there: begun a segment earlier, that sound is read too.
    let begins = match handed_on {
        true => first.saturating_sub(1),
        false => first,
    };
    let at_ms = segments.get(begins).map_or(0, |(time, _)| *time);
    let reader = open().map_err(|why| format!("it could not be read: {why}"))?;
    let mut input =
        slice::open(reader, at_ms).map_err(|why| format!("not begun at {at_ms} ms: {why}"))?;
    if !handed_on && let Some(stream) = &mut spec.stream {
        stream.starts_at_ms = Some(input.begins_at_ms());
    }
    let cutter = Cutter::for_format(SEGMENT).ok_or("no cutter of segments")?;
    let mut cutter = match handed_on {
        true => cutter.cutting_at(segments.iter().map(|(time, _)| *time).collect()),
        false => cutter,
    };
    let keeping = Keeping {
        key,
        segments,
        first,
        shared,
        cache,
    };

    let failed = |why: cibucan::guatiao::library::ProviderError| why.message().to_string();
    let mut run = RunHandle::new(
        step.open(edges::open_of(ability, &spec), shared.waker.signal())
            .map_err(failed)?,
    );
    let (mut into, mut from) = (Slots::new(UNITS), Slots::new(UNITS));
    let (mut read_all, mut said_end) = (false, false);
    // Why the item could be read no further. What was read before is converted still, but for the last segment cut
    // after it: the engine, its input ended, may have cut that one short.
    let mut stopped: Option<String> = None;
    let mut held: Option<Segment> = None;
    let mut cut = false;
    loop {
        // What woke this before now is seen: a wake after this line ends the wait below at once.
        let seen = shared.waker.generation();
        if shared.state().closed {
            let _ = run.cancel();
            return Ok(());
        }
        if keeping.ahead() {
            shared.waker.wait(seen);
            continue;
        }
        while !read_all && !into.is_full() {
            let mut bytes = vec![0; UNIT];
            let got = input.read(&mut bytes).unwrap_or_else(|why| {
                stopped = Some(format!("it could not be read: {why}"));
                0
            });
            if got == 0 {
                read_all = true;
                break;
            }
            bytes.truncate(got);
            let _ = into.put(unit_of_vec(bytes));
        }
        let mut moved = 0;
        if !into.is_empty() {
            moved += run.offer(0, &mut into).map_err(failed)?.count;
        } else if !said_end {
            run.end(0).map_err(failed)?;
            said_end = true;
            moved += 1;
        }
        let pulled = run.pull(0, &mut from).map_err(failed)?;
        moved += pulled.count;
        while let Some(unit) = from.take() {
            for segment in cutter.push(unit.bytes(0).unwrap_or(&[])) {
                cut = true;
                let whole = match stopped {
                    Some(_) => held.replace(segment),
                    None => Some(segment),
                };
                if let Some(segment) = whole {
                    keeping.cut(&segment, cutter.preamble())?;
                }
            }
        }
        if pulled.ended {
            if let Some(why) = stopped {
                return Err(why);
            }
            if !read_all {
                return Err("the engine ended before the item did".to_string());
            }
            if let Some(last) = cutter.finish() {
                cut = true;
                keeping.cut(&last, cutter.preamble())?;
            }
            return keeping.finish(cutter.preamble(), cut);
        }
        if moved == 0 {
            shared.waker.wait(seen);
        }
    }
}
