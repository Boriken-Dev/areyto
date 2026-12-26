//! Fragmented MP4 streams: followed fragment by fragment, with the opening boxes a joiner needs first.

mod tracker;

pub use tracker::{Fragment, Mp4Tracker, starts_mp4};
