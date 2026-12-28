#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

extern crate alloc;

mod lists;
mod names;
#[cfg(test)]
mod tests;

pub use lists::{listed, master, playlist};
pub use names::HlsOutlet;

/// The name a client is sent to first: the master playlist, or the media playlist of an item's only rendition.
pub const ENTRY: &str = "index.m3u8";
/// The media type of a playlist.
pub const FORMAT: &str = "application/vnd.apple.mpegurl";
/// The other media types a playlist is asked for by.
pub const ALSO: [&str; 2] = ["application/x-mpegURL", "audio/mpegurl"];
/// The media types of the pieces it takes: MPEG transport stream, fragmented MP4, and WebVTT text.
pub const TAKES: [&str; 4] = ["video/mp2t", "video/mp4", "audio/mp4", "text/vtt"];
