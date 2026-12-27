//! A blocking [`Read`] as a [`Session`].

use alloc::sync::Arc;
use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::io::{ErrorKind, Read};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};

use cibucan_media::guatiao::library::ProviderError;
use cibucan_media::{Session, readiness};
use cibucan_media::{SessionInfo, error};

use crate::told::{TellOnDrop, Told};

/// The most bytes one read of the underlying reader asks for.
const READ_BYTES: usize = 64 * 1024;
/// How many reads may wait for the session's caller before the reader
/// thread stops reading. This is the backpressure on the far end.
const QUEUED_READS: usize = 32;

/// What a reader's `read` fails with to say it has nothing yet and has
/// not ended: `io::Error::other(Quiet)`. A reader that can wait forever
/// for its first byte, as a program that is still starting can, answers
/// this now and then, so that its thread can find out that nobody wants
/// the stream any more and let the reader go.
#[derive(Debug)]
pub struct Quiet;

impl core::fmt::Display for Quiet {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("nothing to read yet")
    }
}

impl core::error::Error for Quiet {}

/// A stream session over anything that can be read.
///
/// The reader runs on a thread of its own, so its blocking never reaches
/// the session's caller: `poll` waits at most its timeout and `read` never
/// waits. The thread ends when the reader does, at the first read after
/// the session was closed or dropped, or when the reader says it is
/// [`Quiet`] after that.
pub struct ReaderSession {
    /// `None` once closed, which is what tells the thread to stop.
    chunks: Option<Receiver<Result<Vec<u8>, String>>>,
    /// The chunk being handed out, and how much of it already was.
    current: Vec<u8>,
    taken: usize,
    info: SessionInfo,
    /// Something to keep for as long as the session lives.
    held: Option<Box<dyn Any + Send>>,
    /// Whether anyone still wants the stream: what the thread looks at
    /// when its reader has nothing.
    wanted: Arc<AtomicBool>,
    /// Told of each chunk read, and of the end.
    pub(crate) told: Arc<Told>,
}

impl Drop for ReaderSession {
    fn drop(&mut self) {
        self.wanted.store(false, Ordering::SeqCst);
    }
}

impl core::fmt::Debug for ReaderSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ReaderSession")
            .field("taken", &self.taken)
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl ReaderSession {
    /// Starts reading `reader` on a thread named `name`.
    pub fn spawn<R>(
        name: &str,
        reader: R,
        info: SessionInfo,
    ) -> Result<ReaderSession, ProviderError>
    where
        R: Read + Send + 'static,
    {
        ReaderSession::telling(name, reader, info, Told::new())
    }

    /// Starts reading `reader`, telling `told` of what it reads.
    pub(crate) fn telling<R>(
        name: &str,
        reader: R,
        info: SessionInfo,
        told: Arc<Told>,
    ) -> Result<ReaderSession, ProviderError>
    where
        R: Read + Send + 'static,
    {
        let (sender, chunks) = sync_channel(QUEUED_READS);
        let wanted = Arc::new(AtomicBool::new(true));
        let still = Arc::clone(&wanted);
        let telling = Arc::clone(&told);
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || pump(reader, sender, &still, &telling))
            .map_err(|failed| {
                error::internal(&format!("could not start a reader thread: {failed}"))
            })?;
        Ok(ReaderSession {
            chunks: Some(chunks),
            current: Vec::new(),
            taken: 0,
            info,
            held: None,
            wanted,
            told,
        })
    }

    /// Keeps `value` alive until the session is closed or dropped: a
    /// permit, a child process, whatever must not outlive the stream.
    pub fn holding(mut self, value: impl Any + Send) -> ReaderSession {
        self.held = Some(Box::new(value));
        self
    }

    fn has_bytes(&self) -> bool {
        self.taken < self.current.len()
    }

    /// Makes `chunk` the one being handed out, or records the end.
    fn take(&mut self, next: Option<Result<Vec<u8>, String>>) -> Result<(), ProviderError> {
        match next {
            Some(Ok(chunk)) => {
                self.current = chunk;
                self.taken = 0;
                Ok(())
            }
            Some(Err(failed)) => {
                self.chunks = None;
                Err(error::gone(&failed))
            }
            None => {
                self.chunks = None;
                Ok(())
            }
        }
    }
}

fn pump<R: Read>(
    mut reader: R,
    sender: SyncSender<Result<Vec<u8>, String>>,
    wanted: &AtomicBool,
    told: &Arc<Told>,
) {
    let _ending = TellOnDrop(Arc::clone(told));
    // Dropped before the end is told, so who is woken by it finds the end.
    let sender = sender;
    loop {
        let mut chunk = vec![0u8; READ_BYTES];
        let message = match reader.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => {
                chunk.truncate(read);
                Ok(chunk)
            }
            Err(failed) if failed.kind() == ErrorKind::Interrupted => continue,
            // Nothing yet, and no send to fail by: asked outright.
            Err(failed) if failed.get_ref().is_some_and(|inner| inner.is::<Quiet>()) => {
                match wanted.load(Ordering::SeqCst) {
                    true => continue,
                    false => return,
                }
            }
            Err(failed) => Err(failed.to_string()),
        };
        let last = message.is_err();
        // A send fails once the session is gone: nobody wants the rest.
        if sender.send(message).is_err() || last {
            return;
        }
        told.tell();
    }
}

