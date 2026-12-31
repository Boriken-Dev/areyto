//! When a capture's frames are sent again: with its own gaps, a multiple of them, at a fixed rate, or at once.

use core::fmt;
use core::str::FromStr;
use core::time::Duration;
use std::time::Instant;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;

/// A replay's timing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Timing {
    /// The gaps the capture recorded.
    #[default]
    Original,
    /// The recorded gaps divided by this, between 0.001 and 1000: 10 sends ten times faster.
    Multiplier(f64),
    /// This many frames a second, whatever was recorded, between 0.001 and 10 000 000.
    Pps(f64),
    /// Each frame as soon as the one before it is sent.
    Top,
}

fn number(name: &str, value: &str, low: f64, high: f64) -> Result<f64, ProviderError> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| (low..=high).contains(n))
        .ok_or_else(|| {
            error::bad_value(&format!("'{name}={value}': a number from {low} to {high}"))
        })
}

impl Timing {
    /// Reads `original`, `top`, `multiplier=N` or `pps=N`.
    ///
    /// # Errors
    ///
    /// `bad_value` naming what was not understood.
    pub fn parse(text: &str) -> Result<Timing, ProviderError> {
        match text.trim().split_once('=') {
            None if text.trim() == "original" => Ok(Timing::Original),
            None if text.trim() == "top" => Ok(Timing::Top),
            Some(("multiplier", n)) => {
                Ok(Timing::Multiplier(number("multiplier", n, 0.001, 1000.0)?))
            }
            Some(("pps", n)) => Ok(Timing::Pps(number("pps", n, 0.001, 10_000_000.0)?)),
            _ => Err(error::bad_value(&format!(
                "'{text}' is not a timing: original, top, multiplier=N or pps=N"
            ))),
        }
    }
}

impl FromStr for Timing {
    type Err = ProviderError;

    fn from_str(text: &str) -> Result<Timing, ProviderError> {
        Timing::parse(text)
    }
}

impl fmt::Display for Timing {
    /// As [`Timing::parse`] reads it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Timing::Original => f.write_str("original"),
            Timing::Top => f.write_str("top"),
            Timing::Multiplier(n) => write!(f, "multiplier={n}"),
            Timing::Pps(n) => write!(f, "pps={n}"),
        }
    }
}

/// A capture's time as nanoseconds since the Unix epoch; a time before it is 0.
pub fn nanos((seconds, nanos): (i64, u32)) -> u64 {
    u64::try_from(seconds).map_or(0, |s| {
        s.saturating_mul(1_000_000_000)
            .saturating_add(u64::from(nanos))
    })
}

/// When each frame of a replay is due.
#[derive(Debug, Clone)]
pub struct Pacer {
    timing: Timing,
    start: Option<(u64, Instant)>,
    count: u64,
}

impl Pacer {
    /// A pacer for `timing`, before its first frame.
    pub fn new(timing: Timing) -> Pacer {
        Pacer {
            timing,
            start: None,
            count: 0,
        }
    }

    /// When the next frame, recorded at `at` nanoseconds, is due: the first is due `now`, and a
    /// frame recorded before the first is due with it. `None` when it is too far off to wait for.
    pub fn due(&mut self, at: u64, now: Instant) -> Option<Instant> {
        let (first, began) = *self.start.get_or_insert((at, now));
        let n = self.count;
        self.count += 1;
        let gap = Duration::from_nanos(at.saturating_sub(first));
        let after = match self.timing {
            Timing::Original => gap,
            Timing::Multiplier(m) => Duration::try_from_secs_f64(gap.as_secs_f64() / m).ok()?,
            // A frame count as f64 is exact far past any capture's length.
            #[allow(clippy::cast_precision_loss)]
            Timing::Pps(p) => Duration::try_from_secs_f64(n as f64 / p).ok()?,
            Timing::Top => return Some(now),
        };
        began.checked_add(after)
    }
}
