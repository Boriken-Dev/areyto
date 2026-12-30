//! How a client and a node agree on how an item is played, for every kind of item.
//!
//! The client says what it takes ([`PlaybackAsk`]): formats it plays, best liked first, each a MIME type with its
//! codecs (`video/mp4; codecs="avc1.640028,mp4a.40.2"`) or a pattern (`image/*`), each with optional [`Limits`];
//! limits for all of them; whether it wants the original as it is or lets the node choose; which tracks. The node
//! answers what it can give ([`Playback`]): the item as it is, and its [`Choice`]s, best first. The original is always
//! one of them, so a person can ask for it as it is whatever the client said. Nothing here names a content type, a
//! container or a program: a node's converters (`areyto_converter`) are one more source of choices.

use guatiao::{FromValue, Map, Schema, ToValue};

use crate::shape::Track;

/// How a choice is made from the item ([`Choice::how`]).
pub mod how {
    /// The item's own bytes, as they are.
    pub const ORIGINAL: &str = "original";
    /// The item's own content, taken out of its container or put in another, nothing re-encoded: a comic's pages
    /// one by one, a book's sections.
    pub const CONTAINER: &str = "container";
    /// Content re-encoded: a picture fitted to a size, a stream converted.
    pub const CONVERTED: &str = "converted";
}

/// What a client prefers ([`PlaybackAsk::prefer`]).
pub mod prefer {
    /// The original first, whether or not it is taken.
    pub const ORIGINAL: &str = "original";
    /// What the client takes first, the cheapest of them first.
    pub const AUTOMATIC: &str = "automatic";
}

/// How a choice is sought ([`Choice::seek`]).
pub mod seek {
    /// By byte ranges of its one address.
    pub const RANGE: &str = "range";
    /// By time.
    pub const TIME: &str = "time";
    /// By unit: its address names unit 0, and unit `n` is the same address with `/units/n`.
    pub const UNITS: &str = "units";
}

/// The names [`Limits`] takes, as a client writes them.
pub mod limit {
    /// The most pixels across.
    pub const MAX_WIDTH: &str = "max_width";
    /// The most pixels down.
    pub const MAX_HEIGHT: &str = "max_height";
    /// The most pixels on the longer side.
    pub const MAX_EDGE: &str = "max_edge";
    /// The most kilobits a second.
    pub const MAX_RATE_KBPS: &str = "max_rate_kbps";
    /// The most frames a second.
    pub const MAX_FRAME_RATE: &str = "max_frame_rate";
    /// The most sound channels.
    pub const MAX_CHANNELS: &str = "max_channels";
    /// Every name.
    pub const ALL: [&str; 6] = [
        MAX_WIDTH,
        MAX_HEIGHT,
        MAX_EDGE,
        MAX_RATE_KBPS,
        MAX_FRAME_RATE,
        MAX_CHANNELS,
    ];
}

/// Bounds on what is played, by name ([`limit`]); a name not set bounds nothing. On a choice, what it will be.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(deny_unknown_fields)]
pub struct Limits {
    /// The most pixels across.
    pub max_width: Option<u32>,
    /// The most pixels down.
    pub max_height: Option<u32>,
    /// The most pixels on the longer side.
    pub max_edge: Option<u32>,
    /// The most kilobits a second.
    pub max_rate_kbps: Option<u64>,
    /// The most frames a second.
    pub max_frame_rate: Option<f64>,
    /// The most sound channels.
    pub max_channels: Option<u32>,
}

impl Limits {
    /// These limits, each one `over` does not set taken from `under`.
    pub fn over(&self, under: &Limits) -> Limits {
        Limits {
            max_width: self.max_width.or(under.max_width),
            max_height: self.max_height.or(under.max_height),
            max_edge: self.max_edge.or(under.max_edge),
            max_rate_kbps: self.max_rate_kbps.or(under.max_rate_kbps),
            max_frame_rate: self.max_frame_rate.or(under.max_frame_rate),
            max_channels: self.max_channels.or(under.max_channels),
        }
    }

    /// Whether no limit is set.
    pub fn is_empty(&self) -> bool {
        *self == Limits::default()
    }
}

