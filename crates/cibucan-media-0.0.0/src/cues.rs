//! Subtitles as what shows. A unit of form [`CUES`](crate::forms::CUES) is the **whole screen** from its `start` on:
//! every line or picture that shows then, or nothing, which clears it. Whoever draws it, or has just arrived at a
//! time, needs the last screen at or before that time and no other.
//!
//! - A unit's `start` and `order` are places in its flow's `time_base` ([`CueDescription`]).
//! - `length` is how long the screen is known to hold, 0 until the next one. Where an end is known, a screen follows
//!   at it (cleared, or with what stays), so reading lengths and reading screens alone agree. That following screen
//!   is given once the input has shown that nothing comes before it; until then the length says it.
//! - Part 0 is a [`CueScreen`] in guatiao's wire encoding: a map, read by [`CueScreen::of`] here and by
//!   `guatiao_wire_decode` from another language. Its keys are the fields' names; an absent key is a value not
//!   known, `lines` and `pictures` are lists, both empty when the screen is cleared.
//!
//! **Text** is plain text and line breaks, with italics as a flag on a span. It is not markup: it may hold `<`, `&`,
//! braces and backslashes as characters, so a consumer that writes HTML or another markup escapes them. It holds no
//! control characters; it may hold any other Unicode, invisible and direction-changing characters included.
//!
//! **Pictures** are PNG images with a palette of up to 256 RGBA colours, each placed on a canvas in its own pixels.
//! A consumer scales the canvas, not the picture, to where the video is shown.

use alloc::string::String;
use alloc::vec::Vec;

use cibucan::Unit;
use cibucan::guatiao::value::wire;
use cibucan::guatiao::{Bytes, FromValue, Map, Schema, ToValue, Value};

use crate::forms::TimeBase;

/// What a track's screens hold ([`CueDescription::content`]).
pub mod content {
    /// Lines of text.
    pub const TEXT: &str = "text";
    /// Pictures on a canvas.
    pub const PICTURES: &str = "pictures";
}

/// The plane pictures are placed on, in its own pixels: often the video's size, not always.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CueCanvas {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// A run of text set one way.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CueSpan {
    /// The characters, with no line break.
    pub text: String,
    /// Whether they are set in italics.
    pub italic: bool,
}

/// One line of text.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CueLine {
    /// Its runs, in reading order.
    #[map(default)]
    pub spans: Vec<CueSpan>,
}

impl CueLine {
    /// The line's characters, however they are set.
    pub fn text(&self) -> String {
        self.spans.iter().map(|span| span.text.as_str()).collect()
    }
}

/// One picture of a screen.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CuePicture {
    /// Its left edge on the canvas.
    pub x: u32,
    /// Its top edge on the canvas.
    pub y: u32,
    /// Its width; `x + width` is within the canvas.
    pub width: u32,
    /// Its height; `y + height` is within the canvas.
    pub height: u32,
    /// Whether it shows also to a viewer who asked for no subtitles (a sign, a line in another language).
    pub forced: bool,
    /// The image: PNG, with a palette and transparency.
    pub png: Bytes,
}

/// What shows from a unit's start on.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CueScreen {
    /// The canvas of `pictures`. Every screen with pictures says it; a track of text has none.
    pub canvas: Option<CueCanvas>,
    /// The lines of text, top to bottom.
    #[map(default)]
    pub lines: Vec<CueLine>,
    /// The pictures, drawn in this order.
    #[map(default)]
    pub pictures: Vec<CuePicture>,
    /// How long after `start`, in the flow's time base, the screen may be taken down when nothing has replaced it:
    /// a guard against a stream that went silent, not the end of what shows. A broadcast's page says one.
    pub time_out: Option<u64>,
}

impl CueScreen {
    /// Whether it shows nothing.
    pub fn is_clear(&self) -> bool {
        self.lines.is_empty() && self.pictures.is_empty()
    }

    /// The lines' characters, a line break between them.
    pub fn text(&self) -> String {
        let lines: Vec<String> = self.lines.iter().map(CueLine::text).collect();
        lines.join("\n")
    }

    /// The bytes of a unit's part 0.
    ///
    /// # Panics
    ///
    /// Never: every field converts.
    pub fn to_bytes(&self) -> Vec<u8> {
        wire::to_bytes_of(self).expect("a screen converts")
    }

    /// The screen a unit holds; `None` when its part 0 is not one.
    pub fn of(unit: &Unit) -> Option<CueScreen> {
        wire::decode_as(unit.bytes(0)?).ok()
    }
}

/// What every screen of a flow is: one subtitle track, read.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CueDescription {
    /// What a unit's `start`, `order` and `length` count, and [`CueScreen::time_out`].
    pub time_base: TimeBase,
    /// The codec the track was coded with, by FFmpeg's name.
    pub codec: String,
    /// What the screens hold: [`content`].
    pub content: String,
    /// The track's place in the container it came from.
    pub track: Option<u32>,
    /// The track's language, as its container says.
    pub language: Option<String>,
    /// The track's title, as its container says.
    pub title: Option<String>,
    /// Whether the container marks the track as forced. Absent: not stated.
    pub forced: Option<bool>,
    /// Whether it is marked as for the hard of hearing.
    pub hearing_impaired: Option<bool>,
    /// Whether it is marked as the one to show when nobody chose.
    pub default: Option<bool>,
}

impl CueDescription {
    /// The description as the map a flow carries. Every screen stands alone
    /// ([`ALONE`](cibucan::model::property::ALONE)), which the map says.
    ///
    /// # Panics
    ///
    /// Never: every field converts.
    pub fn to_map(&self) -> Map {
        let value = self.to_value().expect("a cue flow's description converts");
        let mut map = Map::try_from(value).unwrap_or_default();
        map.set(cibucan::model::property::ALONE, true);
        map
    }

    /// The description a flow carries, read.
    pub fn of(description: &Map) -> Option<CueDescription> {
        CueDescription::from_value(&Value::from(description.clone())).ok()
    }
}
