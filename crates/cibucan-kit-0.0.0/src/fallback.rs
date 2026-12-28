//! A conversion that goes on when what runs it fails: on the next device, then on the processor, from the same time.
//!
//! [`Fallback`] opens one conversion on the first of its candidates that opens, and hands its output on in whole
//! pieces, each from one place a decoder can begin at to the next. When the conversion fails:
//!
//! - before any output was handed on, the next candidate is opened and given again what was written so far (kept up
//!   to [`REPLAY_BYTES`]), and nobody sees a difference;
//! - after, when the host said it can give the input again, the session asks for it
//!   ([`readiness::AGAIN`]) from the time of the first piece not handed on; the next
//!   candidate is opened on that clock, and what it makes before that time is dropped, so the output goes on from
//!   the same picture;
//! - otherwise the session ends with why.
//!
//! A clock that went back (`error::is_clock_went_back`) is the input's and no failure of a candidate's: what the
//! conversion made is handed on, then the session answers with that error.
//!
//! A conversion that stopped answering has failed: one that neither takes the input offered to it nor gives output
//! for [`QUIET`] (or what [`Fallback::quiet_for`] says), or gives nothing for that time after its input ended. The
//! time runs only while it refuses input that is offered (a write that took none, or it is not writable when asked)
//! or its input has ended, and begins anew whenever it takes input or gives output: a source that pauses is not a
//! conversion that stopped. It is left, and gone on from as above. A thread waits for that time on a condition and
//! wakes the caller's signal when it passes.
//!
//! Each failure is told to the caller with the candidate it was on, so a device that fails is not offered again.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use cibucan_media::guatiao::library::{Object, ProviderError};
use cibucan_media::limits::axis;
use cibucan_media::{Range, Session, SessionInfo, error, readiness};

use crate::segment::EARLY_MS;
use crate::told::Told;
use crate::track::{Tracked, Tracker};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

/// How long a conversion may neither take the input offered to it nor give output, or give nothing after its input
/// ended, before it is taken to have stopped answering.
pub const QUIET: Duration = Duration::from_secs(30);

/// How much input is kept, until the first output is handed on, to give a replacement again.
pub const REPLAY_BYTES: usize = 32 * 1024 * 1024;
/// The most output held back waiting for the next place to cut: past it the piece is handed on, and a failure after
/// it can no longer be gone on from exactly.
pub const HELD_BYTES: usize = 64 * 1024 * 1024;
/// How much is read from the conversion at once.
const READ_BYTES: usize = 64 * 1024;

/// Opens the conversion on a candidate, beginning on the item's clock at the time given (`None`: as first asked).
pub type Open = dyn FnMut(&str, Option<u64>) -> Result<Object<dyn Session>, ProviderError> + Send;
/// Told each failure: the candidate, and why.
pub type Failed = dyn FnMut(&str, &str) + Send;

/// Where a fallback session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Converting.
    Running,
    /// Waiting for the host to give the input again, from this time.
    Again(u64),
    /// Over: ended or closed.
    Over,
}

/// A session that goes on on the next candidate when its conversion fails.
pub struct Fallback {
    candidates: VecDeque<String>,
    current: String,
    inner: Option<Object<dyn Session>>,
    open: Box<Open>,
    failed: Box<Failed>,
    format: String,
    tracker: Option<Tracker>,
    input_again: bool,
    state: State,
    input_ended: bool,
    /// The error to answer with once what is ready has been read.
    ending: Option<ProviderError>,
    /// What was written, while nothing has been handed on, and how much of it a replacement has been given.
    replay: Option<Vec<u8>>,
    replayed: usize,
    /// Output ready to be read, and output held back until the next place to cut.
    ready: VecDeque<u8>,
    held: Vec<u8>,
    /// The time the held piece begins at.
    held_ms: Option<u64>,
    preamble: Vec<u8>,
    handed_on: bool,
    /// After a replacement: what it makes is dropped until a piece that begins at or after this time.
    resume_ms: Option<u64>,
    /// The signal its caller gave, handed on to each session it runs on; `None` while none was given.
    told: Option<Arc<Told>>,
    /// Whether the session it runs on took nothing of what it was last offered, and whether it has told of anything
    /// since: it may take input again then.
    full: bool,
    stirred: Arc<AtomicBool>,
    /// How long the conversion may stop answering; since when it refused input offered to it, or since its input
    /// ended, with nothing taken or given since; and what wakes the caller when that time passes.
    quiet: Duration,
    refused_since: Option<Instant>,
    alarm: Option<Alarm>,
}

