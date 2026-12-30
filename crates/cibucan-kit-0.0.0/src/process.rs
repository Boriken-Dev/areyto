//! A child process as a [`Session`]: what is written goes to its
//! standard input, what it writes to standard output is read back.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::any::Any;
use core::time::Duration;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use cibucan_media::guatiao::Status;
use cibucan_media::guatiao::library::ProviderError;
use cibucan_media::{Session, readiness};
use cibucan_media::{SessionInfo, error};

use crate::ReaderSession;
use crate::feed::{Fed, Taken};
use crate::said::each_line;
use crate::told::Told;

/// How many lines of standard error are kept for an error message.
const STDERR_LINES: usize = 8;
/// How long a process that closed its output is given to exit before its
/// status stops being waited for.
const EXIT_WAIT: Duration = Duration::from_millis(500);

/// The program called `name` that was installed with the one running:
/// in the directory its executable is in, or the one above, which is
/// where a build leaves a program a test of it runs beside.
pub fn beside(name: &str) -> Option<PathBuf> {
    places_beside(name)
        .into_iter()
        .find(|program| program.is_file())
}

/// Where [`beside`] looks for `name`, in its order; none when the running
/// program's own path is not known.
pub fn places_beside(name: &str) -> Vec<PathBuf> {
    let Ok(running) = std::env::current_exe() else {
        return Vec::new();
    };
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    running
        .ancestors()
        .skip(1)
        .take(2)
        .map(|directory| directory.join(&file))
        .collect()
}

/// Whether the process was ended by a signal it cannot refuse.
#[cfg(unix)]
fn killed(ended: ExitStatus) -> bool {
    /// `SIGKILL`, the same on every Unix.
    const KILL: i32 = 9;
    std::os::unix::process::ExitStatusExt::signal(&ended) == Some(KILL)
}

#[cfg(not(unix))]
fn killed(_: ExitStatus) -> bool {
    false
}

/// A stream session over a filter process.
///
/// Nothing here blocks its caller except `poll`, up to its timeout: the
/// input is written by a thread of its own from a bounded queue, and the
/// output is read by another. `close` ends the input, after which the
/// process is expected to finish what it has and exit; dropping the
/// session kills it.
pub struct ProcessSession {
    program: String,
    output: ReaderSession,
    input: Fed,
    child: Child,
    stderr: Arc<Mutex<VecDeque<String>>>,
    /// Disconnects when everything the process said has been read.
    stderr_read: Receiver<()>,
    /// Whether the exit status was already looked at.
    judged: bool,
    /// An exit code that means a failure of its own, and the status it is answered with.
    coded: Option<(i32, Status)>,
    held: Option<Box<dyn Any + Send>>,
}

impl core::fmt::Debug for ProcessSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ProcessSession")
            .field("program", &self.program)
            .field("judged", &self.judged)
            .finish_non_exhaustive()
    }
}

impl ProcessSession {
    /// Starts `command` with its three standard streams piped, and
    /// describes what it produces as `info`.
    ///
    /// A program that cannot be found is `GUATIAO_ERR_NOT_FOUND`.
    pub fn spawn(mut command: Command, info: SessionInfo) -> Result<ProcessSession, ProviderError> {
        let program = command.get_program().to_string_lossy().into_owned();
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|failed| {
                let message = format!("`{program}` could not be run: {failed}");
                // A path that is not there is not found, whatever a sandbox answers for it.
                let named = std::path::Path::new(&program);
                let gone_path = named.components().count() > 1 && !named.exists();
                match failed.kind() {
                    ErrorKind::NotFound => error::not_found(&message),
                    _ if gone_path => error::not_found(&message),
                    _ => error::internal(&message),
                }
            })?;
        let piped = "a stream that was asked to be piped is there";
        let stdin = child.stdin.take().expect(piped);
        let stdout = child.stdout.take().expect(piped);
        let stderr_pipe = child.stderr.take().expect(piped);

        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let kept = Arc::clone(&stderr);
        let (reading, stderr_read) = sync_channel::<()>(0);
        let told = Told::new();
        let threads = (|| {
            let thread = |name: &str| std::thread::Builder::new().name(format!("{program} {name}"));
            let input = Fed::start(&format!("{program} stdin"), stdin, Arc::clone(&told))?;
            thread("stderr").spawn(move || {
                // Dropped when this thread ends, which is the signal.
                let _reading = reading;
                each_line(stderr_pipe, |line| {
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    if kept.len() == STDERR_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line.to_string());
                });
            })?;
            Ok::<_, std::io::Error>(input)
        })();
        let started = threads
            .map_err(|failed| error::internal(&format!("could not start a thread: {failed}")))
            .and_then(|input| {
                let output = ReaderSession::telling(
                    &format!("{program} stdout"),
                    stdout,
                    info,
                    Arc::clone(&told),
                )?;
                Ok((input, output))
            });
        match started {
            Ok((input, output)) => Ok(ProcessSession {
                program,
                output,
                input,
                child,
                stderr,
                stderr_read,
                judged: false,
                coded: None,
                held: None,
            }),
            Err(failed) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(failed)
            }
        }
    }

    /// Answers a process that exits with `code` with `status`, where any other failure is internal. A write that
    /// finds it gone takes nothing, and the failure is said once its output has been read to the end.
    pub fn failing_as(mut self, code: i32, status: Status) -> ProcessSession {
        self.coded = Some((code, status));
        self
    }

    /// Keeps `value` alive until the session is dropped.
    pub fn holding(mut self, value: impl Any + Send) -> ProcessSession {
        self.held = Some(Box::new(value));
        self
    }

    /// The process id, for a log line.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// What the process last said on standard error.
    fn last_words(&self) -> String {
        let kept = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// How the process ended, waited for [`EXIT_WAIT`] at most.
    fn exited(&mut self) -> Option<ExitStatus> {
        let deadline = Instant::now() + EXIT_WAIT;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => return None,
            }
        }
    }

    /// The status of its own an exit of `ended` is answered with, if it has one.
    fn status_of(&self, ended: ExitStatus) -> Option<Status> {
        let (code, status) = self.coded?;
        (ended.code() == Some(code)).then_some(status)
    }

    /// What is said of a process that ended as `ended`, and otherwise that it did `what`. Its last words say nothing of
    /// being killed: they are of something else, and come after.
    fn told(&self, ended: Option<ExitStatus>, what: &str) -> String {
        let what = match ended {
            Some(ended) if killed(ended) => {
                "was killed, as the system does to one that takes more memory than is left"
            }
            _ => what,
        };
        format!("`{}` {what}: {}", self.program, self.last_words())
    }

    /// Once the output has ended: an error if the process failed. A process
    /// that has not exited within [`EXIT_WAIT`] is not judged.
    fn judge(&mut self) -> Result<(), ProviderError> {
        if core::mem::replace(&mut self.judged, true) {
            return Ok(());
        }
        let Some(ended) = self.exited().filter(|ended| !ended.success()) else {
            return Ok(());
        };
        // Its last words may still be in the pipe. Bounded, in case
        // something it started holds the pipe open.
        let _ = self.stderr_read.recv_timeout(EXIT_WAIT);
        let message = self.told(Some(ended), &format!("failed ({ended})"));
        Err(match self.status_of(ended) {
            Some(status) => ProviderError::new(status, &message),
            None => error::internal(&message),
        })
    }
}

