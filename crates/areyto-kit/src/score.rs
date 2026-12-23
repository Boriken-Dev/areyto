//! How sure a search hit is the item, 0 to 100.
//!
//! Jellyfin's TMDb provider scores a hit by its title (an exact match of the title or the original title, after
//! cleaning, over a match of the first words) and then by its year (within one year either way), and takes the best,
//! or TMDb's first hit when none scores. The same signals are kept here, with two changes, because a hit is linked
//! without a person only at or above the library's `auto_accept` (80 by default): a hit is never taken for want of a
//! better one, and two hits as good as each other are both left for a person.
//!
//! | what | points |
//! | --- | --- |
//! | the title or the original title, cleaned, is the name | 70 |
//! | the name is the first words of the title or the original title | 35 |
//! | both years known, the same | +20 |
//! | both years known, one apart | +15 |
//! | both years known, further apart | -20 |
//! | the year of the item unknown, and no other hit has the name exactly | +10 |
//! | another hit scores the same | at most 60 |
//!
//! A service that lists its best answer first, or finds a title by names it does not answer, is read further by
//! [`first_of_equals`] and [`known_otherwise`].

use alloc::collections::BTreeSet;

/// A hit of a search, as scored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hit {
    /// Its title.
    pub title: String,
    /// Its title in its original language.
    pub original: Option<String>,
    /// Its year.
    pub year: Option<i32>,
}

/// An exact title.
pub const EXACT: i32 = 70;
/// The name is the title's first words.
pub const PREFIX: i32 = 35;
/// The years are the same.
pub const YEAR: i32 = 20;
/// The years are one apart: a title is often filed in the next, but one filed in its own year is likelier it.
pub const NEAR: i32 = 15;
/// The only hit of the name, when the item's year is unknown.
pub const ONLY: i32 = 10;
/// The most two equal hits score.
pub const TIED: i32 = 60;
/// What [`first_of_equals`] and [`known_otherwise`] make the hit they take.
pub const FIRST: u8 = 80;

/// A title as compared: every run of characters that are neither letters nor digits one space, trimmed, lowercase.
pub fn clean(title: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in title.chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    out
}

fn title_points(name: &str, title: &str) -> i32 {
    let title = clean(title);
    if name.is_empty() || title.is_empty() {
        0
    } else if title == name {
        EXACT
    } else if title.starts_with(name) && title[name.len()..].starts_with(' ') {
        PREFIX
    } else {
        0
    }
}

/// The points of the title alone: the better of the title and the original title.
fn titled(name: &str, hit: &Hit) -> i32 {
    title_points(name, &hit.title).max(hit.original.as_deref().map_or(0, |o| title_points(name, o)))
}

/// How sure each of `hits` is the item named `name` of `year`, in their order.
pub fn confidences(name: &str, year: Option<i32>, hits: &[Hit]) -> Vec<u8> {
    let name = clean(name);
    let exact = hits.iter().filter(|h| titled(&name, h) == EXACT).count();
    let scores: Vec<i32> = hits
        .iter()
        .map(|hit| {
            let mut score = titled(&name, hit);
            if score == 0 {
                return 0;
            }
            match (year, hit.year) {
                (Some(a), Some(b)) if a == b => score += YEAR,
                (Some(a), Some(b)) if (a - b).abs() == 1 => score += NEAR,
                (Some(_), Some(_)) => score -= YEAR,
                (None, _) if score == EXACT && exact == 1 => score += ONLY,
                _ => {}
            }
            score
        })
        .collect();
    scores
        .iter()
        .map(|&score| {
            let ties = scores.iter().filter(|&&s| s == score).count();
            let score = if ties > 1 { score.min(TIED) } else { score };
            u8::try_from(score.clamp(0, 100)).unwrap_or(0)
        })
        .collect()
}

/// Of several hits with exactly this name and this year, makes the first [`FIRST`]: for a service that lists the best
/// known first, where the others are films few have. Nothing changes without a year, which is what tells most apart.
pub fn first_of_equals(name: &str, year: Option<i32>, hits: &[Hit], confidences: &mut [u8]) {
    if year.is_none() {
        return;
    }
    let name = clean(name);
    let first = hits
        .iter()
        .position(|h| h.year == year && titled(&name, h) == EXACT);
    if let Some(confidence) = first.and_then(|n| confidences.get_mut(n))
        && i32::from(*confidence) == TIED
    {
        *confidence = FIRST;
    }
}

/// Whether two cleaned titles are one film's under two names: every word of the shorter is in the longer, or they
/// share two thirds of the longer's words.
fn alike(a: &str, b: &str) -> bool {
    let a: BTreeSet<&str> = a.split(' ').filter(|w| !w.is_empty()).collect();
    let b: BTreeSet<&str> = b.split(' ').filter(|w| !w.is_empty()).collect();
    let shared = a.intersection(&b).count();
    let (shorter, longer) = (a.len().min(b.len()), a.len().max(b.len()));
    shorter > 0 && (shared == shorter || shared * 3 >= longer * 2)
}

/// When no hit is sure, makes the first [`FIRST`] if it is of this very year, its title is much like the name and no
/// other hit is both: for a service that finds a film by its other names and answers only one of them (`Harry Potter
/// and the Philosopher's Stone` is listed as `... the Sorcerer's Stone`). Nothing changes without a year.
pub fn known_otherwise(name: &str, year: Option<i32>, hits: &[Hit], confidences: &mut [u8]) {
    if year.is_none() || confidences.iter().any(|&c| c >= FIRST) {
        return;
    }
    let name = clean(name);
    let mut fit = hits.iter().enumerate().filter(|(_, h)| {
        h.year == year
            && (alike(&name, &clean(&h.title))
                || h.original
                    .as_deref()
                    .is_some_and(|o| alike(&name, &clean(o))))
    });
    if let (Some((0, _)), None) = (fit.next(), fit.next())
        && let Some(first) = confidences.first_mut()
    {
        *first = FIRST;
    }
}