impl Session for ReaderSession {
    fn signal(
        &mut self,
        signal: cibucan_media::guatiao::library::Object<dyn cibucan::kinds::Signal>,
    ) -> Result<bool, ProviderError> {
        self.told.set(signal);
        Ok(true)
    }

    fn poll(&mut self, _interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
        if self.has_bytes() {
            return Ok(readiness::READABLE);
        }
        let Some(chunks) = &self.chunks else {
            return Ok(readiness::ENDED);
        };
        match chunks.recv_timeout(Duration::from_millis(u64::from(timeout_ms))) {
            Ok(next) => self.take(Some(next))?,
            Err(RecvTimeoutError::Timeout) => return Ok(0),
            Err(RecvTimeoutError::Disconnected) => self.take(None)?,
        }
        Ok(if self.has_bytes() {
            readiness::READABLE
        } else {
            readiness::ENDED
        })
    }

    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        if !self.has_bytes()
            && let Some(chunks) = &self.chunks
        {
            match chunks.try_recv() {
                Ok(next) => self.take(Some(next))?,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.take(None)?,
            }
        }
        let ready = &self.current[self.taken..];
        let copied = ready.len().min(dst.len());
        dst[..copied].copy_from_slice(&ready[..copied]);
        self.taken += copied;
        Ok(copied as i64)
    }

    fn write(&mut self, _src: &[u8]) -> Result<i64, ProviderError> {
        Err(error::unsupported("this session takes no input"))
    }

    fn end_input(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }

    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        Ok(self.info.clone())
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        self.wanted.store(false, Ordering::SeqCst);
        self.chunks = None;
        self.current.clear();
        self.taken = 0;
        self.held = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn who_is_told_of_the_end_finds_it() {
        let (reads, writes) = std::io::pipe().expect("a pipe");
        let mut session =
            ReaderSession::spawn("ends", reads, SessionInfo::default()).expect("a session");
        let (told, tellings) = std::sync::mpsc::channel();
        // Whoever is woken looks before the thread that wakes them goes on.
        let signal = cibucan::flow::signal(move || {
            let _ = told.send(());
            std::thread::sleep(Duration::from_millis(200));
        });
        assert!(session.signal(signal).expect("taken"));
        drop(writes);
        tellings
            .recv_timeout(Duration::from_secs(20))
            .expect("the end is told");
        let found = session.poll(readiness::READABLE, 0).expect("polls");
        assert_eq!(found, readiness::ENDED);
    }

    /// Everything a session delivers before it ends.
    fn read_all(session: &mut ReaderSession) -> Result<Vec<u8>, ProviderError> {
        let mut out = Vec::new();
        let mut buffer = [0u8; 1000];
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
    fn everything_the_reader_had_is_delivered_and_then_it_ends() {
        let bytes: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let mut session =
            ReaderSession::spawn("test", Cursor::new(bytes.clone()), SessionInfo::default())
                .expect("a thread");
        assert_eq!(read_all(&mut session).expect("no failure"), bytes);
        assert_eq!(session.poll(0, 0).expect("still answers"), readiness::ENDED);
        assert_eq!(session.read(&mut [0u8; 8]).expect("still answers"), 0);
    }

    #[test]
    fn a_reader_that_fails_is_reported_after_what_it_delivered() {
        struct Flaky(u8);
        impl Read for Flaky {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => {
                        buf[..3].copy_from_slice(b"abc");
                        Ok(3)
                    }
                    _ => Err(std::io::Error::other("the source went away")),
                }
            }
        }
        let mut session =
            ReaderSession::spawn("test", Flaky(0), SessionInfo::default()).expect("a thread");
        let failed = read_all(&mut session).expect_err("the reader failed");
        assert_eq!(failed.message(), "the source went away");
        assert_eq!(session.poll(0, 0).expect("still answers"), readiness::ENDED);
    }

    #[test]
    fn a_poll_with_nothing_to_report_returns_at_its_timeout() {
        struct Never;
        impl Read for Never {
            fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_secs(3600));
                Ok(0)
            }
        }
        let mut session =
            ReaderSession::spawn("test", Never, SessionInfo::default()).expect("a thread");
        let started = std::time::Instant::now();
        assert_eq!(session.poll(readiness::READABLE, 30).expect("answers"), 0);
        assert!(started.elapsed() < Duration::from_secs(2));
        session.close().expect("closes");
        assert_eq!(session.poll(0, 0).expect("answers"), readiness::ENDED);
    }

    #[test]
    fn what_a_session_holds_is_released_when_it_closes() {
        let held = alloc::sync::Arc::new(());
        let mut session =
            ReaderSession::spawn("test", Cursor::new(vec![1u8]), SessionInfo::default())
                .expect("a thread")
                .holding(alloc::sync::Arc::clone(&held));
        assert_eq!(alloc::sync::Arc::strong_count(&held), 2);
        session.close().expect("closes");
        assert_eq!(alloc::sync::Arc::strong_count(&held), 1);
    }
}
