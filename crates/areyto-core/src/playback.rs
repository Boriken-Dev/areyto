//! Playback choices for original bytes and a content type's units.

use areyto_api::formats;
use areyto_api::guatiao::Map;
use areyto_api::playback::{Choice, Limits, PlaybackAsk, PlaybackItem, how, limit, prefer, seek};
use areyto_api::shape;

use crate::{Error, Item, Result};

/// The format a section is answered in.
pub const SECTION_FORMAT: &str = "application/xhtml+xml";

/// The formats a client that shows documents names; a section is taken by either.
const DOCUMENTS: [&str; 2] = [SECTION_FORMAT, "text/html"];

/// The formats a picture is written in, as the units of a picture or a page are.
pub const PICTURE_WRITES: [&str; 3] = [formats::JPEG, formats::PNG, "image/webp"];

/// Where a choice is served from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Serve {
    /// The item's bytes, by range.
    Bytes,
    /// Its units from 0, each fitted to `edge` and written as `format` when they are set.
    Units {
        /// The most pixels on a picture's longer side.
        edge: Option<u32>,
        /// The format each picture is written in.
        format: Option<String>,
    },
}

/// One choice, and where it is served from: the caller fills its `url` and `path`.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// The choice.
    pub choice: Choice,
    /// Where it is served from.
    pub serve: Serve,
}

/// What [`plan`] answers.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The item, as the client sees it.
    pub item: PlaybackItem,
    /// The choices, best first; the original always among them.
    pub choices: Vec<Planned>,
    /// Why none is taken, when the client said what it takes.
    pub why: Option<String>,
}

/// The edge a take asks pictures fitted to: its longer side, else the smaller of its width and height.
fn edge_of(limits: &Limits) -> Option<u32> {
    limits
        .max_edge
        .or_else(|| match (limits.max_width, limits.max_height) {
            (Some(w), Some(h)) => Some(w.min(h)),
            (w, h) => w.or(h),
        })
}

/// The picture choices of an item whose units are pictures: `page` for a sequence's pages, else one picture.
fn pictures(ask: &PlaybackAsk, page: bool, original_taken: bool) -> Option<Planned> {
    // The first take naming a format pictures are written in, and that format.
    let found = ask.takes.iter().find_map(|t| {
        PICTURE_WRITES
            .into_iter()
            .find(|w| formats::matches(&t.format, w))
            .map(|w| (t, w))
    });
    let (limits, format, takes) = match found {
        Some((take, format)) => (take.limits.over(&ask.limits), format, true),
        None => (ask.limits.clone(), formats::JPEG, false),
    };
    let edge = edge_of(&limits);
    if !page && edge.is_none() && original_taken {
        return None;
    }
    let mut changes = Vec::new();
    let (how, serve) = match (page, edge) {
        (true, None) => {
            changes.push(format!(
                "each page on its own, as it is when its format is taken, else written as {format}"
            ));
            (how::CONTAINER, Serve::Units { edge, format: None })
        }
        _ => {
            if let Some(edge) = edge {
                changes.push(format!("fitted to {edge} pixels on its longer side"));
            }
            changes.push(format!("written as {format}"));
            let format = Some(format.to_string());
            (how::CONVERTED, Serve::Units { edge, format })
        }
    };
    let mut measures = Map::new();
    if let Some(edge) = edge {
        measures.set(limit::MAX_EDGE, edge);
    }
    Some(Planned {
        choice: Choice {
            how: how.to_string(),
            format: format.to_string(),
            takes,
            changes,
            limits: measures,
            seek: seek::UNITS.to_string(),
            ..Choice::default()
        },
        serve,
    })
}

/// How an item can be given as it is or in its units.
///
/// # Errors
///
/// The preference is unknown.
pub fn plan(item: &Item, ask: &PlaybackAsk, unit_formats: &[String]) -> Result<Plan> {
    let prefers_original = match ask.prefer.as_deref() {
        None | Some(prefer::AUTOMATIC) => false,
        Some(prefer::ORIGINAL) => true,
        Some(other) => {
            return Err(Error::Invalid(format!(
                "prefer is '{}' or '{}', not '{other}'",
                prefer::ORIGINAL,
                prefer::AUTOMATIC
            )));
        }
    };
    let format = item
        .format
        .clone()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let original_taken = ask
        .takes
        .iter()
        .any(|take| formats::matches(&take.format, &format));
    let why = (!original_taken && !ask.takes.is_empty())
        .then(|| format!("the original, {format}, is in none of the formats taken"));
    let mut choices = vec![Planned {
        choice: Choice {
            how: how::ORIGINAL.to_string(),
            format: format.clone(),
            takes: original_taken,
            changes: Vec::new(),
            seek: seek::RANGE.to_string(),
            ..Choice::default()
        },
        serve: Serve::Bytes,
    }];

    let own = item.format.as_deref().unwrap_or_default();
    let has_units = !own.is_empty() && unit_formats.iter().any(|f| formats::matches(f, own));
    let sequence = item.shape.sequence.as_ref();
    let structure = item.shape.structure.as_str();
    if has_units {
        let sections = structure == shape::structure::SEQUENCE
            && sequence.is_some_and(|s| {
                s.unit == shape::unit::SECTION || s.layout == shape::layout::REFLOWABLE
            });
        if sections {
            let takes = ask
                .takes
                .iter()
                .any(|t| DOCUMENTS.iter().any(|d| formats::matches(&t.format, d)));
            choices.push(Planned {
                choice: Choice {
                    how: how::CONTAINER.to_string(),
                    format: SECTION_FORMAT.to_string(),
                    takes,
                    changes: vec![
                        "each section a document of its own, with the members it links; no script in it runs"
                            .to_string(),
                    ],
                    seek: seek::UNITS.to_string(),
                    ..Choice::default()
                },
                serve: Serve::Units {
                    edge: None,
                    format: None,
                },
            });
        } else if structure == shape::structure::SEQUENCE || structure == shape::structure::SINGLE {
            let page = structure == shape::structure::SEQUENCE;
            choices.extend(pictures(ask, page, original_taken));
        }
    }

    let why = why.filter(|_| !choices.iter().any(|choice| choice.choice.takes));
    // A size asked of a choice whose size is not known (a picture never probed for it) is not shown to be met: such
    // a choice comes after one that meets it.
    let sized =
        |l: &Limits| l.max_width.is_some() || l.max_height.is_some() || l.max_edge.is_some();
    let size_asked = sized(&ask.limits) || ask.takes.iter().any(|t| sized(&t.limits));
    // Stable: among equals, the original, then units as they are, then converted, the cheapest first.
    choices.sort_by_key(|c| {
        let original = c.choice.how == how::ORIGINAL;
        let unproven = size_asked && c.choice.limits.get(limit::MAX_EDGE).is_none();
        if prefers_original {
            (!original, !c.choice.takes, unproven)
        } else {
            (!c.choice.takes, unproven, !original)
        }
    });
    Ok(Plan {
        item: PlaybackItem {
            format: Some(format),
            structure: item.shape.presented_structure().to_string(),
            tracks: item
                .shape
                .stream
                .as_ref()
                .map_or_else(Vec::new, |stream| stream.tracks.clone()),
            units: sequence.and_then(|s| s.count),
            duration_ms: item.shape.stream.as_ref().and_then(|s| s.duration_ms),
        },
        choices,
        why,
    })
}
