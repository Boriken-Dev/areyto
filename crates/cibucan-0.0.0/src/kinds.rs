//! The kinds: a step any engine implements, the run it hands back, and the signal a run wakes its caller with.
//!
//! The kinds' names are here and in [`outlet`](crate::outlet), and nowhere else: renaming the family is these
//! attributes and [`crate::PREFIX`]. Every
//! slot is synchronous and none waits: a run is asked, answers what holds now, and calls its [`Signal`] when
//! something changed, so its caller sleeps on its own primitive and never on a timer.

#![forbid(unsafe_code)]

use alloc::vec::Vec;

use guatiao::library::{Object, ProviderError};
use guatiao::{Map, Value};

use crate::model::{Ask, Edges, Limit, Notice, Open, Progress};

/// What [`Run::poll`] answers: a bit for each state that holds now.
pub mod readiness {
    /// Some output has units to pull, or has ended, or changed.
    pub const OUTPUT: u32 = 1;
    /// Some input would take units.
    pub const ROOM: u32 = 1 << 1;
    /// Every output has ended and been pulled to its end.
    pub const ENDED: u32 = 1 << 2;
    /// An output's description changed, or an output was added: ask the run's `describe` and `outputs`.
    pub const CHANGED: u32 = 1 << 3;
    /// It asks something of what feeds it: take its requests with [`Run::asking`](super::Run::asking).
    pub const ASKS: u32 = 1 << 4;
}

/// What [`Run::pull`] and [`Run::offer`] answer: the count of units moved in the low 32 bits, these in the high.
pub mod moved {
    /// The output has ended: nothing more will come from it.
    pub const ENDED: u64 = 1 << 32;
    /// The output's description changed before the units given: ask [`Run::describe`](super::Run::describe).
    pub const CHANGED: u64 = 1 << 33;
    /// The input takes nothing more now.
    pub const FULL: u64 = 1 << 34;
    /// It asks something of what feeds it: take its requests with [`Run::asking`](super::Run::asking).
    pub const ASKS: u64 = 1 << 35;

    /// The count of units of an answer.
    pub const fn count(answer: u64) -> u32 {
        (answer & 0xFFFF_FFFF) as u32
    }
}

/// An engine's step: what it can do, and a run of it.
#[guatiao::kind(name = "cibucan_converter")]
pub trait Step: Send + Sync {
    /// What it can do on this machine now: a step whose program, library or device is missing answers no edge and
    /// says why, or says so in each edge's [`needs`](crate::model::Edge::needs), rather than failing.
    fn edges(&self) -> Result<Edges, ProviderError>;

    /// Starts a run of `open`'s edges. Units come in by [`Run::offer`] and go out by [`Run::pull`]; `signal` is
    /// called whenever either may move again. It takes no credentials and opens no network: what it reads comes in
    /// as units.
    ///
    /// Unsupported when it cannot run this; bad value for a limit it cannot hold (by its property); busy when it
    /// could but has no room now.
    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError>;

    /// Starts a run as [`open`](Step::open) does, on something of the application's, held by reference for the run
    /// and let go when the run is dropped: a surface its units are shown on
    /// ([`Unit::present`](crate::unit::Unit::present)), or the device its surfaces are to be made on, so that the
    /// application reads them with no copy between devices. Which, the target's kind says. A step that takes none, or
    /// none of that kind, answers unsupported, which is the default.
    fn open_to(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
        target: Object<dyn Target>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        let _ = (open, signal, target);
        Err(crate::error::unsupported("this step takes no target"))
    }

    /// What it uses that is somebody else's, for a host to show.
    fn notices(&self) -> Result<Vec<Notice>, ProviderError> {
        Ok(Vec::new())
    }

    /// The schema of its options; null when it takes none.
    fn options(&self) -> Result<Value, ProviderError> {
        Ok(Value::null())
    }
}

