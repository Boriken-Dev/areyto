//! Selectors: which slice of an item a part is, written as text in its kind's terms ([`names::selector`]).
//!
//! The core reads three kinds itself, parsed and written here: `time`, `units` and `region`. A content type reads
//! its own kinds (`flow`, `filter`) and checks every kind it declares through
//! [`ContentType::check_selector`](crate::ContentType::check_selector).

use guatiao::library::ProviderError;

use crate::error;
use crate::facets::Selector;
use crate::names;

/// A `time` selector's range, in milliseconds from the item's start; no end runs to the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    /// Where it starts.
    pub start_ms: u64,
    /// Where it ends, after its start.
    pub end_ms: Option<u64>,
}

/// A `region` selector's rectangle, as fractions of the picture: inside it, with a width and a height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    /// Its left edge.
    pub x: f64,
    /// Its top edge.
    pub y: f64,
    /// Its width.
    pub w: f64,
    /// Its height.
    pub h: f64,
}

fn number<T: core::str::FromStr>(kind: &str, value: &str, text: &str) -> Result<T, ProviderError> {
    text.trim().parse().map_err(|_| {
        error::bad_value(&format!(
            "'{value}' is not a {kind} selector: '{}' is not a number",
            text.trim()
        ))
    })
}

/// Reads a `time` value, `START_MS-END_MS` or `START_MS-`.
///
/// # Errors
///
/// `bad_value` for anything else, or an end not after its start.
pub fn time(value: &str) -> Result<TimeRange, ProviderError> {
    let (start, end) = value.split_once('-').ok_or_else(|| {
        error::bad_value(&format!(
            "'{value}' is not a time selector: START_MS-END_MS"
        ))
    })?;
    let start_ms = number("time", value, start)?;
    let end_ms = if end.trim().is_empty() {
        None
    } else {
        Some(number::<u64>("time", value, end)?)
    };
    if end_ms.is_some_and(|e| e <= start_ms) {
        return Err(error::bad_value(&format!(
            "'{value}' is not a time selector: its end is not after its start"
        )));
    }
    Ok(TimeRange { start_ms, end_ms })
}

/// Reads a `units` value, `FIRST-LAST`, both included.
///
/// # Errors
///
/// `bad_value` for anything else, or a last before its first.
pub fn units(value: &str) -> Result<(u32, u32), ProviderError> {
    let (first, last) = value.split_once('-').ok_or_else(|| {
        error::bad_value(&format!("'{value}' is not a units selector: FIRST-LAST"))
    })?;
    let (first, last) = (
        number("units", value, first)?,
        number("units", value, last)?,
    );
    if last < first {
        return Err(error::bad_value(&format!(
            "'{value}' is not a units selector: its last unit is before its first"
        )));
    }
    Ok((first, last))
}

/// Reads a `region` value, `X,Y,W,H`.
///
/// # Errors
///
/// `bad_value` for anything else, an empty rectangle, or one reaching outside the picture.
pub fn region(value: &str) -> Result<Region, ProviderError> {
    let parts: Vec<&str> = value.split(',').collect();
    let [x, y, w, h] = parts[..] else {
        return Err(error::bad_value(&format!(
            "'{value}' is not a region selector: X,Y,W,H"
        )));
    };
    let r = Region {
        x: number("region", value, x)?,
        y: number("region", value, y)?,
        w: number("region", value, w)?,
        h: number("region", value, h)?,
    };
    let inside =
        r.x >= 0.0 && r.y >= 0.0 && r.w > 0.0 && r.h > 0.0 && r.x + r.w <= 1.0 && r.y + r.h <= 1.0;
    if !inside {
        return Err(error::bad_value(&format!(
            "'{value}' is not a region selector: not a rectangle inside the picture"
        )));
    }
    Ok(r)
}

impl Selector {
    /// A `time` selector.
    pub fn time(start_ms: u64, end_ms: Option<u64>) -> Selector {
        Selector {
            kind: names::selector::TIME.to_string(),
            value: match end_ms {
                Some(end) => format!("{start_ms}-{end}"),
                None => format!("{start_ms}-"),
            },
        }
    }

    /// A `units` selector.
    pub fn units(first: u32, last: u32) -> Selector {
        Selector {
            kind: names::selector::UNITS.to_string(),
            value: format!("{first}-{last}"),
        }
    }

    /// A `region` selector.
    pub fn region(r: Region) -> Selector {
        Selector {
            kind: names::selector::REGION.to_string(),
            value: format!("{},{},{},{}", r.x, r.y, r.w, r.h),
        }
    }

    /// Where it starts, for ordering parts: a time's start, a range's first unit; `None` for other kinds or a value
    /// that does not read.
    pub fn start(&self) -> Option<u64> {
        match self.kind.as_str() {
            names::selector::TIME => time(&self.value).ok().map(|t| t.start_ms),
            names::selector::UNITS => units(&self.value).ok().map(|(first, _)| u64::from(first)),
            _ => None,
        }
    }
}

/// The one slice that spans all of `slices`: of `time` slices, from the earliest start to the latest end (open when
/// any is); of `units` slices, from the lowest first to the highest last.
///
/// # Errors
///
/// `bad_value` for no slice, slices of different kinds, a kind other than `time` and `units`, or one that does not
/// read.
pub fn union(slices: &[Selector]) -> Result<Selector, ProviderError> {
    let Some(first) = slices.first() else {
        return Err(error::bad_value("no slice to span"));
    };
    if let Some(other) = slices.iter().find(|s| s.kind != first.kind) {
        return Err(error::bad_value(&format!(
            "'{}' and '{}' slices do not span one slice",
            first.kind, other.kind
        )));
    }
    match first.kind.as_str() {
        names::selector::TIME => {
            let ranges = slices
                .iter()
                .map(|s| time(&s.value))
                .collect::<Result<Vec<_>, _>>()?;
            let start = ranges.iter().map(|r| r.start_ms).min().unwrap_or(0);
            let end = ranges
                .iter()
                .map(|r| r.end_ms)
                .try_fold(0, |latest: u64, e| e.map(|e| latest.max(e)));
            Ok(Selector::time(start, end))
        }
        names::selector::UNITS => {
            let ranges = slices
                .iter()
                .map(|s| units(&s.value))
                .collect::<Result<Vec<_>, _>>()?;
            let first = ranges.iter().map(|r| r.0).min().unwrap_or(0);
            let last = ranges.iter().map(|r| r.1).max().unwrap_or(0);
            Ok(Selector::units(first, last))
        }
        other => Err(error::unsupported(&format!(
            "'{other}' slices are not spanned"
        ))),
    }
}

/// A selector of one of the core's kinds read and written again in its plain form (`0010-20` is `10-20`).
///
/// # Errors
///
/// `bad_value` when it does not read; `unsupported` for a kind the core does not read.
pub fn normalise(selector: &Selector) -> Result<Selector, ProviderError> {
    match selector.kind.as_str() {
        names::selector::TIME => {
            let t = time(&selector.value)?;
            Ok(Selector::time(t.start_ms, t.end_ms))
        }
        names::selector::UNITS => {
            let (first, last) = units(&selector.value)?;
            Ok(Selector::units(first, last))
        }
        names::selector::REGION => Ok(Selector::region(region(&selector.value)?)),
        other => Err(error::unsupported(&format!(
            "the core does not read '{other}' selectors"
        ))),
    }
}
