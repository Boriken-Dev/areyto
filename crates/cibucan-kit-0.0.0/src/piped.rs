//! Work done on a thread of this process as a [`Session`]: what is
//! written goes down a pipe the work reads, and what the work writes to
//! another is read back.

use alloc::sync::Arc;
use core::any::Any;
use core::time::Duration;
use std::io::{PipeReader, PipeWriter};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};

use cibucan_media::guatiao::library::ProviderError;
use cibucan_media::{Session, readiness};
use cibucan_media::{SessionInfo, error};

use crate::ReaderSession;
use crate::feed::{Fed, Taken};
use crate::told::Told;

/// How long work that closed its output is given to say how it went
/// before that stops being waited for.
const VERDICT_WAIT: Duration = Duration::from_millis(500);

/// A stream session over work that reads one pipe and writes another.
///
/// It is [`ProcessSession`](crate::ProcessSession) for something that
/// reads and writes file descriptors and is a library, not a program.
/// Nothing here blocks its caller except `poll`, up to its timeout.
/// `close` ends the input, after which the work is expected to finish
/// what it has and return. Dropping the session closes both pipes, which
/// is all that stops the work: its next read finds the input over and
/// its next write fails.
pub struct PipedSession {
    name: String,
    output: ReaderSession,
    input: Fed,
    /// How the work went, once it has returned. Disconnected without a
    /// word when it panicked.
    verdict: Receiver<Result<(), ProviderError>>,
    /// What came of it, once heard.
    heard: Option<Result<(), ProviderError>>,
    /// Whether the verdict was already looked at.
    judged: bool,
    /// Whether the work says its failures as errors ([`PipedSession::spawn_failing`]).
    coded: bool,
    held: Option<Box<dyn Any + Send>>,
}

impl core::fmt::Debug for PipedSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PipedSession")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl PipedSession {
    /// Starts `work` on a thread named after `name`, handing it the end
    /// of the pipe it reads its input from and the end it writes its
    /// output to, and describes what it produces as `info`. The work
    /// returns when its input is over, or why it could not go on.
    pub fn spawn<W>(name: &str, info: SessionInfo, work: W) -> Result<PipedSession, ProviderError>
    where
        W: FnOnce(PipeReader, PipeWriter) -> Result<(), String> + Send + 'static,
    {
        let work = move |reads, writes| work(reads, writes).map_err(|why| error::internal(&why));
        PipedSession::start(name, info, work, false)
    }

    /// As [`PipedSession::spawn`], for work that says why it could not go on as an error, whose status the session
    /// answers with. For a clock that went back (`error::is_clock_went_back`), a write that finds the work gone takes
    /// nothing, and the failure is said once its output has been read to the end.
    pub fn spawn_failing<W>(
        name: &str,
        info: SessionInfo,
        work: W,
    ) -> Result<PipedSession, ProviderError>
    where
        W: FnOnce(PipeReader, PipeWriter) -> Result<(), ProviderError> + Send + 'static,
    {
        PipedSession::start(name, info, work, true)
    }

    fn start<W>(
        name: &str,
        info: SessionInfo,
        work: W,
        coded: bool,
    ) -> Result<PipedSession, ProviderError>
    where
        W: FnOnce(PipeReader, PipeWriter) -> Result<(), ProviderError> + Send + 'static,
    {
        let failed = |what: &str, why: std::io::Error| {
            error::internal(&format!("could not start {what} for {name}: {why}"))
        };
        let (reads, written) = std::io::pipe().map_err(|why| failed("a pipe", why))?;
        let (read, writes) = std::io::pipe().map_err(|why| failed("a pipe", why))?;
        let (said, verdict) = sync_channel(1);
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let _ = said.send(work(reads, writes));
            })
            .map_err(|why| failed("a thread", why))?;
        let told = Told::new();
        let input = Fed::start(&format!("{name} input"), written, Arc::clone(&told))
            .map_err(|why| failed("a thread", why))?;
        let output = ReaderSession::telling(&format!("{name} output"), read, info, told)?;
        Ok(PipedSession {
            name: name.to_string(),
            output,
            input,
            verdict,
            heard: None,
            judged: false,
            coded,
            held: None,
        })
    }

    /// Keeps `value` alive until the session is dropped.
    pub fn holding(mut self, value: impl Any + Send) -> PipedSession {
        self.held = Some(Box::new(value));
        self
    }

    /// How the work went, waited for [`VERDICT_WAIT`] at most, and kept.
    fn hear(&mut self) -> Option<&Result<(), ProviderError>> {
        if self.heard.is_none() {
            self.heard = match self.verdict.recv_timeout(VERDICT_WAIT) {
                Ok(went) => Some(went.map_err(|why| {
                    let message = format!("{} failed: {}", self.name, why.message());
                    ProviderError::new(why.status, &message)
                })),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(Err(error::internal(&format!(
                    "{} stopped without saying why",
                    self.name
                )))),
            };
        }
        self.heard.as_ref()
    }

    /// Once the output has ended: an error if the work failed. Work that
    /// has not returned within [`VERDICT_WAIT`] is not judged.
    fn judge(&mut self) -> Result<(), ProviderError> {
        if core::mem::replace(&mut self.judged, true) {
            return Ok(());
        }
        match self.hear() {
            Some(Err(why)) => Err(ProviderError::new(why.status, why.message())),
            _ => Ok(()),
        }
    }
}

