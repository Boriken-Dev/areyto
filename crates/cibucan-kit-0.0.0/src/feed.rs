//! What is written to a session, handed on by a thread of its own.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::io::Write;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

use crate::told::{TellOnDrop, Told};

/// How many written chunks may wait to be handed on. When this many are
/// waiting, a write takes nothing: that is the backpressure on whoever
/// feeds the session.
pub(crate) const QUEUED_WRITES: usize = 64;

/// The most one write takes: what is queued is bounded in bytes too, so a writer that offers everything at once is
/// still held back by a reader that stops.
pub(crate) const WRITE_BYTES: usize = 64 * 1024;

/// What became of a write.
pub(crate) enum Taken {
    /// This many of its bytes were queued, from the front: at most [`WRITE_BYTES`].
    Some(usize),
    /// None of it: the queue is full, or the input was closed.
    None,
    /// None of it, and none ever again: whatever read the input stopped.
    Gone,
}

/// The input of a session: a bounded queue, and a thread that writes
/// what is in it wherever it goes.
pub(crate) struct Fed {
    /// `None` once the input was closed.
    input: Option<SyncSender<Vec<u8>>>,
    queued: Arc<AtomicUsize>,
}

impl Fed {
    /// Starts a thread named `name` that writes to `sink`. Dropping
    /// `sink`, which the thread does when the input is closed, is what
    /// tells whatever reads it that its input is over.
    /// Each chunk written, and the thread's end, is told to `told`.
    pub(crate) fn start<W>(name: &str, sink: W, told: Arc<Told>) -> std::io::Result<Fed>
    where
        W: Write + Send + 'static,
    {
        let (sender, chunks) = sync_channel(QUEUED_WRITES);
        let queued = Arc::new(AtomicUsize::new(0));
        let written = Arc::clone(&queued);
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || feed(sink, chunks, written, &told))?;
        Ok(Fed {
            input: Some(sender),
            queued,
        })
    }

    /// Whether a write would be taken.
    pub(crate) fn writable(&self) -> bool {
        self.input.is_some() && self.queued.load(Ordering::SeqCst) < QUEUED_WRITES
    }

    /// Takes the first [`WRITE_BYTES`] of `src` at most, or none of it.
    pub(crate) fn write(&mut self, src: &[u8]) -> Taken {
        let Some(input) = &self.input else {
            return Taken::None;
        };
        if src.is_empty() {
            return Taken::None;
        }
        // Counted first, so the feeding thread never decrements below zero.
        self.queued.fetch_add(1, Ordering::SeqCst);
        let taken = src.len().min(WRITE_BYTES);
        match input.try_send(src[..taken].to_vec()) {
            Ok(()) => Taken::Some(taken),
            Err(refused) => {
                self.queued.fetch_sub(1, Ordering::SeqCst);
                match refused {
                    TrySendError::Full(_) => Taken::None,
                    TrySendError::Disconnected(_) => Taken::Gone,
                }
            }
        }
    }

    /// Ends the input: what is queued is still written, and then the
    /// sink is dropped.
    pub(crate) fn close(&mut self) {
        self.input = None;
    }
}

/// Writes queued chunks until the queue is closed or the sink stops
/// taking them.
fn feed<W: Write>(
    mut sink: W,
    chunks: Receiver<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    told: &Arc<Told>,
) {
    let _ending = TellOnDrop(Arc::clone(told));
    for chunk in chunks {
        let written = sink.write_all(&chunk);
        queued.fetch_sub(1, Ordering::SeqCst);
        told.tell();
        if written.is_err() {
            return;
        }
    }
}
