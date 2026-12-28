//! A byte engine as a step of the core's kind: its abilities as edges from bytes to bytes, and each session as a run.
//!
//! [`ByteStep`] wraps a [`ByteConverter`]. Its edges are [`cibucan_media::edges::edges_of`] its abilities, with the
//! needs it declares; opening one rebuilds the [`Spec`](cibucan_media::Spec) from the open
//! ([`cibucan_media::edges::spec_of`]) and runs the session on a thread of its own, which writes the units offered
//! and reads the output into units of a pool made once. A session that takes a signal
//! ([`Session::signal`]) wakes that thread when it has output or room, as the
//! run does when units are offered or taken and the pool when a unit comes back: the thread then waits on nothing
//! but those. A session that does not is waited on in its own poll, at most [`WAIT_MS`] at a time. The run's signal
//! is called whenever units move: the run itself never waits.

use alloc::collections::VecDeque;
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use cibucan::guatiao::Map;
use cibucan::guatiao::library::{Object, ProviderError};
use cibucan::kinds::{Run, Signal, Step, moved, readiness as flow_readiness};
use cibucan::model::{Edges, Notice, Open, Progress};
use cibucan::unit::{Batch, Pool, Unit};
use cibucan::{Flow, into_run};
use cibucan_media::kinds::{ByteConverter, Session, readiness};

/// The longest the poll of a session that takes no signal is waited on before the queues are looked at again, in
/// milliseconds.
pub const WAIT_MS: u32 = 10;
/// Units each direction holds.
pub const ROOM: usize = 16;
/// Bytes in each unit of output.
pub const UNIT_BYTES: usize = 64 * 1024;

/// A byte engine as a step.
#[derive(Debug)]
pub struct ByteStep<C> {
    converter: Arc<C>,
}

impl<C: ByteConverter + 'static> ByteStep<C> {
    /// `converter` as a step.
    pub fn new(converter: C) -> ByteStep<C> {
        ByteStep {
            converter: Arc::new(converter),
        }
    }

    /// The engine.
    pub fn converter(&self) -> &C {
        &self.converter
    }
}

impl<C: ByteConverter + 'static> Step for ByteStep<C> {
    fn edges(&self) -> Result<Edges, ProviderError> {
        let abilities = self.converter.abilities()?;
        Ok(cibucan_media::edges::edges_of(
            &abilities,
            &self.converter.needs(),
        ))
    }

    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        let abilities = self.converter.abilities()?;
        let spec = cibucan_media::edges::spec_of(&open, &abilities)
            .map_err(|why| cibucan::error::bad_value(&why))?;
        let mut session = self.converter.open(spec)?;
        let output = session.info().map(|info| info.output).unwrap_or_default();
        let mut input = open
            .inputs
            .first()
            .map(|flow| flow.description.clone())
            .unwrap_or_default();
        let description = description_of(&mut input, &output);
        SessionFlow::start(session, signal, description).map(into_run)
    }

    fn notices(&self) -> Result<Vec<Notice>, ProviderError> {
        self.converter.notices()
    }
}

/// The output's description: the input's, with what the session says it makes.
fn description_of(input: &mut Map, output: &cibucan_media::Media) -> Map {
    let made = cibucan_media::edges::described(output).description;
    let mut description = core::mem::take(input);
    for entry in made.iter() {
        description.set(entry.key(), entry.value().clone());
    }
    description
}

struct State {
    input: VecDeque<Unit>,
    input_ended: bool,
    output: VecDeque<Unit>,
    output_ended: bool,
    failed: Option<ProviderError>,
    cancelled: bool,
    taken: u64,
    given: u64,
}

impl State {
    /// The failure to answer with now. A clock that went back is said once what was made has been taken.
    fn failure(&self) -> Option<ProviderError> {
        self.failed
            .as_ref()
            .filter(|why| self.output.is_empty() || !cibucan::error::is_clock_went_back(why))
            .map(|why| ProviderError::new(why.status, why.message()))
    }
}