/// One format a client plays.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(deny_unknown_fields)]
pub struct Take {
    /// A MIME type, with its codecs when it has them, or a pattern: `audio/flac`, `image/*`, `text/html`.
    pub format: String,
    /// Bounds for this format, over [`PlaybackAsk::limits`].
    #[map(default)]
    pub limits: Limits,
}

/// Which track of each kind a client wants, by its place among the item's tracks of that kind, from 0. `None`
/// leaves it to the item: its default track, else its first.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(deny_unknown_fields)]
pub struct TrackChoice {
    /// The picture track.
    pub picture: Option<u32>,
    /// The sound track.
    pub sound: Option<u32>,
    /// The text track (subtitles).
    pub text: Option<u32>,
}

/// What a client says it plays. Every field is optional: with nothing said, every choice is answered and none is
/// marked taken.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(default, deny_unknown_fields)]
pub struct PlaybackAsk {
    /// Formats it plays, best liked first.
    pub takes: Vec<Take>,
    /// Bounds for all of them.
    pub limits: Limits,
    /// [`prefer`]; `automatic` when not said.
    pub prefer: Option<String>,
    /// Which tracks.
    pub tracks: TrackChoice,
}

/// The item, as a client choosing how to play it sees it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PlaybackItem {
    /// Its format, with the codecs of the tracks chosen when they are known.
    pub format: Option<String>,
    /// Its structure ([`shape::structure`](crate::shape::structure)).
    pub structure: String,
    /// Its tracks, as its shape holds them.
    #[map(default)]
    pub tracks: Vec<Track>,
    /// How many units it has, for a sequence.
    pub units: Option<u32>,
    /// How long it plays, when known.
    pub duration_ms: Option<u64>,
}

/// One size of a choice that holds several.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Size {
    /// What the node's settings call it; none for the item's own size.
    pub name: Option<String>,
    /// What it will be, by measure name.
    #[map(default)]
    pub limits: Map,
}

/// One way the node can give the item.
#[derive(Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Choice {
    /// [`how`].
    pub how: String,
    /// The format it is in; for units, each unit's.
    pub format: String,
    /// The format of the pieces, when served as a listing.
    pub piece_format: Option<String>,
    /// Whether the client said it plays it, within its limits.
    pub takes: bool,
    /// What differs from the original, in words; empty for the original.
    #[map(default)]
    pub changes: Vec<String>,
    /// What it will be, by measure name. Outputs may supply measures specific to their medium.
    #[map(default)]
    pub limits: Map,
    /// The sizes it holds, which a player moves between by itself as its link allows, the smallest first; empty for
    /// a choice of one size. Its `limits` are the largest's.
    #[map(default)]
    pub sizes: Vec<Size>,
    /// [`seek`].
    pub seek: String,
    /// Where it is, ready to use: the node's public address and [`path`](Choice::path).
    #[schema(sensitive)]
    pub url: String,
    /// Its path on the node, with a ticket in it.
    #[schema(sensitive)]
    pub path: String,
}

impl core::fmt::Debug for Choice {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Choice")
            .field("how", &self.how)
            .field("format", &self.format)
            .field("takes", &self.takes)
            .finish_non_exhaustive()
    }
}

/// What the node answers a [`PlaybackAsk`].
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Playback {
    /// The item.
    pub item: PlaybackItem,
    /// Its choices, best first; the original always among them.
    pub choices: Vec<Choice>,
    /// Why no choice is taken, in words, when the client said what it takes and none is.
    pub why: Option<String>,
}

/// One conversion a node can make.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Conversion {
    /// The input format, or a pattern.
    pub from: String,
    /// The output format.
    pub to: String,
    /// What its output is bounded by.
    #[map(default)]
    pub limits: Limits,
    /// Where it runs: [`names::compute`](crate::names::compute).
    #[map(default)]
    pub devices: Vec<String>,
    /// The node that makes it.
    pub node: String,
}

/// What a node can convert, from the converters it has.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Conversions {
    /// Its conversions.
    pub conversions: Vec<Conversion>,
}