impl Session for PipedSession {
    fn signal(
        &mut self,
        signal: cibucan_media::guatiao::library::Object<dyn cibucan::kinds::Signal>,
    ) -> Result<bool, ProviderError> {
        self.output.told.set(signal);
        Ok(true)
    }

    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
        let writable = self.input.writable();
        let wanted_and_writable = writable && interest & readiness::WRITABLE != 0;
        let wait = if wanted_and_writable { 0 } else { timeout_ms };
        let mut state = self.output.poll(interest, wait)?;
        if writable {
            state |= readiness::WRITABLE;
        }
        if state & readiness::ENDED != 0 {
            // Work that closed its output takes no more input either.
            self.input.close();
            state &= !readiness::WRITABLE;
            if state & readiness::READABLE == 0 {
                self.judge()?;
            }
        }
        Ok(state)
    }

    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        self.output.read(dst)
    }

    /// Takes the first 64 KiB of `src` at most, or none of it.
    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        match self.input.write(src) {
            Taken::Some(taken) => Ok(taken as i64),
            Taken::None => Ok(0),
            Taken::Gone => {
                let later = self.coded
                    && match self.hear() {
                        // Still finishing what it writes: it says how it went at the end of that.
                        None => true,
                        Some(went) => went.as_ref().is_err_and(error::is_clock_went_back),
                    };
                if later {
                    self.input.close();
                    return Ok(0);
                }
                // Work that failed says why; only work that ended well simply takes no more.
                self.judge().and_then(|()| {
                    Err(error::gone(&format!(
                        "{} stopped reading its input",
                        self.name
                    )))
                })
            }
        }
    }

    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        self.output.info()
    }

    fn end_input(&mut self) -> Result<(), ProviderError> {
        self.input.close();
        Ok(())
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        self.input.close();
        self.judged = true;
        self.output.close()
    }
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use std::io::{Read, Write};
    use std::time::Instant;

    use super::*;

    /// Everything the session delivers until it ends.
    fn read_all(session: &mut PipedSession) -> Result<Vec<u8>, ProviderError> {
        let mut out = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let state = session.poll(readiness::READABLE, 2000)?;
            if state & readiness::READABLE != 0 {
                let read = session.read(&mut buffer)? as usize;
                out.extend_from_slice(&buffer[..read]);
            } else if state & readiness::ENDED != 0 {
                return Ok(out);
            }
        }
    }

    /// Writes back what it reads, in capitals, until its input is over.
    fn shouts(mut input: PipeReader, mut output: PipeWriter) -> Result<(), String> {
        let mut chunk = [0u8; 256];
        loop {
            match input.read(&mut chunk).map_err(|why| why.to_string())? {
                0 => return Ok(()),
                read => output
                    .write_all(&chunk[..read].to_ascii_uppercase())
                    .map_err(|why| why.to_string())?,
            }
        }
    }

    #[test]
    fn what_is_written_comes_back_through_the_work() {
        let mut session =
            PipedSession::spawn("shouting", SessionInfo::default(), shouts).expect("starts");
        assert_eq!(
            session.poll(readiness::WRITABLE, 1000).expect("polls") & readiness::WRITABLE,
            readiness::WRITABLE
        );
        assert_eq!(session.write(b"hello, ").expect("taken"), 7);
        assert_eq!(session.write(b"input").expect("taken"), 5);
        session.end_input().expect("the input ends");
        assert_eq!(
            session.write(b"late").expect("answers"),
            0,
            "closed takes nothing"
        );
        assert_eq!(read_all(&mut session).expect("it ran"), b"HELLO, INPUT");
        assert_eq!(session.poll(0, 0).expect("still answers"), readiness::ENDED);
    }

    #[test]
    fn work_that_fails_is_reported_with_what_it_said_after_what_it_wrote() {
        let work = |_input: PipeReader, mut output: PipeWriter| {
            output.write_all(b"partial").expect("written");
            Err("the input is not a stream".to_string())
        };
        let mut session =
            PipedSession::spawn("converting", SessionInfo::default(), work).expect("starts");
        let failed = read_all(&mut session).expect_err("it said why");
        assert_eq!(
            failed.message(),
            "converting failed: the input is not a stream"
        );
        // Said once; after that the session has simply ended.
        assert_eq!(session.poll(0, 0).expect("answers"), readiness::ENDED);
    }

    #[test]
    fn a_write_to_work_that_failed_says_why_it_failed() {
        let work = |_input: PipeReader, _output: PipeWriter| Err("no decoder for it".to_string());
        let mut session =
            PipedSession::spawn("converting", SessionInfo::default(), work).expect("starts");
        let started = Instant::now();
        let failed = loop {
            match session.write(&[0; 1024]) {
                Ok(_) => assert!(started.elapsed() < Duration::from_secs(5), "it took it all"),
                Err(why) => break why,
            }
            std::thread::yield_now();
        };
        assert_eq!(failed.message(), "converting failed: no decoder for it");
    }

    #[test]
    fn a_write_to_work_stopped_by_the_clock_takes_nothing_and_the_output_comes_before_why() {
        // It stops reading at once and is still writing when a write finds it gone.
        let work = |input: PipeReader, mut output: PipeWriter| {
            drop(input);
            std::thread::sleep(VERDICT_WAIT + Duration::from_millis(500));
            output.write_all(b"made").expect("written");
            Err(error::clock_went_back("the clock went back"))
        };
        let mut session = PipedSession::spawn_failing("converting", SessionInfo::default(), work)
            .expect("starts");
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(200) {
            session.write(&[0; 1024]).expect("taken or not");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut made = Vec::new();
        let mut buffer = [0u8; 64];
        let failed = loop {
            match session.poll(readiness::READABLE, 2000) {
                Ok(state) if state & readiness::READABLE != 0 => {
                    let read = session.read(&mut buffer).expect("read") as usize;
                    made.extend_from_slice(&buffer[..read]);
                }
                Ok(state) => assert_eq!(state & readiness::ENDED, 0, "it ended without why"),
                Err(why) => break why,
            }
            session.write(&[0; 1024]).expect("taken or not");
        };
        assert_eq!(made, b"made");
        assert!(error::is_clock_went_back(&failed), "{failed:?}");
        assert_eq!(failed.message(), "converting failed: the clock went back");
    }

    #[test]
    fn work_that_panics_ends_the_session_and_nothing_else() {
        let work = |_input: PipeReader, _output: PipeWriter| -> Result<(), String> {
            panic!("a decoder gave up")
        };
        let mut session =
            PipedSession::spawn("converting", SessionInfo::default(), work).expect("starts");
        let failed = read_all(&mut session).expect_err("it stopped");
        assert_eq!(failed.message(), "converting stopped without saying why");
    }

    #[test]
    fn dropping_the_session_ends_the_work_and_lets_go_of_what_it_held() {
        let held = Arc::new(());
        let (over, ended) = sync_channel(1);
        let work = move |input: PipeReader, output: PipeWriter| {
            let went = shouts(input, output);
            let _ = over.send(());
            went
        };
        let mut session = PipedSession::spawn("shouting", SessionInfo::default(), work)
            .expect("starts")
            .holding(Arc::clone(&held));
        assert_eq!(session.write(b"some").expect("taken"), 4);
        let started = Instant::now();
        drop(session);
        ended
            .recv_timeout(Duration::from_secs(5))
            .expect("its input was over, so it returned");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(Arc::strong_count(&held), 1);
    }
}
