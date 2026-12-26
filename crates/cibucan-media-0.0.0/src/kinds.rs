//! Byte sessions: the contract an engine of pictures and sound implements, and the session it hands back.
//!
//! The session's kind name is in its attribute.
//! Every slot is synchronous; a host calls them from a thread of its own, never from an async worker. Only
//! [`Session::poll`] may block, and never longer than the timeout it is given.

use alloc::vec::Vec;

use guatiao::library::Object;
use guatiao::library::ProviderError;

use crate::models::{Abilities, Notice, SessionInfo, Spec};

/// What [`Session::poll`] answers: a bit for each state that holds now.
pub mod readiness {
    /// [`read`](super::Session::read) would copy at least one byte.
    pub const READABLE: u32 = 1;
    /// [`write`](super::Session::write) would take at least one byte.
    pub const WRITABLE: u32 = 2;
    /// Nothing more will ever become readable. Bytes already waiting are still delivered: a session is finished when
    /// it is `ENDED` and not `READABLE`.
    pub const ENDED: u32 = 4;
    /// The session wants its input again, from where [`SessionInfo::again`](crate::SessionInfo::again) says: what
    /// ran it failed part of the way, and it goes on elsewhere from there. Until
    /// [`again`](super::Session::again) is called, `write` takes nothing. Only a session whose spec said the host can
    /// ([`StreamSpec::input_again`](crate::StreamSpec::input_again)) asks.
    pub const AGAIN: u32 = 8;
}

/// An engine that converts bytes of one format into bytes of another in a session: what an engine of pictures and
/// sound implements before it passes packets and frames. A plain trait: an engine offers it to hosts as a step of
/// the core's kind, through the kit's adapter.
pub trait ByteConverter: Send + Sync {
    /// What it needs before it runs, for every conversion: a program it starts, a library. Nothing by default.
    fn needs(&self) -> Vec<cibucan::Need> {
        Vec::new()
    }

    /// What it can do on this machine now: an engine whose program or libraries are missing answers no ability and
    /// says why, rather than failing.
    fn abilities(&self) -> Result<Abilities, ProviderError>;

    /// Starts one conversion. Unsupported when it cannot make this one; bad value for a limit it does not know (by
    /// its name); busy when it could but has no capacity left.
    fn open(&self, spec: Spec) -> Result<Object<dyn Session>, ProviderError>;

    /// What it uses that is somebody else's, for a host to show. Empty from an engine that states nothing.
    fn notices(&self) -> Result<Vec<Notice>, ProviderError> {
        Ok(Vec::new())
    }
}

/// One conversion: bytes in, bytes out.
///
/// The caller owns it and drives it from one thread at a time. Dropping it ends the conversion and releases what it
/// holds (a process, a device), whether or not [`close`](Session::close) was called. Output that nobody reads stops
/// the conversion: it is bounded by its reader, never buffered whole.
#[guatiao::kind(object, name = "cibucan_media_session")]
pub trait Session: Send {
    /// Waits up to `timeout_ms` for one of the states in `interest` ([`readiness`]) to hold, and answers every one that
    /// holds then. `ENDED` and `AGAIN` end the wait whether or not they were asked for. Zero when the time passed
    /// with nothing.
    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError>;

    /// Copies up to `dst.len()` bytes of output into `dst` and answers how many. Zero is "nothing now", never the end:
    /// `poll` says that.
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError>;

    /// Offers `src` as input and answers how many bytes were taken, which may be none: the conversion is behind.
    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError>;

    /// No more input: what is converted of it is still read until `poll` says `ENDED`.
    fn end_input(&mut self) -> Result<(), ProviderError>;

    /// What comes out, and what it runs on.
    fn info(&mut self) -> Result<SessionInfo, ProviderError>;

    /// Ends the conversion now: nothing more is read or written.
    fn close(&mut self) -> Result<(), ProviderError>;

    /// Gives the session `signal`, to wake whenever what [`poll`](Session::poll) answers may have changed: output
    /// came, room for input was made, the conversion ended or failed. Answers whether it will; its caller then polls
    /// with no timeout and waits on its own until woken. A session that answers `false` is polled with a timeout.
    fn signal(
        &mut self,
        signal: Object<dyn cibucan::kinds::Signal>,
    ) -> Result<bool, ProviderError> {
        let _ = signal;
        Ok(false)
    }

    /// Answers [`readiness::AGAIN`]: what is written from now on is the item again, beginning at `begins_at` on the
    /// axis [`SessionInfo::again`](crate::SessionInfo::again) names, which is at or before where it asked. Output goes
    /// on from where it was. Unsupported from a session that never asks.
    fn again(&mut self, begins_at: u64) -> Result<(), ProviderError> {
        let _ = begins_at;
        Err(crate::error::unsupported(
            "this session never asks for its input again",
        ))
    }
}
