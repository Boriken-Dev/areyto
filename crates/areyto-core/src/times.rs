//! Times: the spans `during` matches and the timeline's buckets, in UTC.

use areyto_api::guatiao::ToValue;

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

const SECONDS_PER_DAY: i64 = 86_400;

/// Days since 1970-01-01 of a civil date (the proleptic Gregorian calendar).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A bucket: its unit and the first day it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Start(i64, u32, u32);

fn start_of(unit: &str, seconds: i64) -> Result<Start> {
    let (y, m, d) = civil_from_days(seconds.div_euclid(SECONDS_PER_DAY));
    match unit {
        unit::YEAR => Ok(Start(y, 1, 1)),
        unit::MONTH => Ok(Start(y, m, 1)),
        unit::DAY => Ok(Start(y, m, d)),
        other => Err(Error::Invalid(format!(
            "'{other}' is not a unit: year, month or day"
        ))),
    }
}

fn next(unit: &str, s: Start) -> Start {
    let Start(y, m, d) = s;
    match unit {
        unit::YEAR => Start(y + 1, 1, 1),
        unit::MONTH if m == 12 => Start(y + 1, 1, 1),
        unit::MONTH => Start(y, m + 1, 1),
        _ => {
            let (y, m, d) = civil_from_days(days_from_civil(y, m, d) + 1);
            Start(y, m, d)
        }
    }
}

fn label(unit: &str, s: Start) -> String {
    match unit {
        unit::YEAR => format!("{:04}", s.0),
        unit::MONTH => format!("{:04}-{:02}", s.0, s.1),
        _ => format!("{:04}-{:02}-{:02}", s.0, s.1, s.2),
    }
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
    let mut items: BTreeMap<Start, BTreeSet<&str>> = BTreeMap::new();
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
            at = next(unit, at);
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
    let number = |i: usize| -> Result<i64> {
        fields
            .get(i)
            .filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|f| f.parse().ok())
            .ok_or_else(invalid)
    };
    let year = number(0)?;
    let (start, unit) = match fields.len() {
        1 => (Start(year, 1, 1), unit::YEAR),
        2 => (
            Start(year, u32::try_from(number(1)?).map_err(|_| invalid())?, 1),
            unit::MONTH,
        ),
        3 => (
            Start(
                year,
                u32::try_from(number(1)?).map_err(|_| invalid())?,
                u32::try_from(number(2)?).map_err(|_| invalid())?,
            ),
            unit::DAY,
        ),
        _ => return Err(invalid()),
    };
    if !(1..=12).contains(&start.1) || !(1..=31).contains(&start.2) {
        return Err(invalid());
    }
    let seconds = |s: Start| days_from_civil(s.0, s.1, s.2) * SECONDS_PER_DAY;
    Ok((seconds(start), seconds(next(unit, start))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_round_trip() {
        for days in [-719_468, -1, 0, 1, 10_957, 20_820, 2_932_896] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    }

    #[test]
    fn spans() {
        let dec = span("2026-12").expect("a month");
        assert_eq!(dec.1 - dec.0, 31 * SECONDS_PER_DAY);
        let leap = span("2024-02").expect("a month");
        assert_eq!(leap.1 - leap.0, 29 * SECONDS_PER_DAY);
        let range = span("2026-12-30..2027-01-01").expect("a range");
        assert_eq!(range.1 - range.0, 3 * SECONDS_PER_DAY);
        for bad in ["", "26-1x", "2026-13", "2027..2026", "2026-1-1-1"] {
            assert!(span(bad).is_err(), "{bad}");
        }
    }
}
