//! Limits an output is held to, and the properties of an item they are measured against.
//!
//! A limit is a name and a whole number: an open set, so an engine of another medium can hold an output to a limit
//! of its own. The well-known names are the constants here. A limit nobody knows (not well known, and named by no
//! ability) is refused by its name, never ignored: a client asking for something that would be silently dropped
//! would be served what it cannot take.
//!
//! Each well-known limit is a ceiling on one [`property`] of what is made (`max_width` on `width`), and applies to
//! one medium: a limit on a picture does not touch an item that has none.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};

use guatiao::{FromValue, Schema, ToValue};

use crate::formats::medium;

/// The widest picture, in pixels.
pub const MAX_WIDTH: &str = "max_width";
/// The tallest picture, in pixels.
pub const MAX_HEIGHT: &str = "max_height";
/// The longest edge of a picture, either way, in pixels.
pub const MAX_EDGE: &str = "max_edge";
/// The highest rate of the whole output, in kilobits per second.
pub const MAX_RATE_KBPS: &str = "max_rate_kbps";
/// The most pictures a second, in thousandths: `29970` is 29.97.
pub const MAX_FRAME_RATE: &str = "max_frame_rate";
/// The most channels of sound.
pub const MAX_CHANNELS: &str = "max_channels";
/// The highest sample rate of sound, in hertz.
pub const MAX_SAMPLE_RATE: &str = "max_sample_rate";
/// How good the output is to be, from 1 to 100: an encoder's own scale mapped onto it. The original is 100.
pub const QUALITY: &str = "quality";

/// Every well-known limit.
pub const WELL_KNOWN: [&str; 8] = [
    MAX_WIDTH,
    MAX_HEIGHT,
    MAX_EDGE,
    MAX_RATE_KBPS,
    MAX_FRAME_RATE,
    MAX_CHANNELS,
    MAX_SAMPLE_RATE,
    QUALITY,
];

/// The properties of an item a limit is measured against, by name. Each is a whole number.
pub mod property {
    /// Picture width in pixels.
    pub const WIDTH: &str = "width";
    /// Picture height in pixels.
    pub const HEIGHT: &str = "height";
    /// The whole item's rate, in kilobits per second.
    pub const RATE_KBPS: &str = "rate_kbps";
    /// Pictures a second, in thousandths.
    pub const FRAME_RATE: &str = "frame_rate";
    /// Channels of sound.
    pub const CHANNELS: &str = "channels";
    /// Samples a second of sound, in hertz.
    pub const SAMPLE_RATE: &str = "sample_rate";
    /// 1 when the picture is interlaced, 0 when it is progressive.
    pub const INTERLACED: &str = "interlaced";
    /// How long the item lasts, in milliseconds.
    pub const DURATION_MS: &str = "duration_ms";
    /// How good the item is, from 1 to 100; an original is 100.
    pub const QUALITY: &str = "quality";
}

/// What a well-known limit measures, and the medium it applies to (`None`: whatever the item has).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measure {
    /// The properties it is a ceiling on: two for `max_edge`, the larger of which counts.
    pub properties: &'static [&'static str],
    /// `picture`, `sound`, or `None` for the item as a whole.
    pub medium: Option<&'static str>,
}

/// What the well-known limit `name` measures; `None` for a name that is not well known.
pub fn measure(name: &str) -> Option<Measure> {
    let (properties, medium): (&'static [&'static str], Option<&'static str>) = match name {
        MAX_WIDTH => (&[property::WIDTH], Some(medium::PICTURE)),
        MAX_HEIGHT => (&[property::HEIGHT], Some(medium::PICTURE)),
        MAX_EDGE => (&[property::WIDTH, property::HEIGHT], Some(medium::PICTURE)),
        MAX_FRAME_RATE => (&[property::FRAME_RATE], Some(medium::PICTURE)),
        MAX_CHANNELS => (&[property::CHANNELS], Some(medium::SOUND)),
        MAX_SAMPLE_RATE => (&[property::SAMPLE_RATE], Some(medium::SOUND)),
        MAX_RATE_KBPS => (&[property::RATE_KBPS], None),
        QUALITY => (&[property::QUALITY], None),
        _ => return None,
    };
    Some(Measure { properties, medium })
}

/// Named whole numbers: the limits an output is held to, or the properties of an item. Kept sorted by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(transparent)]
pub struct Limits(pub BTreeMap<String, u64>);

impl Limits {
    /// None.
    pub fn new() -> Limits {
        Limits::default()
    }

    /// The value of `name`.
    pub fn get(&self, name: &str) -> Option<u64> {
        self.0.get(name).copied()
    }

    /// Sets `name` to `value`.
    pub fn set(&mut self, name: &str, value: u64) {
        self.0.insert(name.to_string(), value);
    }

    /// The same, by value: `Limits::new().with(MAX_HEIGHT, 720)`.
    #[must_use]
    pub fn with(mut self, name: &str, value: u64) -> Limits {
        self.set(name, value);
        self
    }

    /// Takes `name` out.
    pub fn remove(&mut self, name: &str) -> Option<u64> {
        self.0.remove(name)
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each name and value, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u64)> {
        self.0.iter().map(|(name, value)| (name.as_str(), *value))
    }

    /// The names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Both sets together, the lower value where both name a limit: what holds an output to each.
    #[must_use]
    pub fn tightest(&self, other: &Limits) -> Limits {
        let mut both = self.clone();
        for (name, value) in other.iter() {
            let kept = both.get(name).map_or(value, |have| have.min(value));
            both.set(name, kept);
        }
        both
    }
}

impl FromIterator<(String, u64)> for Limits {
    fn from_iter<I: IntoIterator<Item = (String, u64)>>(items: I) -> Limits {
        Limits(items.into_iter().collect())
    }
}

/// Which part of an item is wanted, on the item's own axis.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Range {
    /// The axis: [`axis`].
    pub axis: String,
    /// Where it begins, in the axis's unit.
    pub start: u64,
    /// Where it ends, not included; to the end when absent.
    pub end: Option<u64>,
}

/// The axes a [`Range`] is on.
pub mod axis {
    /// Time on the item's own clock, in milliseconds.
    pub const TIME: &str = "time";
    /// Whole units of the item, counted from 0: pages, pictures of a sequence, records.
    pub const UNITS: &str = "units";
    /// Bytes of the output.
    pub const BYTES: &str = "bytes";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tightest_of_two_sets_keeps_every_name_at_its_lower_value() {
        let asked = Limits::new()
            .with(MAX_HEIGHT, 720)
            .with(MAX_RATE_KBPS, 4000);
        let client = Limits::new().with(MAX_HEIGHT, 1080).with(MAX_CHANNELS, 2);
        let both = asked.tightest(&client);
        assert_eq!(both.get(MAX_HEIGHT), Some(720));
        assert_eq!(both.get(MAX_RATE_KBPS), Some(4000));
        assert_eq!(both.get(MAX_CHANNELS), Some(2));
    }

    #[test]
    fn every_well_known_limit_says_what_it_measures() {
        for name in WELL_KNOWN {
            assert!(measure(name).is_some(), "{name}");
        }
        assert_eq!(measure("max_pages"), None);
        assert_eq!(
            measure(MAX_CHANNELS).map(|m| m.medium),
            Some(Some(medium::SOUND))
        );
    }
}