/// A run of a step: pulled for output and offered input, bounded by its reader.
///
/// The caller owns it and drives it from one thread at a time. Dropping it ends the run and gives back every unit
/// it holds. A unit slot is the bytes of an array of [`RawUnit`](crate::unit::RawUnit)s, empty slots null: in
/// `offer` the run takes units from the front, emptying each slot it takes; in `pull` it fills empty slots, and
/// slots lent to it (flag [`LENT`](crate::unit::flags::LENT)). Every filled slot holds a unit whose owner gives it
/// back once; that is what each side promises the other.
///
/// **A lent slot** holds memory the caller wants written: a part for each part of the units the flow gives, each
/// with its room in `capacity` and, for rows, the bytes from one to the next in `stride`, as the caller chose them.
/// A run whose unit fits so (as many parts, each within its room at that stride) may write it there, set each `len`,
/// the place and the flags, and clear `LENT`. Any other run, one that never writes into lent memory too, gives the
/// lent unit back and puts its own in the slot: a caller tells by where the parts point, and is never stopped by it.
///
/// **Hazard.** `offer` and `pull` are safe to call, yet the bytes they carry are followed as units: a caller that
/// writes bytes it did not get from [`Slots`](crate::unit::Slots) forges units, and the run then frees or reads
/// what they point at. From Rust, drive a run through [`RunHandle`](crate::flow::RunHandle), which only ever passes
/// slots of real units; call these slots yourself only with bytes of an array of
/// [`RawUnit`](crate::unit::RawUnit)s whose filled slots you own. The slot is bytes because the plugin interface
/// carries no typed slice of records.
#[guatiao::kind(object, name = "cibucan_run")]
pub trait Run: Send {
    /// What holds now: [`readiness`]. Never waits.
    fn poll(&mut self) -> Result<u32, ProviderError>;

    /// Offers the units in `units` to input `input`: it takes them from the front, as many as it has room for, and
    /// answers how many with [`moved`] bits.
    fn offer(&mut self, input: u32, units: &mut [u8]) -> Result<u64, ProviderError>;

    /// Fills `units` from output `output`, as many as it has, and answers how many with [`moved`] bits.
    fn pull(&mut self, output: u32, units: &mut [u8]) -> Result<u64, ProviderError>;

    /// No more input on `input`.
    fn end(&mut self, input: u32) -> Result<(), ProviderError>;

    /// How many outputs there are now; grows while it runs for an edge whose output repeats.
    fn outputs(&mut self) -> Result<u32, ProviderError>;

    /// Output `output`'s description now: given once when it opens, and again when it changes.
    fn describe(&mut self, output: u32) -> Result<Map, ProviderError>;

    /// How far it is.
    fn progress(&mut self) -> Result<Progress, ProviderError>;

    /// Ends it now: what it holds is given back, nothing more moves.
    fn cancel(&mut self) -> Result<(), ProviderError>;

    /// Input `input`'s description is now `description`: it holds for every unit offered after this call and for
    /// none offered before. Given when it changes, and before the first unit when the run was opened with less
    /// than the flow turned out to say. A run that cannot go on with it answers unsupported, and its runner ends
    /// the chain naming it, so a host can plan anew. The default answers unsupported.
    fn described(&mut self, input: u32, description: &Map) -> Result<(), ProviderError> {
        let _ = (input, description);
        Err(crate::error::unsupported(
            "this run takes no change of its input",
        ))
    }

    /// Holds output `output` to `limit` from now on, while it runs: only a property its edge's output
    /// [obeys](crate::model::Obeys::changes) as one that may change. Unsupported otherwise, which is the default;
    /// bad value for a limit it obeys and cannot hold.
    fn hold(&mut self, output: u32, limit: Limit) -> Result<(), ProviderError> {
        let _ = (output, limit);
        Err(crate::error::unsupported(
            "this run takes no limit while it runs",
        ))
    }

    /// A request about output `output`, by an open name its form's owner declares, with what it needs (null when
    /// nothing). Unsupported for a name it does not know, which is the default: a runner then hands a request that
    /// came from a later step on to what feeds this one.
    fn ask(&mut self, output: u32, name: &str, value: &Value) -> Result<(), ProviderError> {
        let _ = (output, name, value);
        Err(crate::error::unsupported("this run knows no request"))
    }

    /// What it asks of what feeds it, each given once: said by [`readiness::ASKS`] and [`moved::ASKS`], and by its
    /// signal. Empty by default.
    fn asking(&mut self) -> Result<Vec<Ask>, ProviderError> {
        Ok(Vec::new())
    }
}

/// A surface of the application's that a run shows units on ([`Step::open_to`]): a window, a view, a texture it
/// draws. Held by reference; dropping the last holder lets the application's own go. A system may take it away while
/// it is held: [`Unit::present`](crate::unit::Unit::present) then hands its unit back, and the run goes on.
#[guatiao::kind(object, name = "cibucan_target")]
pub trait Target: Send + Sync {
    /// Its kind, an open name the surface kind's owner declares beside the units it shows.
    fn kind(&self) -> String;

    /// The system's own handle of it, as the kind says (a pointer, a number).
    fn handle(&self) -> u64;
}

/// What a run calls when it may move again. May be called from any thread, as often as it likes; never waits.
#[guatiao::kind(object, name = "cibucan_signal")]
pub trait Signal: Send + Sync {
    /// Something may have changed.
    fn wake(&self);
}
