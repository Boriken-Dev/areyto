//! Transport streams: where their packets begin, and following one to say what a joiner needs first and where it
//! can be cut.

pub mod sync;
mod tracker;

pub use tracker::{TsTracker, shown_at};
