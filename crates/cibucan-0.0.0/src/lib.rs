#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(unsafe_code)]
// A unit that does not fit is handed back in `Err`: it is 256 bytes, and boxing it would allocate per unit.
#![allow(clippy::result_large_err)]

extern crate alloc;

pub use guatiao;

pub mod error;
pub mod flow;
pub mod kinds;
pub mod model;
pub mod outlet;
pub mod plan;
#[allow(unsafe_code)]
mod raw;
pub mod receivers;
pub mod run;
pub mod unit;

#[cfg(feature = "testing")]
#[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
pub mod testing;

pub use flow::{Flow, Moved, RunHandle, into_run};
pub use kinds::{Run, Signal, Step, Target, moved, readiness};
pub use model::{
    Ask, Described, Edge, Edges, Input, Limit, Need, Notice, Obeys, Open, Output, Progress,
};
pub use outlet::{Listing, Outlet};
pub use plan::{NoWay, Plan, Request, Source, Stage, Want, plan};
pub use receivers::{FoundEvents, FoundWatch, Receivers, Remote, RemoteEvents};
pub use run::{Chain, Drain, Drops, Ended, Feed, Options, Running, Taker, Waker};
pub use unit::{Batch, Pool, Slots, Unit};

/// The prefix of every kind here, and of every crate of the family: a host scanning a directory keeps the libraries
/// that declare a kind beginning with it. The kinds' own names are in their attributes, in [`kinds`] and
/// [`outlet`] and [`receivers`].
pub const PREFIX: &str = "cibucan";

/// The form of a file's own bytes: units of memory or ranges of a file, in order, on the `byte` axis. Its
/// description's properties are in [`model::bytes`].
pub const BYTES: &str = "bytes";

/// Every kind, for `guatiao::library::kind::kind_document`: the description other languages' kinds are generated
/// from (`include/cibucan.kinds.json`).
pub const KINDS: &[guatiao::library::kind::Describe] = &[
    <dyn Step as guatiao::library::Kind>::describe,
    <dyn Run as guatiao::library::Kind>::describe,
    <dyn Signal as guatiao::library::Kind>::describe,
    <dyn Target as guatiao::library::Kind>::describe,
    <dyn Outlet as guatiao::library::Kind>::describe,
    <dyn Listing as guatiao::library::Kind>::describe,
    <dyn Receivers as guatiao::library::Kind>::describe,
    <dyn Remote as guatiao::library::Kind>::describe,
    <dyn RemoteEvents as guatiao::library::Kind>::describe,
    <dyn FoundEvents as guatiao::library::Kind>::describe,
    <dyn FoundWatch as guatiao::library::Kind>::describe,
];