/// When an alarm is to wake its signal, and whether its owner is gone; and the condition its thread waits on.
type Set = (Mutex<(Option<Instant>, bool)>, Condvar);

/// A thread that wakes a signal at a time: set, moved or cleared, and ended with its owner.
struct Alarm {
    shared: Arc<Set>,
}

impl Alarm {
    fn start(told: Arc<Told>) -> Option<Alarm> {
        let shared: Arc<Set> = Arc::default();
        let watched = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("cibucan fallback alarm".to_string())
            .spawn(move || {
                let (state, changed) = &*watched;
                let mut held = state.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    let (at, ended) = *held;
                    if ended {
                        return;
                    }
                    held = match at {
                        None => changed.wait(held).unwrap_or_else(PoisonError::into_inner),
                        Some(at) if Instant::now() >= at => {
                            held.0 = None;
                            drop(held);
                            told.tell();
                            state.lock().unwrap_or_else(PoisonError::into_inner)
                        }
                        Some(at) => {
                            changed
                                .wait_timeout(held, at.saturating_duration_since(Instant::now()))
                                .unwrap_or_else(PoisonError::into_inner)
                                .0
                        }
                    };
                }
            })
            .ok()?;
        Some(Alarm { shared })
    }

    fn set(&self, at: Option<Instant>) {
        let (state, changed) = &*self.shared;
        state.lock().unwrap_or_else(PoisonError::into_inner).0 = at;
        changed.notify_all();
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        let (state, changed) = &*self.shared;
        state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        changed.notify_all();
    }
}

