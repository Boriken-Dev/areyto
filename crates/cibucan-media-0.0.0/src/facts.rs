//! The names of what is known of a rendition and of its tracks: what a host puts in the outlet contract's
//! `Rendition::facts`, `Track::kind` and `Track::facts`, and how they are read.
//!
//! A number is a whole number, a text is not empty, and a fact that is absent or of another type is not stated:
//! nothing here guesses it.

use guatiao::Map;

pub use crate::forms::property::BIT_RATE;
pub use crate::limits::property::{CHANNELS, FRAME_RATE, HEIGHT, SAMPLE_RATE, WIDTH};

/// The peak bits a second, where [`BIT_RATE`] is the average: the most of any stretch of it, as the list it is written
/// into defines peak. A number.
pub const PEAK_BIT_RATE: &str = "peak_bit_rate";
/// The language, as a BCP 47 tag (`en`, `pt-BR`). Text.
pub const LANGUAGE: &str = "language";
/// What a person calls it (`Commentary`). Text.
pub const TITLE: &str = "title";
/// Whether it is the one to take of its kind when nothing says otherwise. A boolean.
pub const DEFAULT: &str = "default";
/// Whether every piece can be read whole from its own beginning, with no picture dropped. A boolean, of a rendition
/// or of its track of pictures. A list claims it only where this says yes.
pub const WHOLE_START: &str = "whole_start";

/// The kinds of a track (`Track::kind`).
pub mod kind {
    pub use crate::formats::medium::{PICTURE, SOUND};

    /// Text shown over the pictures or read by itself: subtitles, captions.
    pub const TEXT: &str = "text";
}

/// The number `name` of `facts`; `None` when it is absent, or not a whole number of 0 or more.
pub fn number(facts: &Map, name: &str) -> Option<u64> {
    facts.get(name).and_then(|value| u64::try_from(value).ok())
}

/// The text `name` of `facts`; `None` when it is absent, empty or no text.
pub fn text<'a>(facts: &'a Map, name: &str) -> Option<&'a str> {
    facts
        .get(name)
        .and_then(|value| <&str>::try_from(value).ok())
        .filter(|text| !text.is_empty())
}

/// Whether `name` of `facts` is said to be so.
pub fn yes(facts: &Map, name: &str) -> bool {
    facts
        .get(name)
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fact_of_another_type_or_none_is_not_read() {
        let mut facts = Map::new();
        facts.set(WIDTH, 640u64);
        facts.set(TITLE, "");
        facts.set(LANGUAGE, "es-PR");
        facts.set(DEFAULT, true);
        assert_eq!(number(&facts, WIDTH), Some(640));
        assert_eq!(number(&facts, HEIGHT), None);
        assert_eq!(number(&facts, LANGUAGE), None);
        assert_eq!(text(&facts, LANGUAGE), Some("es-PR"));
        assert_eq!(text(&facts, TITLE), None);
        assert_eq!(text(&facts, WIDTH), None);
        assert!(yes(&facts, DEFAULT));
        assert!(!yes(&facts, WIDTH));
    }
}
