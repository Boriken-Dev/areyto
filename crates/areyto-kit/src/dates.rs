//! Calendar dates written in metadata, as the span of time they name.

use areyto_api::guatiao::{self, Date, Timestamp};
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

fn number(text: &str, digits: usize) -> Option<u32> {
    (text.len() == digits && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// A calendar date from its parts, `month` and `day` absent for a year or a month.
pub fn date(year: i32, month: Option<u32>, day: Option<u32>) -> Option<Span> {
    let one = guatiao::Span::new();
    let (step, precision) = match (month, day) {
        (None, None) => (one.years(1), precision::YEAR),
        (Some(_), None) => (one.months(1), precision::MONTH),
        (Some(_), Some(_)) => (one.days(1), precision::DAY),
        (None, Some(_)) => return None,
    };
    let part = |p: Option<u32>| u8::try_from(p.unwrap_or(1)).ok();
    let first = Date::try_new(year, part(month)?, part(day)?).ok()?;
    // Metadata writes the year 0 for one it does not know.
    (year > 0).then_some(Span {
        start: first.to_timestamp(),
        end: first.checked_add(step)?.to_timestamp(),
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

/// The UTC day `at` falls on, written `YYYY-MM-DD`.
pub fn day(at: Timestamp) -> String {
    at.date_utc().to_string()
}
