#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bytes;
pub mod fallback;
mod feed;
pub mod fmp4;
pub mod mp4;
pub mod mpegts;
mod piped;
mod process;
mod reader;
mod said;
pub mod segment;
pub mod slice;
mod told;
pub mod track;
mod within;

pub use bytes::ByteStep;
pub use fallback::Fallback;
pub use piped::PipedSession;
pub use process::{ProcessSession, beside, places_beside};
pub use reader::{Quiet, ReaderSession};
pub use said::each_line;
pub use segment::{Cutter, Segment};
pub use slice::Slice;
pub use track::{Cut, Tracked, Tracker};
pub use within::output_within;
