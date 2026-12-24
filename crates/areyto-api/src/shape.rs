//! The shape of an item: how it exists in time, how it is made of units, and where it sits in its sets.
//!
//! Every item kind declares a default [`Shape`]; `recognise` and `probe` refine it per item. The core presents and
//! plays any item from its shape alone: which player chrome, which views, which play targets fit, what may be
//! cached or replicated.
//!
//! | temporality | means |
//! | --- | --- |
//! | [`live`](temporality::LIVE) | unbounded and happening now: no end, size unknown |
//! | [`recorded`](temporality::RECORDED) | bounded, with a duration on a clock |
//! | [`static`](temporality::STATIC) | no time of its own |
//!
//! | structure | means | player chrome |
//! | --- | --- | --- |
//! | [`single`](structure::SINGLE) | one thing presented at once | still: zoom, pan |
//! | [`sequence`](structure::SEQUENCE) | ordered units presented one or two at a time | reader |
//! | [`stream`](structure::STREAM) | continuous data on a clock, in tracks | transport, or rows that follow the clock |
//! | [`container`](structure::CONTAINER) | an item made of items, with no bytes of its own | browser |

use guatiao::{FromValue, Map, Schema, Timestamp, ToValue};

use crate::facets::Selector;
use crate::models::{GroupKey, ItemRef, Notice};

/// How an item exists in time.
pub mod temporality {
    /// Unbounded and happening now.
    pub const LIVE: &str = "live";
    /// Bounded, with a duration on a clock.
    pub const RECORDED: &str = "recorded";
    /// No time of its own.
    pub const STATIC: &str = "static";
    /// Every temporality this build presents.
    pub const ALL: [&str; 3] = [LIVE, RECORDED, STATIC];
}

/// How an item is made of units.
pub mod structure {
    /// One thing presented at once.
    pub const SINGLE: &str = "single";
    /// Ordered discrete units.
    pub const SEQUENCE: &str = "sequence";
    /// Continuous data on a clock.
    pub const STREAM: &str = "stream";
    /// Made of items.
    pub const CONTAINER: &str = "container";
    /// Every structure this build presents.
    pub const ALL: [&str; 4] = [SINGLE, SEQUENCE, STREAM, CONTAINER];
}

/// The unit of a sequence.
pub mod unit {
    /// A page.
    pub const PAGE: &str = "page";
    /// A frame.
    pub const FRAME: &str = "frame";
    /// An image of a series.
    pub const IMAGE: &str = "image";
    /// A slide.
    pub const SLIDE: &str = "slide";
    /// A section of reflowable text.
    pub const SECTION: &str = "section";
}

/// Whether a sequence's units have a fixed size.
pub mod layout {
    /// Each unit is drawn as it is: a scanned page.
    pub const FIXED: &str = "fixed";
    /// The text flows to the reader's screen.
    pub const REFLOWABLE: &str = "reflowable";
}

/// The reading direction of a sequence.
pub mod direction {
    /// Left to right.
    pub const LTR: &str = "ltr";
    /// Right to left: manga, Arabic, Hebrew.
    pub const RTL: &str = "rtl";
    /// Top to bottom: webtoons.
    pub const TTB: &str = "ttb";
}

/// Whether a sequence shows two units side by side.
pub mod spreads {
    /// One unit at a time.
    pub const NONE: &str = "none";
    /// Two at a time from the first.
    pub const PAIRS: &str = "pairs";
    /// The cover alone, then two at a time.
    pub const PAIRS_AFTER_COVER: &str = "pairs_after_cover";
}

/// What a stream's track carries.
pub mod track {
    /// Video.
    pub const VIDEO: &str = "video";
    /// Sound.
    pub const AUDIO: &str = "audio";
    /// Subtitles.
    pub const SUBTITLE: &str = "subtitle";
    /// Network packets.
    pub const PACKETS: &str = "packets";
    /// Lines of text: a log.
    pub const LINES: &str = "lines";
    /// Samples of a measurement.
    pub const SAMPLES: &str = "samples";
    /// Discrete events.
    pub const EVENTS: &str = "events";
}

