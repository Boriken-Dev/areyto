//! Whom a session tells that its readiness may have changed: the signal its caller gave it, once given.

use alloc::sync::Arc;
use std::sync::{Mutex, PoisonError};

use cibucan::guatiao::library::Object;
use cibucan::kinds::Signal;

/// The signal a session was given, shared with the threads that move its bytes.
#[derive(Default)]
pub(crate) struct Told(Mutex<Option<Object<dyn Signal>>>);

impl Told {
    pub(crate) fn new() -> Arc<Told> {
        Arc::new(Told::default())
    }

    /// From now on, [`tell`](Told::tell) wakes `signal`.
    pub(crate) fn set(&self, signal: Object<dyn Signal>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(signal);
    }

    /// Something may have changed: bytes came, room was made, or the stream ended.
    pub(crate) fn tell(&self) {
        if let Some(signal) = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            signal.wake();
        }
    }
}

/// Tells when dropped: a thread that ends, however it ends, has changed what its session answers.
pub(crate) struct TellOnDrop(pub(crate) Arc<Told>);

impl Drop for TellOnDrop {
    fn drop(&mut self) {
        self.0.tell();
    }
}
