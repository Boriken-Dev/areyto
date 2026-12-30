//! An engine fed a file and read as it answers, on the thread that asks.

use core::time::Duration;
use std::io::Read;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use areyto_api::error;
use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::ProviderError;
use cibucan::{RunHandle, Slots};

/// How long one answer may take, and how long an engine may move nothing.
const DEADLINE: Duration = Duration::from_secs(120);
pub(crate) const SILENT: Duration = Duration::from_secs(40);
/// The bytes offered to an engine at a time, and the units at a time.
const CHUNK: usize = 64 * 1024;
const SLOTS: usize = 4;

/// What wakes a reading that waits for its engine.
#[derive(Default)]
pub(crate) struct Woken {
    woken: Mutex<bool>,
    changed: Condvar,
}

impl Woken {
    pub(crate) fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    fn wait(&self, most: Duration) {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self
            .changed
            .wait_timeout_while(woken, most, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        *woken = false;
    }
}

/// What the failures of a reading say was read, and how long its engine may move nothing.
#[derive(Clone, Copy)]
pub(crate) struct Reading<'a> {
    pub(crate) called: &'a str,
    pub(crate) woken: &'a Woken,
    pub(crate) silent: Duration,
}

impl Reading<'_> {
    /// `why` with what was read, but for the node's busy answer, which says when to come again.
    pub(crate) fn failed(&self, why: ProviderError) -> ProviderError {
        match why.status {
            Status::GUATIAO_ERR_BUSY => why,
            _ => ProviderError::new(
                why.status,
                &format!("{} could not be read: {}", self.called, why.message()),
            ),
        }
    }

    /// Feeds `input` to `run` and hands `take` what it answers, with whether its description changed, until `take`
    /// says that it has enough or the engine ends.
    pub(crate) fn drive(
        &self,
        run: &mut RunHandle,
        input: &mut dyn Read,
        mut take: impl FnMut(&mut RunHandle, bool, &mut Slots) -> Result<bool, ProviderError>,
    ) -> Result<(), ProviderError> {
        let mut into = Slots::new(SLOTS);
        let mut from = Slots::new(SLOTS);
        let began = Instant::now();
        let mut moved_at = began;
        let (mut read_all, mut said_end) = (false, false);
        loop {
            while !read_all && !into.is_full() {
                let mut bytes = vec![0; CHUNK];
                let got = input.read(&mut bytes).map_err(|why| {
                    error::internal(&format!("its file could not be read: {why}"))
                })?;
                if got == 0 {
                    read_all = true;
                    break;
                }
                bytes.truncate(got);
                let _ = into.put(cibucan::unit::unit_of_vec(bytes));
            }
            let mut moved = 0;
            if !into.is_empty() {
                moved += run
                    .offer(0, &mut into)
                    .map_err(|why| self.failed(why))?
                    .count;
            } else if !said_end {
                run.end(0).map_err(|why| self.failed(why))?;
                said_end = true;
                moved += 1;
            }
            let pulled = run.pull(0, &mut from).map_err(|why| self.failed(why))?;
            moved += pulled.count;
            if take(run, pulled.changed, &mut from)? || pulled.ended {
                return Ok(());
            }
            if moved == 0 {
                if moved_at.elapsed() > self.silent {
                    return Err(error::internal(&format!(
                        "{} could not be read: the engine stopped answering",
                        self.called
                    )));
                }
                self.woken.wait(Duration::from_millis(100));
            } else {
                moved_at = Instant::now();
            }
            if began.elapsed() > DEADLINE {
                return Err(error::internal(&format!(
                    "{} could not be read in {} s",
                    self.called,
                    DEADLINE.as_secs()
                )));
            }
        }
    }
}