impl core::fmt::Debug for Fallback {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Fallback")
            .field("current", &self.current)
            .field("candidates", &self.candidates)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Fallback {
    /// Opens on the first of `candidates` that opens, telling `failed` of each that does not. `format` is what comes
    /// out, which says where it can be cut; `input_again` whether the host can give the input again from a time.
    ///
    /// # Errors
    ///
    /// The last candidate's refusal, when none opens.
    pub fn open(
        candidates: Vec<String>,
        format: &str,
        input_again: bool,
        mut open: Box<Open>,
        mut failed: Box<Failed>,
    ) -> Result<Fallback, ProviderError> {
        let mut candidates: VecDeque<String> = candidates.into();
        let mut refused = error::unsupported("there is nothing to convert on");
        while let Some(candidate) = candidates.pop_front() {
            match open(&candidate, None) {
                Ok(inner) => {
                    return Ok(Fallback {
                        candidates,
                        current: candidate,
                        inner: Some(inner),
                        open,
                        failed,
                        format: format.to_string(),
                        tracker: Tracker::for_format(format),
                        input_again,
                        state: State::Running,
                        input_ended: false,
                        ending: None,
                        replay: Some(Vec::new()),
                        replayed: 0,
                        ready: VecDeque::new(),
                        held: Vec::new(),
                        held_ms: None,
                        preamble: Vec::new(),
                        handed_on: false,
                        resume_ms: None,
                        told: None,
                        full: false,
                        stirred: Arc::default(),
                        quiet: QUIET,
                        refused_since: None,
                        alarm: None,
                    });
                }
                Err(why) => {
                    if !error::is_busy(&why) {
                        failed(&candidate, why.message());
                    }
                    refused = why;
                }
            }
        }
        Err(refused)
    }

    /// Gives the session it runs on now a signal that tells its caller's; answers whether it took it.
    fn hand_signal(&mut self) -> bool {
        let (Some(told), Some(inner)) = (&self.told, self.inner.as_mut()) else {
            return false;
        };
        let (told, stirred) = (Arc::clone(told), Arc::clone(&self.stirred));
        inner
            .signal(cibucan::flow::signal(move || {
                stirred.store(true, Ordering::SeqCst);
                told.tell();
            }))
            .unwrap_or(false)
    }

    /// Gives up on a conversion that stops answering for `quiet`, rather than [`QUIET`].
    #[must_use]
    pub fn quiet_for(mut self, quiet: Duration) -> Fallback {
        self.quiet = quiet;
        self
    }

    /// The conversion refused input offered to it, or its input ended: from now, unless the time already runs, it
    /// has `quiet` to take or give something.
    fn refused(&mut self) {
        if self.refused_since.is_none() {
            let now = Instant::now();
            self.refused_since = Some(now);
            if let Some(alarm) = &self.alarm {
                alarm.set(now.checked_add(self.quiet));
            }
        }
    }

    /// It took input or gave output, or nothing is waited for of it: no time runs.
    fn not_waiting(&mut self) {
        self.refused_since = None;
        if let Some(alarm) = &self.alarm {
            alarm.set(None);
        }
    }

    /// It took input or gave output: the time begins anew, at once when its input has ended.
    fn answered(&mut self) {
        self.not_waiting();
        if self.input_ended {
            self.refused();
        }
    }

    /// The candidate converting now.
    pub fn current(&self) -> &str {
        &self.current
    }

    /// The conversion failed with `why`: go on on the next candidate, ask for the input again, or end.
    fn failing(&mut self, why: ProviderError) -> Result<(), ProviderError> {
        self.full = false;
        self.not_waiting();
        if error::is_clock_went_back(&why) {
            self.stop_with(why);
            return Ok(());
        }
        let why = why.message();
        (self.failed)(&self.current, why);
        self.inner = None;
        let next_and_replay = !self.handed_on && self.replay.is_some();
        if next_and_replay {
            while let Some(candidate) = self.candidates.pop_front() {
                if let Ok(inner) = (self.open)(&candidate, None) {
                    self.current = candidate;
                    self.inner = Some(inner);
                    self.hand_signal();
                    self.replayed = 0;
                    self.tracker = Tracker::for_format(&self.format);
                    self.held.clear();
                    self.held_ms = None;
                    if self.input_ended {
                        self.push_replay()?;
                    }
                    return Ok(());
                }
            }
        } else if self.input_again
            && !self.candidates.is_empty()
            && self.tracker.is_some()
            && let Some(from) = self.held_ms.or(self.resume_ms)
        {
            self.state = State::Again(from);
            self.held.clear();
            self.held_ms = None;
            return Ok(());
        }
        self.state = State::Over;
        Err(error::gone(&format!(
            "the conversion failed and could not go on elsewhere: {why}"
        )))
    }

    /// Ends the session at `why`, which no other candidate would get past.
    fn stop_with(&mut self, why: ProviderError) {
        self.inner = None;
        // A replacement's output from before the time it goes on from was handed on already.
        if self.resume_ms.is_none() {
            let held = core::mem::take(&mut self.held);
            self.hand_on_raw(&held);
        }
        self.held.clear();
        self.held_ms = None;
        self.ending = Some(why);
        self.state = State::Over;
    }

    /// Gives a replacement what was written before it, and ends its input when that had ended.
    fn push_replay(&mut self) -> Result<(), ProviderError> {
        let before = self.replayed;
        let pushed = self.push_replay_inner();
        if self.replayed > before {
            self.answered();
        } else if !self.caught_up() {
            self.refused();
        }
        pushed
    }

    fn push_replay_inner(&mut self) -> Result<(), ProviderError> {
        let (Some(inner), Some(replay)) = (self.inner.as_mut(), self.replay.as_ref()) else {
            return Ok(());
        };
        while self.replayed < replay.len() {
            let took = inner.write(&replay[self.replayed..])?;
            if took <= 0 {
                return Ok(());
            }
            self.replayed += took as usize;
        }
        if self.input_ended {
            inner.end_input()?;
        }
        Ok(())
    }

    fn caught_up(&self) -> bool {
        self.replay
            .as_ref()
            .is_none_or(|replay| self.replayed >= replay.len())
    }

    /// Takes output of the conversion through the tracker into whole pieces.
    fn take(&mut self, bytes: &[u8]) {
        let Some(tracker) = self.tracker.as_mut() else {
            self.hand_on_raw(bytes);
            return;
        };
        let Tracked {
            data,
            preamble,
            cuts,
        } = tracker.push(bytes);
        if let Some(preamble) = preamble {
            self.preamble = preamble;
        }
        let mut from = 0;
        for cut in cuts
            .iter()
            .filter(|cut| cut.independent && cut.at <= data.len())
        {
            self.held.extend_from_slice(&data[from..cut.at]);
            from = cut.at;
            self.piece_ends(cut.time_ms);
        }
        self.held.extend_from_slice(&data[from..]);
        if self.held.len() > HELD_BYTES && self.resume_ms.is_none() {
            let held = core::mem::take(&mut self.held);
            self.hand_on_raw(&held);
            self.held_ms = None;
        }
    }

    /// The held piece is whole: a new one begins at `time_ms`.
    fn piece_ends(&mut self, time_ms: Option<u64>) {
        let piece = core::mem::take(&mut self.held);
        let began = self.held_ms;
        self.held_ms = time_ms;
        match self.resume_ms {
            // A replacement: nothing before the time it was asked to go on from.
            Some(resume) => {
                if time_ms.is_some_and(|time| time + EARLY_MS >= resume) {
                    self.resume_ms = None;
                    // A transport stream's tables go again before the replacement's first piece; a fragmented
                    // MP4's opening is said once, and the replacement's is the same.
                    if matches!(self.tracker, Some(Tracker::Ts(_))) {
                        let preamble = self.preamble.clone();
                        self.hand_on_raw(&preamble);
                    }
                }
            }
            // What comes before the first place to cut (a transport stream's tables) goes with the first piece.
            None if began.is_none() => self.held = piece,
            None => self.hand_on_raw(&piece),
        }
    }

    fn hand_on_raw(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.handed_on = true;
        self.replay = None;
        self.ready.extend(bytes);
    }

    /// Reads what the conversion has, once. `writable`: the caller asks whether it may write, so a conversion that is
    /// not writable now refuses input offered to it.
    fn pull(&mut self, timeout_ms: u32, writable: bool) -> Result<Pulled, ProviderError> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok(Pulled::Nothing);
        };
        let interest = readiness::READABLE | if writable { readiness::WRITABLE } else { 0 };
        let polled = inner.poll(interest, timeout_ms);
        let ready = match polled {
            Ok(ready) => ready,
            Err(why) => {
                self.failing(why)?;
                return Ok(Pulled::Something);
            }
        };
        if writable && ready & readiness::ENDED == 0 {
            self.full = ready & readiness::WRITABLE == 0;
            if self.full {
                self.refused();
            } else {
                // It takes input again: what it refused before was taken.
                self.not_waiting();
            }
        }
        if ready & readiness::READABLE != 0 {
            let Some(inner) = self.inner.as_mut() else {
                return Ok(Pulled::Nothing);
            };
            let mut buffer = alloc::vec![0u8; READ_BYTES];
            match inner.read(&mut buffer) {
                Ok(got) => {
                    let got = usize::try_from(got).unwrap_or(0);
                    if got == 0 {
                        return Ok(Pulled::Nothing);
                    }
                    self.answered();
                    self.take(&buffer[..got]);
                }
                Err(why) => self.failing(why)?,
            }
            return Ok(Pulled::Something);
        }
        if ready & readiness::ENDED != 0 {
            if !self.input_ended {
                self.failing(error::gone("it ended before its input did"))?;
                return Ok(Pulled::Something);
            }
            // The last piece is whole: the output is.
            let held = core::mem::take(&mut self.held);
            if self.resume_ms.is_none() {
                self.hand_on_raw(&held);
            }
            return Ok(Pulled::End);
        }
        Ok(Pulled::Nothing)
    }
}

