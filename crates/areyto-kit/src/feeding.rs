//! A play target's session whose bytes a thread of its own hands on.
//!
//! The target answers its session at once and the thread feeds; both hold one [`Feeding`]. A session that ended stays
//! as it ended, whatever the thread meets after, and one that was cancelled tells its events nothing more.

use alloc::sync::Arc;
use core::fmt::Display;
use core::sync::atomic::{AtomicBool, Ordering};
use std::io::{self, Read, Write};
use std::sync::{Mutex, PoisonError};

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::play_target::{Command, SessionState};
use areyto_api::{PlayEvents, error, names};

/// Where a session stands, shared by the session and the thread that feeds it.
#[derive(Debug)]
pub struct Feeding {
    state: Mutex<SessionState>,
    cancelled: AtomicBool,
}

impl Feeding {
    /// One that is starting.
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Arc<Feeding> {
        Arc::new(Feeding {
            state: Mutex::new(SessionState::new(names::state::STARTING)),
            cancelled: AtomicBool::new(false),
        })
    }

    /// Where it stands.
    pub fn state(&self) -> SessionState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether it was cancelled: the thread stops between two writes.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn set(&self, state: &str, reason: Option<String>) -> SessionState {
        let mut current = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if current.state != names::state::ENDED && current.state != names::state::FAILED {
            current.state = state.to_string();
            current.reason = reason;
        }
        current.clone()
    }

    /// The thread's word that it has begun: the session plays, unless it ended before.
    pub fn playing(&self, events: &mut dyn PlayEvents) {
        if !self.cancelled() {
            let _ = events.state_changed(self.set(names::state::PLAYING, None));
        }
    }

    /// The thread's last word: the session ended, or failed for the reason given. A cancelled one is over already.
    pub fn finish<T, E: Display>(&self, events: &mut dyn PlayEvents, outcome: Result<T, E>) {
        if self.cancelled() {
            return;
        }
        match outcome {
            Ok(_) => {
                let _ = events.state_changed(self.set(names::state::ENDED, None));
                let _ = events.ended();
            }
            Err(why) => {
                let reason = why.to_string();
                let _ = events.state_changed(self.set(names::state::FAILED, Some(reason.clone())));
                let _ = events.failed(&reason);
            }
        }
    }

    /// Does `command` when it is `cancel`, the one a session fed this way takes: it ends the session, and answers
    /// whether this was the first. `what` is the session in a person's words, such as `an export`.
    ///
    /// # Errors
    ///
    /// `unsupported` for any other command.
    pub fn command(&self, what: &str, command: &Command) -> Result<bool, ProviderError> {
        if command.name != names::command::CANCEL {
            return Err(error::unsupported(&format!(
                "{what} takes only '{}'",
                names::command::CANCEL
            )));
        }
        Ok(self.cancel())
    }

    /// Ends the session as cancelled, answering whether this was the first time.
    pub fn cancel(&self) -> bool {
        let first = !self.cancelled.swap(true, Ordering::SeqCst);
        self.set(names::state::ENDED, Some("cancelled".to_string()));
        first
    }
}

/// Copies `input` into `out` until it ends, answering how many bytes; `stopped` is asked before each read.
///
/// # Errors
///
/// When `input` or `out` fails; `Interrupted` once `stopped` says so.
pub fn copy(
    mut input: impl Read,
    out: &mut impl Write,
    stopped: impl Fn() -> bool,
) -> io::Result<u64> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut written = 0_u64;
    loop {
        if stopped() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = match input.read(&mut buffer) {
            Ok(0) => return Ok(written),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        out.write_all(&buffer[..n])?;
        written += n as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Told(Vec<String>);

    impl PlayEvents for Told {
        fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError> {
            self.0.push(state.state);
            Ok(())
        }

        fn progress(&mut self, _: u64, _: u64) -> Result<(), ProviderError> {
            Ok(())
        }

        fn ended(&mut self) -> Result<(), ProviderError> {
            self.0.push("over".to_string());
            Ok(())
        }

        fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
            self.0.push(reason.to_string());
            Ok(())
        }
    }

    #[test]
    fn a_session_tells_how_it_went() {
        let mut told = Told::default();
        let fed = Feeding::new();
        fed.playing(&mut told);
        fed.finish(&mut told, Ok::<_, io::Error>(3));
        assert_eq!(told.0, ["playing", "ended", "over"]);

        let mut told = Told::default();
        let fed = Feeding::new();
        fed.finish(&mut told, Err::<(), _>("the disk is full"));
        assert_eq!(told.0, ["failed", "the disk is full"]);
        assert_eq!(fed.state().reason.as_deref(), Some("the disk is full"));
    }

    #[test]
    fn a_cancelled_session_stays_so_and_says_no_failure() {
        let mut told = Told::default();
        let fed = Feeding::new();
        assert!(fed.command("a copy", &Command::new("pause")).is_err());
        assert!(!fed.cancelled());
        let cancel = Command::new(names::command::CANCEL);
        assert!(fed.command("a copy", &cancel).expect("cancelled"));
        assert!(!fed.command("a copy", &cancel).expect("again"));
        fed.playing(&mut told);
        fed.finish(&mut told, Err::<(), _>("the pipe broke"));
        assert!(told.0.is_empty(), "{:?}", told.0);
        assert_eq!(fed.state().state, names::state::ENDED);
        assert_eq!(fed.state().reason.as_deref(), Some("cancelled"));
    }

    #[test]
    fn a_copy_stops_when_told() {
        let mut out = Vec::new();
        assert_eq!(copy(&b"abc"[..], &mut out, || false).expect("copied"), 3);
        assert_eq!(out, b"abc");
        let stopped = copy(io::repeat(0), &mut io::sink(), || true).expect_err("stopped");
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    }
}
