//! Chapters: the named spans of a recording (a film's, an audiobook's), as its table of contents.
//!
//! A chapter is navigation inside one item, never an entry of the catalog of its own.

use areyto_api::facets::Selector;
use areyto_api::shape::TocEntry;

/// One chapter as a container lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chapter {
    /// Where it starts, in milliseconds from the start.
    pub start_ms: u64,
    /// Where it ends, when the container says.
    pub end_ms: Option<u64>,
    /// Its title; empty when it has none.
    pub title: String,
}

/// The chapters as table-of-contents entries, in order of start: each a `time` selector to its own end, else to the
/// next later start (the last to the end), its label the trimmed title, empty when it has none (the shape's
/// [`chapters`](areyto_api::shape::Shape::chapters) number it `Chapter <n>`). An end at or before the start is
/// ignored.
pub fn toc(chapters: &[Chapter]) -> Vec<TocEntry> {
    let mut ordered: Vec<&Chapter> = chapters.iter().collect();
    ordered.sort_by_key(|c| c.start_ms);
    ordered
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let next = ordered[i + 1..]
                .iter()
                .map(|n| n.start_ms)
                .find(|n| *n > c.start_ms);
            let end = c.end_ms.filter(|e| *e > c.start_ms).or(next);
            TocEntry {
                label: c.title.trim().to_string(),
                unit_index: 0,
                selector: Some(Selector::time(c.start_ms, end)),
            }
        })
        .collect()
}
