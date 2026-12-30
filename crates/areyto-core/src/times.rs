//! Times: the spans `during` matches and the timeline's buckets, in UTC.

use areyto_api::guatiao::{Date, Span, Timestamp, ToValue};

use crate::{Error, Result};

/// The units a histogram counts in.
pub mod unit {
    /// Calendar years: `2026`.
    pub const YEAR: &str = "year";
    /// Calendar months: `2026-12`.
    pub const MONTH: &str = "month";
    /// Days: `2026-12-05`.
    pub const DAY: &str = "day";
}

/// One bucket of a histogram.
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Bucket {
    /// The bucket as a date of its unit: `2026`, `2026-12`, `2026-12-05`.
    pub label: String,
    /// How many items have a time in it.
    pub count: u64,
}

/// The first day of the bucket holding the day `at`.
fn first(unit: &str, at: Date) -> Result<Date> {
    let (month, day) = match unit {
        unit::YEAR => (1, 1),
        unit::MONTH => (at.month(), 1),
        unit::DAY => (at.month(), at.day()),
        other => {
            return Err(Error::Invalid(format!(
                "'{other}' is not a unit: year, month or day"
            )));
        }
    };
    Date::try_new(at.year(), month, day).map_err(|e| Error::Invalid(e.to_string()))
}

fn start_of(unit: &str, seconds: i64) -> Result<Date> {
    let at = Timestamp::from_unix(seconds, 0)
        .map_err(|e| Error::Invalid(format!("the time {seconds}: {e}")))?;
    first(unit, at.date_utc())
}

/// The first day of the bucket after the one `start` begins: none after the year 9999.
fn next(unit: &str, start: Date) -> Option<Date> {
    start.checked_add(match unit {
        unit::YEAR => Span::new().years(1),
        unit::MONTH => Span::new().months(1),
        _ => Span::new().days(1),
    })
}

fn label(unit: &str, start: Date) -> String {
    let mut text = start.to_string();
    text.truncate(match unit {
        unit::YEAR => "2026".len(),
        unit::MONTH => "2026-12".len(),
        _ => text.len(),
    });
    text
}

/// Counts items per bucket: `spans` are `(item, start, end)` in Unix seconds, several per item allowed. An item is
/// counted once in every bucket any of its spans touches.
///
/// # Errors
///
/// [`Error::Invalid`] for an unknown unit, or when the buckets would number more than `max_buckets`.
pub fn histogram(
    spans: &[(String, i64, i64)],
    unit: &str,
    max_buckets: u32,
) -> Result<Vec<Bucket>> {
    use alloc::collections::{BTreeMap, BTreeSet};
    start_of(unit, 0)?;
    let mut items: BTreeMap<Date, BTreeSet<&str>> = BTreeMap::new();
    let too_many = || {
        Error::Invalid(format!(
            "more than {max_buckets} buckets of a {unit}: choose a coarser unit"
        ))
    };
    for (item, start, end) in spans {
        let last = start_of(unit, (*end).max(*start))?;
        let mut at = start_of(unit, *start)?;
        loop {
            items.entry(at).or_default().insert(item);
            if items.len() > max_buckets as usize {
                return Err(too_many());
            }
            if at >= last {
                break;
            }
            let Some(after) = next(unit, at) else { break };
            at = after;
        }
    }
    Ok(items
        .into_iter()
        .map(|(start, set)| Bucket {
            label: label(unit, start),
            count: set.len() as u64,
        })
        .collect())
}

/// The span `text` names, as `[from, to)` in Unix seconds: a year, a month or a day, or `FROM..TO` from the start of
/// the first to the end of the second.
///
/// # Errors
///
/// [`Error::Invalid`] for anything else.
pub fn span(text: &str) -> Result<(i64, i64)> {
    let (first, last) = text.split_once("..").unwrap_or((text, text));
    let (from, _) = date(first, text)?;
    let (_, to) = date(last, text)?;
    if to <= from {
        return Err(Error::Invalid(format!("'{text}' ends before it starts")));
    }
    Ok((from, to))
}

/// `[start, end)` of one year, month or day.
fn date(part: &str, whole: &str) -> Result<(i64, i64)> {
    let invalid = || {
        Error::Invalid(format!(
            "'{whole}' is not a date: 2026, 2026-12 or 2026-12-05"
        ))
    };
    let fields: Vec<&str> = part.trim().split('-').collect();
    let number = |field: &str| -> Result<u32> {
        Some(field)
            .filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|f| f.parse().ok())
            .ok_or_else(invalid)
    };
    let (year, month, day, unit) = match fields[..] {
        [year] => (year, "1", "1", unit::YEAR),
        [year, month] => (year, month, "1", unit::MONTH),
        [year, month, day] => (year, month, day, unit::DAY),
        _ => return Err(invalid()),
    };
    let start = Date::try_new(
        i32::try_from(number(year)?).map_err(|_| invalid())?,
        u8::try_from(number(month)?).map_err(|_| invalid())?,
        u8::try_from(number(day)?).map_err(|_| invalid())?,
    )
    .map_err(|_| invalid())?;
    // Nothing is later than the year 9999, so its end is the end of time.
    let end = next(unit, start).map_or(i64::MAX, |d| d.to_timestamp().seconds());
    Ok((start.to_timestamp().seconds(), end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDS_PER_DAY: i64 = 86_400;

    #[test]
    fn spans() {
        let dec = span("2026-12").expect("a month");
        assert_eq!(dec.1 - dec.0, 31 * SECONDS_PER_DAY);
        let leap = span("2024-02").expect("a month");
        assert_eq!(leap.1 - leap.0, 29 * SECONDS_PER_DAY);
        let range = span("2026-12-30..2027-01-01").expect("a range");
        assert_eq!(range.1 - range.0, 3 * SECONDS_PER_DAY);
        for bad in [
            "",
            "26-1x",
            "2026-13",
            "2027..2026",
            "2026-1-1-1",
            "2026-02-29",
            "2026-04-31",
        ] {
            assert!(span(bad).is_err(), "{bad}");
        }
    }
}
