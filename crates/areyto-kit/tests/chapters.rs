//! Chapters as a table of contents: in order of start, each to its own end or the next start, titled or numbered.

use areyto_api::facets::Selector;
use areyto_api::shape::{Shape, structure, temporality};
use areyto_kit::chapters::{self, Chapter};

fn chapter(start_ms: u64, end_ms: Option<u64>, title: &str) -> Chapter {
    Chapter {
        start_ms,
        end_ms,
        title: title.to_string(),
    }
}

#[test]
fn chapters_are_entries_in_order_each_to_its_end_or_the_next() {
    let toc = chapters::toc(&[
        chapter(5000, None, "Later"),
        chapter(0, Some(3000), " First "),
        chapter(9000, Some(9000), ""),
    ]);
    let found: Vec<(&str, Option<Selector>)> = toc
        .iter()
        .map(|e| (e.label.as_str(), e.selector.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("First", Some(Selector::time(0, Some(3000)))),
            ("Later", Some(Selector::time(5000, Some(9000)))),
            ("", Some(Selector::time(9000, None))),
        ],
        "an end at its start is no end; an untitled chapter keeps an empty label"
    );
    let mut shape = Shape::new(temporality::RECORDED, structure::STREAM);
    shape.toc = toc;
    let titles: Vec<String> = shape.chapters().into_iter().map(|c| c.title).collect();
    assert_eq!(titles, ["First", "Later", "Chapter 3"]);
}

#[test]
fn chapters_starting_together_end_at_the_next_later_start() {
    let toc = chapters::toc(&[
        chapter(0, None, "A"),
        chapter(0, None, "B"),
        chapter(10, None, "C"),
    ]);
    let selectors: Vec<Option<Selector>> = toc.iter().map(|e| e.selector.clone()).collect();
    assert_eq!(
        selectors,
        [
            Some(Selector::time(0, Some(10))),
            Some(Selector::time(0, Some(10))),
            Some(Selector::time(10, None))
        ]
    );
}
