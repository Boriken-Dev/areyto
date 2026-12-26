//! What moves: units, the buffers they name, the pools they come from, and the slots they cross in.
//!
//! A [`Unit`] is a fixed-size record ([`RawUnit`], 256 bytes, four cache lines): up to [`MAX_PARTS`] parts, each a
//! pointer or a handle with its length and stride; where it sits on the flow's axis and the order it is handled by;
//! [`flags`]; a detail laid out as the flow's description names; and the owner it is given back to. An owner may
//! [`share`](Unit::share) a unit: another, read-only, on the same buffers, each given back by itself. It is move-only and given back exactly once, when whoever holds it last drops it, from any thread. Nothing
//! in it is a name, a map or text: what the units of a flow are is said once, in the flow's description.
//!
//! Units cross a slot of the `cibucan_run` kind as one call for a whole batch: the caller's [`Slots`] viewed as
//! bytes, read on the far side as a [`Batch`]. A slot whose owner is null is empty. Taking a unit from a slot
//! empties it, so whoever ends up with it is never in doubt.

#![forbid(unsafe_code)]

pub use crate::raw::{
    Batch, MAX_PARTS, NotABatch, Owner, OwnerTable, Part, Pool, RawUnit, Slots, Unit, counted,
    unit_of_handle, unit_of_vec,
};

/// A unit's flags.
pub mod flags {
    /// One can begin here: what comes after needs nothing before it (a point a decoder can begin at, a record
    /// boundary).
    pub const BEGINS: u32 = 1;
    /// Something is missing before it: units were dropped, or the source skipped.
    pub const GAP: u32 = 1 << 1;
    /// The last unit of its flow.
    pub const LAST: u32 = 1 << 2;
    /// Its memory may be written by whoever holds it.
    pub const WRITABLE: u32 = 1 << 3;
    /// Memory its lender wants filled: put in the room a run fills, written there or given back unwritten for a unit
    /// of the run's own ([`Run`](crate::kinds::Run)).
    pub const LENT: u32 = 1 << 4;
    /// The first unit after its flow's description changed: it and every unit after it are read by the new one.
    pub const CHANGED: u32 = 1 << 5;
}

/// What a unit's parts are.
pub mod buffer {
    /// Memory of this process.
    pub const MEMORY: u8 = 0;
    /// A range of an open file: a part's `ptr` is the system's handle, `offset` and `len` the range.
    pub const FILE: u8 = 1;
    /// A device's surface: a part's `ptr` is the device's object, of the kind the unit's `surface` names.
    pub const SURFACE: u8 = 2;
}

/// What [`Unit::ready`] answers.
pub mod ready {
    /// It may be read now.
    pub const READY: i32 = 1;
    /// Not yet: ask again, or wait on its fence.
    pub const NOT_YET: i32 = 0;
}