/// Keys of a [`Track`]'s `detail` that more than one extension writes and the core reads.
pub mod detail {
    /// Its language, a BCP 47 tag.
    pub const LANGUAGE: &str = "language";
    /// Its name, as the file gives it.
    pub const NAME: &str = "name";
    /// Whether it is played unless another is chosen.
    pub const DEFAULT: &str = "default";
    /// A picture's width in pixels.
    pub const WIDTH: &str = "width";
    /// A picture's height in pixels.
    pub const HEIGHT: &str = "height";
    /// A picture's frames a second.
    pub const FRAME_RATE: &str = "frame_rate";
    /// Whether a picture is interlaced.
    pub const INTERLACED: &str = "interlaced";
    /// Bits per sample of a picture or a sound.
    pub const BIT_DEPTH: &str = "bit_depth";
    /// Sound channels.
    pub const CHANNELS: &str = "channels";
    /// Sound samples a second.
    pub const SAMPLE_RATE: &str = "sample_rate";
    /// The codec as a `codecs` parameter names it (RFC 6381): `avc1.640028`, `hvc1.2.4.L153.B0`, `mp4a.40.2`,
    /// `ac-3`, `opus`.
    pub const CODECS: &str = "codecs";
    /// The codec's profile, as its specification names it: `High`, `Main 10`, `LC`.
    pub const PROFILE: &str = "profile";
    /// The codec's level, as its specification writes it: `4.0`, `5.1`.
    pub const LEVEL: &str = "level";
    /// Whether subtitles are shown even when no subtitles are chosen: those of a foreign line in a film.
    pub const FORCED: &str = "forced";
    /// Bits a second, when the file says.
    pub const BIT_RATE: &str = "bit_rate";
    /// A picture's high dynamic range, as people name it: `HDR10`, `HLG`, `Dolby Vision`; absent for one that has
    /// none or is not known.
    pub const HDR: &str = "hdr";
}

/// The clock a stream runs on.
pub mod clock {
    /// Its own media time, from zero.
    pub const MEDIA: &str = "media";
    /// The wall clock: the item happened at the times it carries.
    pub const WALL: &str = "wall";
}

/// The shape of an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Shape {
    /// [`temporality`].
    pub temporality: String,
    /// [`structure`].
    pub structure: String,
    /// The detail of a [`sequence`](structure::SEQUENCE).
    pub sequence: Option<SequenceShape>,
    /// The detail of a [`stream`](structure::STREAM).
    pub stream: Option<StreamShape>,
    /// The detail of a [`live`](temporality::LIVE) item.
    pub live: Option<LiveShape>,
    /// Navigation inside the item: the chapters of a book, a film or an audiobook, the bookmarks of a comic.
    #[map(default)]
    pub toc: Vec<TocEntry>,
}

impl Shape {
    /// A shape with this temporality and structure and no detail.
    pub fn new(temporality: &str, structure: &str) -> Shape {
        Shape {
            temporality: temporality.to_string(),
            structure: structure.to_string(),
            ..Shape::default()
        }
    }

    /// The temporality the core presents: the shape's own when this build knows it, else
    /// [`static`](temporality::STATIC), which needs nothing of a clock.
    pub fn presented_temporality(&self) -> &str {
        temporality::ALL
            .into_iter()
            .find(|t| *t == self.temporality)
            .unwrap_or(temporality::STATIC)
    }

    /// The structure the core presents: the shape's own when this build knows it, else
    /// [`single`](structure::SINGLE).
    pub fn presented_structure(&self) -> &str {
        structure::ALL
            .into_iter()
            .find(|s| *s == self.structure)
            .unwrap_or(structure::SINGLE)
    }

    /// The table of contents as chapters, in order: each entry's own slice, else the units from the one it opens to
    /// the one before the next later unit an entry opens (the last to the end of the sequence when its count is
    /// known, else its own unit); a sub-heading in the same unit shares its chapter's range. Empty when there is no table of contents.
    pub fn chapters(&self) -> Vec<Chapter> {
        let count = self.sequence.as_ref().and_then(|s| s.count);
        self.toc
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let selector = entry.selector.clone().unwrap_or_else(|| {
                    let first = entry.unit_index;
                    let later = self.toc[i + 1..]
                        .iter()
                        .find(|next| next.selector.is_none() && next.unit_index > first);
                    let last = match later {
                        Some(next) => next.unit_index - 1,
                        None => count.map_or(first, |c| c.saturating_sub(1)),
                    };
                    Selector::units(first, last.max(first))
                });
                let title = match entry.label.trim() {
                    "" => format!("Chapter {}", i + 1),
                    label => label.to_string(),
                };
                Chapter { title, selector }
            })
            .collect()
    }

    /// What is wrong with this shape, as notices: an empty or unknown temporality or structure (kept as written,
    /// presented as [`presented_temporality`](Shape::presented_temporality) and
    /// [`presented_structure`](Shape::presented_structure) say), a sequence or stream without its detail, live
    /// detail on an item that is not live. Empty for a shape the core presents as written.
    pub fn check(&self) -> Vec<Notice> {
        let mut notices = Vec::new();
        if self.temporality.is_empty() {
            notices.push(Notice::warning(
                "temporality",
                "the shape has no temporality; presented as static",
            ));
        } else if !temporality::ALL.contains(&self.temporality.as_str()) {
            notices.push(Notice::warning(
                "temporality",
                format!(
                    "unknown temporality '{}', presented as static",
                    self.temporality
                ),
            ));
        }
        if self.structure.is_empty() {
            notices.push(Notice::warning(
                "structure",
                "the shape has no structure; presented as single",
            ));
        } else if !structure::ALL.contains(&self.structure.as_str()) {
            notices.push(Notice::warning(
                "structure",
                format!(
                    "unknown structure '{}', presented as single",
                    self.structure
                ),
            ));
        }
        if self.structure == structure::SEQUENCE && self.sequence.is_none() {
            notices.push(Notice::warning(
                "sequence",
                "a sequence with no sequence detail: its unit is unknown",
            ));
        }
        if self.structure == structure::STREAM && self.stream.is_none() {
            notices.push(Notice::warning(
                "stream",
                "a stream with no stream detail: its clock is unknown",
            ));
        }
        if self.live.is_some() && self.temporality != temporality::LIVE {
            notices.push(Notice::warning(
                "live",
                "live detail on an item that is not live is ignored",
            ));
        }
        notices
    }
}

