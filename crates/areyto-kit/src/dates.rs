//! Calendar dates written in metadata, as the span of time they name.

use areyto_api::guatiao::Timestamp;
use areyto_api::names::precision;

/// The span a written date covers, and how precise it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Its first second, UTC.
    pub start: Timestamp,
    /// The first second after it.
    pub end: Timestamp,
    /// [`names::precision`](areyto_api::names::precision): `year`, `month`, `day` or `second`.
    pub precision: &'static str,
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn number(text: &str, digits: usize) -> Option<u32> {
    (text.len() == digits && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn at(days: i64, seconds: i64) -> Option<Timestamp> {
    Timestamp::from_unix(days.checked_mul(86_400)?.checked_add(seconds)?, 0).ok()
}

/// A calendar date from its parts, `month` and `day` absent for a year or a month.
pub fn date(year: i32, month: Option<u32>, day: Option<u32>) -> Option<Span> {
    let year = i64::from(year);
    if !(1..=9999).contains(&year) {
        return None;
    }
    let (first, after, precision) = match (month, day) {
        (None, None) => (
            days_from_civil(year, 1, 1),
            days_from_civil(year + 1, 1, 1),
            precision::YEAR,
        ),
        (Some(m @ 1..=12), None) => {
            let next = if m == 12 {
                (year + 1, 1)
            } else {
                (year, m + 1)
            };
            (
                days_from_civil(year, m, 1),
                days_from_civil(next.0, next.1, 1),
                precision::MONTH,
            )
        }
        (Some(m @ 1..=12), Some(d)) if (1..=days_in_month(year, m)).contains(&d) => {
            let first = days_from_civil(year, m, d);
            (first, first + 1, precision::DAY)
        }
        _ => return None,
    };
    Some(Span {
        start: at(first, 0)?,
        end: at(after, 0)?,
        precision,
    })
}

/// A date written `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, optionally followed by `T` or a space and
/// `HH:MM[:SS]` (read as UTC; a zone or fraction after the seconds is ignored). `:` also separates
/// the date's parts, as EXIF writes them.
pub fn parse(text: &str) -> Option<Span> {
    let text = text.trim();
    let (day, clock) = match text.find(['T', ' ']) {
        Some(i) => (&text[..i], Some(text[i + 1..].trim())),
        None => (text, None),
    };
    let mut parts = day.split(['-', ':']);
    let year = i32::try_from(number(parts.next()?, 4)?).ok()?;
    let month = parts
        .next()
        .map(|m| number(m, 2))
        .map_or(Some(None), |m| m.map(Some))?;
    let date_day = parts
        .next()
        .map(|d| number(d, 2))
        .map_or(Some(None), |d| d.map(Some))?;
    if parts.next().is_some() {
        return None;
    }
    let span = date(year, month, date_day)?;
    let Some(clock) = clock.filter(|c| !c.is_empty()) else {
        return Some(span);
    };
    if span.precision != precision::DAY {
        return None;
    }
    let clock = clock
        .get(..8)
        .filter(|c| c.as_bytes().get(5) == Some(&b':'))
        .unwrap_or(clock.get(..5)?);
    let mut fields = clock.split(':');
    let hour = number(fields.next()?, 2).filter(|h| *h < 24)?;
    let minute = number(fields.next()?, 2).filter(|m| *m < 60)?;
    let second = fields
        .next()
        .map_or(Some(0), |s| number(s, 2).filter(|s| *s < 61))?;
    let offset = i64::from(hour * 3600 + minute * 60 + second);
    let start = Timestamp::from_unix(span.start.seconds().checked_add(offset)?, 0).ok()?;
    let end = Timestamp::from_unix(start.seconds().checked_add(1)?, 0).ok()?;
    Some(Span {
        start,
        end,
        precision: precision::SECOND,
    })
}

/// The date of days since 1970-01-01, proleptic Gregorian.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The UTC day `at` falls on, written `YYYY-MM-DD`.
pub fn day(at: Timestamp) -> String {
    let (year, month, day) = civil_from_days(at.seconds().div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}
