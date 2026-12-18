//! Chapters as parts: in order of start, each to its own end or the next start, titled or named
//! by number.

use areyto_api::facets::{Selector, id};
use areyto_kit::chapters::{self, Chapter};

fn chapter(start_ms: u64, end_ms: Option<u64>, title: &str) -> Chapter {
    Chapter {
        start_ms,
        end_ms,
        title: title.to_string(),
    }
}

#[test]
fn chapters_are_parts_in_order_each_to_its_end_or_the_next() {
    let parts = chapters::parts(
        &[
            chapter(5000, None, "Later"),
            chapter(0, Some(3000), " First "),
            chapter(9000, Some(9000), ""),
        ],
        "chapter",
        "type:video",
    );
    let found: Vec<(String, String, Selector)> = parts
        .iter()
        .map(|p| (p.key.clone(), p.title.clone(), p.selector.clone()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "1".to_string(),
                "First".to_string(),
                Selector::time(0, Some(3000))
            ),
            (
                "2".to_string(),
                "Later".to_string(),
                Selector::time(5000, Some(9000))
            ),
            (
                "3".to_string(),
                "Chapter 3".to_string(),
                Selector::time(9000, None)
            ),
        ],
        "an end at its start is no end; an untitled chapter is named by its number"
    );
    assert_eq!(parts[0].facets[0].facet, id::TITLE);
    assert_eq!(parts[0].facets[0].source, "type:video");
    assert!(parts[2].facets.is_empty(), "no title, no title value");
    assert_eq!(parts[1].positions[0].axis, "chapter");
    assert_eq!(parts[1].positions[0].index, "2");
    assert!(parts.iter().all(|p| p.item_kind == "chapter"));
}

#[test]
fn chapters_starting_together_end_at_the_next_later_start() {
    let parts = chapters::parts(
        &[
            chapter(0, None, "A"),
            chapter(0, None, "B"),
            chapter(10, None, "C"),
        ],
        "chapter",
        "type:audio",
    );
    let selectors: Vec<Selector> = parts.iter().map(|p| p.selector.clone()).collect();
    assert_eq!(
        selectors,
        [
            Selector::time(0, Some(10)),
            Selector::time(0, Some(10)),
            Selector::time(10, None)
        ]
    );
}