/// The detail of a sequence.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct SequenceShape {
    /// [`unit`](mod@unit).
    pub unit: String,
    /// How many units, when known.
    pub count: Option<u32>,
    /// [`layout`]; `fixed` when not said.
    #[map(default = String::from(layout::FIXED))]
    pub layout: String,
    /// [`direction`]; `ltr` when not said.
    #[map(default = String::from(direction::LTR))]
    pub direction: String,
    /// [`spreads`]; `none` when not said.
    #[map(default = String::from(spreads::NONE))]
    pub spreads: String,
    /// The units that are not ordinary, by index.
    #[map(default)]
    pub units: Vec<UnitFlags>,
    /// The unit to open at, from zero.
    #[map(default)]
    pub start: u32,
}

/// One unit of a sequence that is not ordinary.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct UnitFlags {
    /// Its index, from zero.
    pub index: u32,
    /// One image that is a whole spread.
    #[map(default)]
    pub double: bool,
    /// A cover.
    #[map(default)]
    pub cover: bool,
    /// Blank.
    #[map(default)]
    pub blank: bool,
}

/// The detail of a stream.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct StreamShape {
    /// Its tracks.
    #[map(default)]
    pub tracks: Vec<Track>,
    /// [`clock`].
    pub clock: String,
    /// When a wall-clock stream starts.
    pub start_wall: Option<Timestamp>,
    /// How long it is, when bounded and known.
    pub duration_ms: Option<u64>,
}

/// One track of a stream.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Track {
    /// [`track`].
    pub kind: String,
    /// Its format, when it has its own.
    pub format: Option<String>,
    /// Its codec.
    pub codec: Option<String>,
    /// Anything else the content type knows: a language, a link type, a sample rate.
    #[map(default)]
    pub detail: Map,
}

/// The detail of a live item.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct LiveShape {
    /// How far back it can be sought (timeshift), when at all.
    pub window_ms: Option<u64>,
    /// How far behind real time it runs.
    pub latency_ms: Option<u64>,
}

/// One entry of an item's table of contents: a named span to jump to. A chapter is navigation inside the item, never
/// an item of its own; a person may make a part of a run of them.
///
/// A page-based entry (a book's, a comic's) says the unit it opens in `unit_index` and runs to the next entry's; a
/// timed one (a film's, an audiobook's) carries its slice in `selector`, and `unit_index` is 0.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct TocEntry {
    /// What to show; empty for a chapter that has no title (shown as `Chapter <n>`).
    pub label: String,
    /// The unit it opens, from zero.
    #[map(default)]
    pub unit_index: u32,
    /// The slice of the item it spans, when the entry has its own (a `time` slice); none for an entry that opens a
    /// unit, whose slice [`Shape::chapters`] works out.
    pub selector: Option<Selector>,
}

/// A chapter as an item presents it: its title and the slice of the item it spans.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Chapter {
    /// What to show: the entry's label, or `Chapter <n>` (from 1) when it has none.
    pub title: String,
    /// The slice: a `time` range, or a `units` range for pages.
    pub selector: Selector,
}

/// Where an item sits in a set: volume 3 of a series, episode 2 of a season. An item may sit in several.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Position {
    /// The set.
    pub set: SetRef,
    /// [`names::axis`](crate::names::axis).
    pub axis: String,
    /// Its index as decimal text: `"12.1"`, `"0"`.
    pub index: String,
    /// A label for an index that is not a number: `Annual 1`.
    pub label: Option<String>,
    /// How many there are in the set, when known.
    pub of: Option<u32>,
}

/// The set a [`Position`] is in: an item the catalog has, or a group not yet made a container.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct SetRef {
    /// The set as an item.
    pub item: Option<ItemRef>,
    /// The set as a group.
    pub group: Option<GroupKey>,
}
