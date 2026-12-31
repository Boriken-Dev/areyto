//! An enricher's walk over the capture its job is for: its progress told, its cancellation heeded, and a capture that
//! breaks partway kept for what was read before.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use std::io::Read;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::enricher::EnrichInput;
use areyto_api::models::Notice;
use areyto_api::{ByteStream, error};

use super::{Frame, frames};
use crate::Reader;

/// Frames between two reports of progress.
const REPORT: u64 = 4096;

/// Counts the bytes read; the count is shared with the walk's visitor.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Shows `visit` every frame of `input`'s capture, in file order.
///
/// Answers the notices to report: a warning `capture` when it ends early, after what was read. A capture that gives
/// no frame before it breaks is an error, as is a cancelled job (`gone`).
pub fn walk(
    input: &mut dyn EnrichInput,
    mut visit: impl FnMut(Frame<'_>),
) -> Result<Vec<Notice>, ProviderError> {
    let mut stream = input.open(0)?;
    let total = ByteStream::size(&mut *stream)
        .ok()
        .filter(|s| *s > 0)
        .map(|s| s as f64);
    let read = Arc::new(AtomicU64::new(0));
    let reader = Counted {
        inner: Reader::new(&mut *stream),
        read: Arc::clone(&read),
    };
    let mut seen = 0u64;
    let mut stopped = None;
    let walked = frames(reader, |frame| {
        visit(frame);
        seen += 1;
        if seen.is_multiple_of(REPORT) {
            let done = total.map_or(0.0, |t| (read.load(Ordering::Relaxed) as f64 / t).min(1.0));
            stopped = match input.progress(done) {
                Ok(true) => None,
                Ok(false) => Some(error::gone("the job was cancelled")),
                Err(e) => Some(e),
            };
        }
        stopped.is_none()
    });
    if let Some(why) = stopped {
        return Err(why);
    }
    let mut notices = Vec::new();
    if let Err(stop) = walked {
        let why = ProviderError::from(stop);
        if seen == 0 {
            return Err(why);
        }
        notices.push(Notice::warning(
            "capture",
            format!("the capture ends after {seen} frames: {}", why.message()),
        ));
    }
    let _ = input.progress(1.0);
    Ok(notices)
}