impl Session for ProcessSession {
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
            // A process that closed its output takes no more input either.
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
                let ended = self.exited();
                if ended.is_some_and(|ended| self.status_of(ended).is_some()) {
                    self.input.close();
                    return Ok(0);
                }
                Err(error::gone(&self.told(ended, "stopped reading its input")))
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
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.judged = true;
        self.output.close()
    }
}

impl Drop for ProcessSession {
    fn drop(&mut self) {
        // Killed rather than left to finish: whoever drops a session wants
        // nothing more from it. Waited for, so no zombie is left behind.
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.held = None;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::feed::QUEUED_WRITES;

    fn shell(script: &str) -> ProcessSession {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        ProcessSession::spawn(command, SessionInfo::default()).expect("sh runs")
    }

    /// Everything the session delivers until it ends.
    fn read_all(session: &mut ProcessSession) -> Result<Vec<u8>, ProviderError> {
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

    #[test]
    fn what_is_written_comes_back_through_the_process() {
        let mut session = shell("tr a-z A-Z");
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
    fn a_process_that_fails_is_reported_with_what_it_said() {
        let mut session = shell("echo partial; echo 'the input is not a stream' >&2; exit 3");
        let failed = read_all(&mut session).expect_err("it exited with 3");
        let message = failed.message();
        assert!(
            message.starts_with("`sh` failed (exit status: 3): "),
            "{message}"
        );
        assert!(message.ends_with("the input is not a stream"), "{message}");
        // Said once; after that the session has simply ended.
        assert_eq!(session.poll(0, 0).expect("answers"), readiness::ENDED);
    }

    #[test]
    #[cfg(unix)]
    fn a_process_the_system_killed_is_said_to_be_killed() {
        let mut session = shell("echo 'no such device' >&2; kill -9 $$");
        let failed = read_all(&mut session).expect_err("it was killed");
        let message = failed.message();
        assert!(message.starts_with("`sh` was killed"), "{message}");
        assert!(message.contains("more memory than is left"), "{message}");
    }

    #[test]
    fn a_program_is_found_beside_this_one_or_not_at_all() {
        let running = std::env::current_exe().expect("this test is a program");
        let name = running.file_stem().expect("with a name");
        let found = beside(&name.to_string_lossy()).expect("it is beside itself");
        assert_eq!(found, running);
        assert_eq!(beside("no-such-program-was-installed"), None);
    }

    #[test]
    fn a_program_that_is_not_there_is_not_found() {
        let refused =
            ProcessSession::spawn(Command::new("/nonexistent/filter"), SessionInfo::default())
                .expect_err("there is no such program");
        assert_eq!(
            refused.status,
            cibucan_media::guatiao::Status::GUATIAO_ERR_NOT_FOUND
        );
        assert!(
            refused
                .message()
                .contains("`/nonexistent/filter` could not be run")
        );
    }

    #[test]
    fn a_process_that_does_not_read_stops_taking_input_without_blocking() {
        let mut session = shell("sleep 30");
        let chunk = vec![0u8; 64 * 1024];
        let started = Instant::now();
        let taken = (0..10 * QUEUED_WRITES)
            .take_while(|_| session.write(&chunk).expect("answers") > 0)
            .count();
        assert!(
            (QUEUED_WRITES..10 * QUEUED_WRITES).contains(&taken),
            "{taken}"
        );
        // Full: not writable, and saying so took no time to speak of.
        assert_eq!(session.poll(readiness::WRITABLE, 20).expect("polls"), 0);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dropping_the_session_kills_and_reaps_the_process() {
        let held = Arc::new(());
        let session = shell("sleep 30").holding(Arc::clone(&held));
        let process = format!("/proc/{}", session.id());
        assert!(std::path::Path::new(&process).exists());
        drop(session);
        assert!(
            !std::path::Path::new(&process).exists(),
            "neither running nor a zombie"
        );
        assert_eq!(Arc::strong_count(&held), 1);
    }
}