/// What came of asking the conversion once.
enum Pulled {
    /// It has nothing now, and tells when it has.
    Nothing,
    /// Output, or another conversion in its place: there may be more to be had at once, of which nothing more is told.
    Something,
    /// Its end.
    End,
}

impl Session for Fallback {
    /// Taken when the session it runs on takes one; a replacement is given it in turn. A replacement that does not
    /// take it is still polled, but only when something else wakes the caller.
    fn signal(
        &mut self,
        signal: Object<dyn cibucan::kinds::Signal>,
    ) -> Result<bool, ProviderError> {
        let told = Told::new();
        told.set(signal);
        self.alarm = Alarm::start(Arc::clone(&told));
        self.told = Some(told);
        Ok(self.hand_signal())
    }

    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
        if let State::Again(_) = self.state {
            return Ok(readiness::AGAIN);
        }
        if self.state == State::Running && !self.ready.is_empty() {
            // Its output waits for the caller, not for the conversion.
            self.not_waiting();
        }
        if self.state == State::Running && self.ready.is_empty() {
            if self.input_ended {
                // Nothing is waited for but its output.
                self.refused();
            }
            if let Some(since) = self.refused_since
                && since.elapsed() >= self.quiet
            {
                let seconds = self.quiet.as_secs_f64();
                self.failing(error::gone(&if self.input_ended {
                    format!("it gave nothing for {seconds} s after its input ended")
                } else {
                    format!(
                        "it neither took the input offered to it nor gave anything for {seconds} s"
                    )
                }))?;
            }
            // Until there is a piece to read or nothing more to be had: what came before is not told of again.
            let mut wait = timeout_ms;
            while self.state == State::Running && self.ready.is_empty() {
                if !self.caught_up() {
                    self.push_replay()?;
                }
                let writable =
                    interest & readiness::WRITABLE != 0 && !self.input_ended && self.caught_up();
                match self.pull(wait, writable)? {
                    Pulled::Nothing => break,
                    Pulled::Something => wait = 0,
                    Pulled::End => self.state = State::Over,
                }
            }
        }
        let mut answer = 0;
        if !self.ready.is_empty() {
            answer |= readiness::READABLE;
        } else if let Some(why) = self.ending.take() {
            return Err(why);
        }
        match self.state {
            State::Again(_) => return Ok(readiness::AGAIN),
            // Not ended while there is still an error to say.
            State::Over if self.ending.is_some() => {}
            State::Over => answer |= readiness::ENDED,
            State::Running => {
                if self.stirred.swap(false, Ordering::SeqCst) {
                    self.full = false;
                }
                if !self.input_ended && self.caught_up() && !self.full {
                    answer |= readiness::WRITABLE;
                }
            }
        }
        Ok(answer & (interest | readiness::ENDED | readiness::AGAIN))
    }

    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let count = dst.len().min(self.ready.len());
        for (slot, byte) in dst.iter_mut().zip(self.ready.drain(..count)) {
            *slot = byte;
        }
        Ok(count as i64)
    }

    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        if self.state != State::Running || self.input_ended || !self.caught_up() {
            return Ok(0);
        }
        let Some(inner) = self.inner.as_mut() else {
            return Ok(0);
        };
        self.stirred.store(false, Ordering::SeqCst);
        match inner.write(src) {
            Ok(took) => {
                let took_bytes = usize::try_from(took).unwrap_or(0);
                self.full = took_bytes == 0 && !src.is_empty();
                if took_bytes > 0 {
                    self.answered();
                } else if !src.is_empty() {
                    self.refused();
                }
                if let Some(replay) = self.replay.as_mut() {
                    if replay.len() + took_bytes > REPLAY_BYTES {
                        self.replay = None;
                    } else {
                        replay.extend_from_slice(&src[..took_bytes]);
                        self.replayed = replay.len();
                    }
                }
                Ok(took)
            }
            Err(why) => {
                self.failing(why)?;
                Ok(0)
            }
        }
    }

    fn end_input(&mut self) -> Result<(), ProviderError> {
        self.input_ended = true;
        if !self.caught_up() {
            return Ok(());
        }
        match self.inner.as_mut().map(|inner| inner.end_input()) {
            Some(Err(why)) => self.failing(why),
            _ => Ok(()),
        }
    }

    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        let mut info = match self.inner.as_mut() {
            Some(inner) => inner.info()?,
            None => SessionInfo::default(),
        };
        info.device = Some(self.current.clone());
        if let State::Again(from) = self.state {
            info.again = Some(Range {
                axis: axis::TIME.to_string(),
                start: from,
                end: None,
            });
        }
        Ok(info)
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        self.state = State::Over;
        self.ready.clear();
        match self.inner.take() {
            Some(mut inner) => inner.close(),
            None => Ok(()),
        }
    }

    fn again(&mut self, begins_at: u64) -> Result<(), ProviderError> {
        let State::Again(from) = self.state else {
            return Err(error::bad_value(
                "the session did not ask for its input again",
            ));
        };
        if begins_at > from {
            return Err(error::bad_value(
                "the input given again begins after where it was asked from",
            ));
        }
        while let Some(candidate) = self.candidates.pop_front() {
            match (self.open)(&candidate, Some(begins_at)) {
                Ok(inner) => {
                    self.current = candidate;
                    self.inner = Some(inner);
                    self.full = false;
                    self.hand_signal();
                    self.tracker = Tracker::for_format(&self.format);
                    self.resume_ms = Some(from);
                    self.held.clear();
                    self.held_ms = None;
                    self.input_ended = false;
                    self.state = State::Running;
                    self.not_waiting();
                    return Ok(());
                }
                Err(why) => (self.failed)(&candidate, why.message()),
            }
        }
        self.state = State::Over;
        Err(error::gone("nothing is left to go on on"))
    }
}
