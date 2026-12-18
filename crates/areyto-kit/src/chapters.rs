//! Chapters: the named spans of a recording (a film's, an audiobook's), as parts of it.

use areyto_api::facets::{FacetValue, Part, Selector, id};
use areyto_api::guatiao::Value;
use areyto_api::names;
use areyto_api::shape::Position;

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

/// Each chapter as a part of item kind `item_kind`, in order of start: keyed `1`, `2`, … in that
/// order, a `time` selector to its own end, else to the next later start (the last to the end),
/// positioned on the `chapter` axis, its title a `title` value written by `source`. An end
/// at or before the start is ignored.
pub fn parts(chapters: &[Chapter], item_kind: &str, source: &str) -> Vec<Part> {
    let mut ordered: Vec<&Chapter> = chapters.iter().collect();
    ordered.sort_by_key(|c| c.start_ms);
    ordered
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let number = i + 1;
            let next = ordered[i + 1..]
                .iter()
                .map(|n| n.start_ms)
                .find(|n| *n > c.start_ms);
            let end = c.end_ms.filter(|e| *e > c.start_ms).or(next);
            let title = if c.title.trim().is_empty() {
                format!("Chapter {number}")
            } else {
                c.title.trim().to_string()
            };
            let facets = (!c.title.trim().is_empty())
                .then(|| FacetValue {
                    facet: id::TITLE.to_string(),
                    value: Value::from(title.as_str()),
                    source: source.to_string(),
                    ..FacetValue::default()
                })
                .into_iter()
                .collect();
            Part {
                key: number.to_string(),
                title,
                item_kind: item_kind.to_string(),
                selector: Selector::time(c.start_ms, end),
                positions: vec![Position {
                    axis: names::axis::CHAPTER.to_string(),
                    index: number.to_string(),
                    ..Position::default()
                }],
                facets,
                times: Vec::new(),
            }
        })
        .collect()
}