struct Shared {
    state: Mutex<State>,
    signal: Object<dyn Signal>,
    changed: Condvar,
    events: Arc<Events>,
}

/// What wakes the session's thread: a count of things that happened, and a condition to wait on it. Apart from the
/// state, so a unit given back while the state is held cannot wait on it.
#[derive(Default)]
struct Events {
    count: Mutex<u64>,
    woken: Condvar,
}

impl Events {
    fn wake(&self) {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.woken.notify_all();
    }

    fn seen(&self) -> u64 {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until something happened after `seen`.
    fn wait(&self, seen: u64) {
        let mut count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        while *count == seen {
            count = self
                .woken
                .wait(count)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// A session run on a thread of its own, as a run.
struct SessionFlow {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    description: Map,
}

impl SessionFlow {
    fn start(
        session: Object<dyn Session>,
        signal: Object<dyn Signal>,
        description: Map,
    ) -> Result<SessionFlow, ProviderError> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                input: VecDeque::with_capacity(ROOM),
                input_ended: false,
                output: VecDeque::with_capacity(ROOM),
                output_ended: false,
                failed: None,
                cancelled: false,
                taken: 0,
                given: 0,
            }),
            signal,
            changed: Condvar::new(),
            events: Arc::new(Events::default()),
        });
        let returned = Arc::clone(&shared.events);
        let pool = Pool::with_return(ROOM + 2, UNIT_BYTES, Arc::new(move || returned.wake()));
        let pumped = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("cibucan byte session".to_string())
            .spawn(move || pump(session, &pumped, &pool))
            .map_err(|_| cibucan::error::internal("the session's thread could not be started"))?;
        Ok(SessionFlow {
            shared,
            thread: Some(thread),
            description,
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Moves units between the queues and the session until it ends, fails or is cancelled.
fn pump(mut session: Object<dyn Session>, shared: &Shared, pool: &Pool) {
    let mut writing: Option<(Unit, usize)> = None;
    let mut ended_input = false;
    // A unit nothing was read into. It is kept: given back to the pool it would wake this thread, which would take it
    // again and never rest.
    let mut spare: Option<Unit> = None;
    let told = Arc::clone(&shared.events);
    let signalled = session
        .signal(cibucan::flow::signal(move || told.wake()))
        .unwrap_or(false);
    let fail = |error: ProviderError| {
        shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .failed = Some(error);
        shared.signal.wake();
    };
    loop {
        let seen = shared.events.seen();
        let (cancelled, input_ended) = {
            let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            if writing.is_none()
                && let Some(unit) = state.input.pop_front()
            {
                writing = Some((unit, 0));
            }
            (state.cancelled, state.input_ended)
        };
        if cancelled {
            let _ = session.close();
            return;
        }
        let mut moved_any = false;
        if let Some((unit, at)) = writing.as_mut() {
            let bytes = unit.bytes(0).unwrap_or(&[]);
            if *at < bytes.len() {
                match session.write(&bytes[*at..]) {
                    Ok(taken) if taken > 0 => {
                        *at += usize::try_from(taken).unwrap_or(0);
                        moved_any = true;
                    }
                    Ok(_) => {}
                    Err(error) => return fail(error),
                }
            }
            if *at >= bytes.len() {
                writing = None;
                shared.signal.wake();
                moved_any = true;
            }
        } else if input_ended && !ended_input {
            if let Err(error) = session.end_input() {
                return fail(error);
            }
            ended_input = true;
        }
        let room = shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .output
            .len()
            < ROOM;
        let mut could_read = false;
        if room && let Some(mut unit) = spare.take().or_else(|| pool.take()) {
            could_read = true;
            let read = match unit.bytes_mut(0) {
                Some(bytes) => session.read(bytes),
                None => Ok(0),
            };
            match read {
                Ok(count) if count > 0 => {
                    unit.set_len(0, count as u64);
                    let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                    state.output.push_back(unit);
                    drop(state);
                    shared.signal.wake();
                    moved_any = true;
                }
                Ok(_) => spare = Some(unit),
                Err(error) => return fail(error),
            }
        }
        if moved_any {
            continue;
        }
        let mut interest = readiness::READABLE;
        if writing.is_some() {
            interest |= readiness::WRITABLE;
        }
        let wait = if signalled { 0 } else { WAIT_MS };
        match session.poll(interest, wait) {
            Ok(bits) if bits & readiness::ENDED != 0 && bits & readiness::READABLE == 0 => {
                let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.output_ended = true;
                drop(state);
                shared.signal.wake();
                // Wait for the run to be dropped or cancelled, holding the session until then.
                let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                while !state.cancelled {
                    state = shared
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                return;
            }
            Ok(bits) => {
                let readable = bits & readiness::READABLE != 0 && could_read;
                let writable = bits & readiness::WRITABLE != 0 && writing.is_some();
                if signalled && !readable && !writable {
                    shared.events.wait(seen);
                }
            }
            Err(error) => return fail(error),
        }
    }
}

impl Flow for SessionFlow {
    fn poll(&mut self) -> u32 {
        let state = self.state();
        let mut bits = 0;
        if !state.output.is_empty() || state.output_ended || state.failed.is_some() {
            bits |= flow_readiness::OUTPUT;
        }
        if state.input.len() < ROOM && !state.input_ended && state.failed.is_none() {
            bits |= flow_readiness::ROOM;
        }
        if state.output_ended && state.output.is_empty() {
            bits |= flow_readiness::ENDED;
        }
        bits
    }

    fn offer(&mut self, _input: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut state = self.state();
        if let Some(error) = state.failure() {
            return Err(error);
        }
        if state.failed.is_some() {
            return Ok(moved::FULL);
        }
        let mut count = 0u64;
        for at in 0..units.capacity() {
            if state.input.len() >= ROOM {
                break;
            }
            let Some(unit) = units.take(at) else { break };
            state.input.push_back(unit);
            count += 1;
        }
        state.taken += count;
        let full = if state.input.len() >= ROOM {
            moved::FULL
        } else {
            0
        };
        drop(state);
        self.shared.events.wake();
        Ok(count | full)
    }

    fn pull(&mut self, _output: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut state = self.state();
        if let Some(error) = state.failure() {
            return Err(error);
        }
        let mut count = 0u64;
        for at in 0..units.capacity() {
            if units.is_filled(at) {
                continue;
            }
            let Some(unit) = state.output.pop_front() else {
                break;
            };
            if let Err(unit) = units.put_at(at, unit) {
                state.output.push_front(unit);
                break;
            }
            count += 1;
        }
        state.given += count;
        let ended = if state.output_ended && state.output.is_empty() {
            moved::ENDED
        } else {
            0
        };
        drop(state);
        if count > 0 {
            self.shared.events.wake();
        }
        Ok(count | ended)
    }

    fn end(&mut self, _input: u32) -> Result<(), ProviderError> {
        self.state().input_ended = true;
        self.shared.events.wake();
        Ok(())
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, output: u32) -> Result<Map, ProviderError> {
        match output {
            0 => Ok(self.description.clone()),
            _ => Err(cibucan::error::not_found("a byte session has one output")),
        }
    }

    fn progress(&mut self) -> Progress {
        let state = self.state();
        Progress {
            taken: state.taken,
            given: state.given,
            ..Progress::default()
        }
    }

    fn cancel(&mut self) {
        let mut state = self.state();
        state.cancelled = true;
        let input = core::mem::take(&mut state.input);
        let output = core::mem::take(&mut state.output);
        drop(state);
        drop((input, output));
        self.shared.changed.notify_all();
        self.shared.events.wake();
    }
}

impl Drop for SessionFlow {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString};
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicU32, Ordering};
    use core::time::Duration;
    use std::io::{Read, Write};
    use std::sync::Mutex;

    use cibucan::guatiao::library::{Object, ProviderError};
    use cibucan::run::{Chain, Drain, Ended, Feed, Gone, Options, Waker};
    use cibucan::unit::{Slots, Unit, unit_of_vec};
    use cibucan::{RunHandle, Source, into_run};
    use cibucan_media::{Session, SessionInfo};

    use super::SessionFlow;
    use crate::{Fallback, PipedSession};

    /// A session that says the longest it was asked to wait, and how often it was asked.
    struct Timed<S> {
        inner: S,
        longest: Arc<AtomicU32>,
        polls: Arc<AtomicU32>,
    }

    impl<S: Session> Session for Timed<S> {
        fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
            self.longest.fetch_max(timeout_ms, Ordering::SeqCst);
            self.polls.fetch_add(1, Ordering::SeqCst);
            self.inner.poll(interest, timeout_ms)
        }
        fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
            self.inner.read(dst)
        }
        fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
            self.inner.write(src)
        }
        fn end_input(&mut self) -> Result<(), ProviderError> {
            self.inner.end_input()
        }
        fn info(&mut self) -> Result<SessionInfo, ProviderError> {
            self.inner.info()
        }
        fn close(&mut self) -> Result<(), ProviderError> {
            self.inner.close()
        }
        fn signal(
            &mut self,
            signal: Object<dyn cibucan::kinds::Signal>,
        ) -> Result<bool, ProviderError> {
            self.inner.signal(signal)
        }
    }

    struct Fed(Vec<Unit>);

    impl Feed for Fed {
        fn feed(&mut self, out: &mut Slots, _waker: &Waker) -> Result<bool, ProviderError> {
            while let Some(unit) = self.0.pop() {
                if let Err(unit) = out.put(unit) {
                    self.0.push(unit);
                    break;
                }
            }
            Ok(!self.0.is_empty())
        }
    }

    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Drain for Kept {
        fn take(&mut self, _output: u32, unit: Unit) -> Result<(), Gone> {
            self.0
                .lock()
                .unwrap()
                .extend_from_slice(unit.bytes(0).unwrap_or(&[]));
            Ok(())
        }
    }

    /// Runs `input` through `session`: what came of it, the longest it was asked to wait, and how often it was asked.
    fn through(session: impl Session + 'static, input: &[u8]) -> (Vec<u8>, u32, u32) {
        let (longest, polls) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let session = Timed {
            inner: session,
            longest: Arc::clone(&longest),
            polls: Arc::clone(&polls),
        };
        let waker = Waker::new();
        let flow = SessionFlow::start(
            session.into_object(),
            waker.signal(),
            cibucan::guatiao::Map::new(),
        )
        .expect("a run");
        let mut chain = Chain::new(Options::default());
        let units = input
            .chunks(100_000)
            .rev()
            .map(|chunk| unit_of_vec(chunk.to_vec()))
            .collect();
        let fed = chain.feed(Box::new(Fed(units)));
        let stage = chain.stage(
            into_run(flow),
            alloc::vec![Source {
                stage: None,
                at: fed
            }],
            waker,
        );
        let kept = Arc::new(Mutex::new(Vec::new()));
        chain.drain(
            Source {
                stage: Some(stage),
                at: 0,
            },
            Box::new(Kept(Arc::clone(&kept))),
            0,
        );
        let ended = chain.start().expect("started").wait();
        assert!(matches!(ended, Ended::Finished), "{ended:?}");
        let kept = core::mem::take(&mut *kept.lock().unwrap());
        (
            kept,
            longest.load(Ordering::SeqCst),
            polls.load(Ordering::SeqCst),
        )
    }

    /// Work that gives back what it is given: it begins after a while, and answers a while after it read everything.
    fn slow(
        mut from: std::io::PipeReader,
        mut to: std::io::PipeWriter,
        pause: Duration,
    ) -> Result<(), String> {
        std::thread::sleep(pause);
        let mut all = Vec::new();
        from.read_to_end(&mut all).map_err(|why| why.to_string())?;
        std::thread::sleep(pause);
        to.write_all(&all).map_err(|why| why.to_string())
    }

    fn piped(pause: Duration) -> PipedSession {
        PipedSession::spawn("slow", SessionInfo::default(), move |from, to| {
            slow(from, to, pause)
        })
        .expect("a session")
    }

    fn falling_back(format: &str, pause: Duration) -> Fallback {
        Fallback::open(
            alloc::vec!["software".to_string()],
            format,
            false,
            Box::new(move |_, _| Ok(piped(pause).into_object())),
            Box::new(|_, _| {}),
        )
        .expect("a session")
    }

    #[test]
    fn what_was_made_is_pulled_before_a_clock_that_went_back_is_said() {
        cibucan::testing::within(120, || {
            let session = PipedSession::spawn_failing(
                "converting",
                SessionInfo::default(),
                |_from, mut to| {
                    to.write_all(&[7; 200_000]).expect("written");
                    Err(cibucan::error::clock_went_back("the clock went back"))
                },
            )
            .expect("a session");
            let waker = Waker::new();
            let flow = SessionFlow::start(
                session.into_object(),
                waker.signal(),
                cibucan::guatiao::Map::new(),
            )
            .expect("a run");
            // Nothing is pulled until the failure is in.
            while flow.state().failed.is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut run = RunHandle::new(into_run(flow));
            let mut slots = Slots::new(4);
            let mut given = 0;
            let why = loop {
                if let Err(why) = run.pull(0, &mut slots) {
                    break why;
                }
                while let Some(unit) = slots.take() {
                    given += unit.bytes(0).map_or(0, <[u8]>::len);
                }
            };
            assert_eq!(given, 200_000);
            assert!(cibucan::error::is_clock_went_back(&why), "{why:?}");
        });
    }

    #[test]
    fn a_session_that_signals_is_never_waited_on_with_a_timeout() {
        cibucan::testing::within(120, || {
            let input: Vec<u8> = (0..4_000_000u32).map(|at| (at * 7 % 251) as u8).collect();
            let (kept, longest, _) = through(piped(Duration::ZERO), &input);
            assert_eq!(kept, input);
            assert_eq!(longest, 0);
        });
    }

    #[test]
    fn a_session_with_nothing_to_do_is_left_alone_until_it_tells() {
        cibucan::testing::within(120, || {
            // More than is queued for it, so its input is full while it has not begun.
            let input: Vec<u8> = (0..12_000_000u32).map(|at| (at * 7 % 251) as u8).collect();
            let pause = Duration::from_millis(500);
            let (kept, _, polls) = through(piped(pause), &input);
            assert!(kept == input);
            assert!(polls < 5_000, "asked {polls} times");
            let (kept, _, polls) = through(falling_back("application/x", pause), &input);
            assert!(kept == input);
            assert!(polls < 5_000, "asked {polls} times");
        });
    }

    #[test]
    fn output_that_is_held_back_is_read_on_without_being_told_again() {
        cibucan::testing::within(120, || {
            // Packets of a transport stream with no place to cut it: all of it is held until the end.
            let mut packet = alloc::vec![0xFF; 188];
            packet[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
            let input = packet.repeat(20_000);
            let (kept, _, _) = through(falling_back("video/mp2t", Duration::ZERO), &input);
            assert!(kept == input, "{} of {}", kept.len(), input.len());
        });
    }

    #[test]
    fn the_end_is_seen_every_time() {
        cibucan::testing::within(120, || {
            for _ in 0..500 {
                assert_eq!(through(piped(Duration::ZERO), b"short").0, b"short");
            }
        });
    }
}
