//! How an item can be given to a client that says what it plays: the item's own format against the client's,
//! codec by codec, and its size, rate and channels against the client's limits. Pure: what the item is and what its
//! type answers units of come in, the choices go out, and the caller says where each is served.
//!
//! Today's choices are the original of any item, an item's units (a page or a picture fitted to the client, a
//! section as a document) when its type answers units of its format, and nothing converted from a stream: a node's
//! converters become choices once a chain can serve them.

use areyto_api::formats;
use areyto_api::guatiao::FromValue;
use areyto_api::playback::{
    Choice, Limits, PlaybackAsk, PlaybackItem, Take, how, limit, prefer, seek,
};
use areyto_api::shape::{self, Track, detail};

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

/// A format's type and its codecs, each lowercased.
fn parsed(format: &str) -> (String, Option<Vec<String>>) {
    let mut parts = format.split(';');
    let kind = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let codecs = parts.find_map(|p| {
        let (name, value) = p.split_once('=')?;
        name.trim().eq_ignore_ascii_case("codecs").then(|| {
            value
                .trim()
                .trim_matches('"')
                .split(',')
                .map(|c| c.trim().to_ascii_lowercase())
                .filter(|c| !c.is_empty())
                .collect()
        })
    });
    (kind, codecs)
}

/// An AVC codec string's profile, constraints and level: `avc1.640028` is (0x64, 0x00, 0x28).
fn avc(codec: &str) -> Option<(u8, u8, u8)> {
    let hex = codec
        .strip_prefix("avc1.")
        .or_else(|| codec.strip_prefix("avc3."))?;
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    (hex.len() == 6).then_some(())?;
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// Whether a client that names codec `take` plays `codec`: the same string; a bare name (`opus`, `avc1`) for any of
/// its detail; an AVC profile at a level at least the codec's, with no constraint the codec lacks.
pub fn codec_takes(take: &str, codec: &str) -> bool {
    let (take, codec) = (take.to_ascii_lowercase(), codec.to_ascii_lowercase());
    if take == codec || (!take.contains('.') && codec.split('.').next() == Some(take.as_str())) {
        return true;
    }
    match (avc(&take), avc(&codec)) {
        (Some((tp, tc, tl)), Some((cp, cc, cl))) => {
            take.get(..4) == codec.get(..4) && tp == cp && cc & tc == tc && cl <= tl
        }
        _ => false,
    }
}

/// Whether a client that names `take` plays `format`: its type matches (a pattern such as `image/*` allowed), and
/// when `take` names codecs, `format` names its own and each is one `take` plays.
pub fn format_takes(take: &str, format: &str) -> bool {
    let (take_type, take_codecs) = parsed(take);
    let (format_type, format_codecs) = parsed(format);
    if !formats::matches(&take_type, &format_type) {
        return false;
    }
    match (take_codecs, format_codecs) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(takes), Some(codecs)) => codecs
            .iter()
            .all(|c| takes.iter().any(|t| codec_takes(t, c))),
    }
}

/// The first of `limits` that `is` exceeds, in words; `None` when it is within them all or not known.
pub fn exceeds(is: &Limits, limits: &Limits) -> Option<String> {
    let whole = |n: Option<u32>| n.map(f64::from);
    let checks = [
        (
            whole(is.max_width),
            whole(limits.max_width),
            limit::MAX_WIDTH,
            "its picture is",
            "pixels wide",
        ),
        (
            whole(is.max_height),
            whole(limits.max_height),
            limit::MAX_HEIGHT,
            "its picture is",
            "pixels high",
        ),
        (
            whole(is.max_edge),
            whole(limits.max_edge),
            limit::MAX_EDGE,
            "its picture's longer side is",
            "pixels",
        ),
        (
            is.max_rate_kbps.map(|n| n as f64),
            limits.max_rate_kbps.map(|n| n as f64),
            limit::MAX_RATE_KBPS,
            "its rate is",
            "kilobits a second",
        ),
        (
            is.max_frame_rate,
            limits.max_frame_rate,
            limit::MAX_FRAME_RATE,
            "its picture has",
            "frames a second",
        ),
        (
            whole(is.max_channels),
            whole(limits.max_channels),
            limit::MAX_CHANNELS,
            "its sound has",
            "channels",
        ),
    ];
    checks.into_iter().find_map(|(is, most, name, what, unit)| {
        let (is, most) = (is?, most?);
        (is > most).then(|| format!("{what} {is} {unit}, over {name} {most}"))
    })
}

/// The track of `kind` chosen: the `asked`th of that kind, else its default, else its first.
fn chosen<'a>(
    tracks: &'a [Track],
    kind: &str,
    asked: Option<u32>,
    said: &str,
) -> Result<Option<&'a Track>> {
    let of_kind: Vec<&Track> = tracks.iter().filter(|t| t.kind == kind).collect();
    match asked {
        Some(n) => of_kind.get(n as usize).copied().map(Some).ok_or_else(|| {
            Error::Invalid(format!(
                "no {said} track {n}: the item has {} of them",
                of_kind.len()
            ))
        }),
        None => Ok(of_kind
            .iter()
            .find(|t| {
                t.detail
                    .get(detail::DEFAULT)
                    .and_then(|v| bool::from_value(v).ok())
                    == Some(true)
            })
            .or(of_kind.first())
            .copied()),
    }
}

fn real(track: Option<&Track>, key: &str) -> Option<f64> {
    f64::from_value(track?.detail.get(key)?).ok()
}

fn uint(track: Option<&Track>, key: &str) -> Option<u32> {
    real(track, key)
        .filter(|n| (0.0..=f64::from(u32::MAX)).contains(n))
        .map(|n| n.round() as u32)
}

/// The item's own format, with the codecs of its chosen picture and sound tracks when each says its own, and what it
/// is against the limits.
fn original(item: &Item, picture: Option<&Track>, sound: Option<&Track>) -> (String, Limits) {
    let format = item
        .format
        .clone()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let codecs: Option<Vec<String>> = [picture, sound]
        .into_iter()
        .flatten()
        .map(|t| {
            t.detail
                .get(detail::CODECS)
                .and_then(|v| String::from_value(v).ok())
        })
        .collect();
    let format = match codecs {
        Some(codecs) if !codecs.is_empty() => format!("{format}; codecs=\"{}\"", codecs.join(",")),
        _ => format,
    };
    let (width, height) = (uint(picture, detail::WIDTH), uint(picture, detail::HEIGHT));
    let is = Limits {
        max_width: width,
        max_height: height,
        max_edge: width.zip(height).map(|(w, h)| w.max(h)),
        max_rate_kbps: None,
        max_frame_rate: real(picture, detail::FRAME_RATE),
        max_channels: uint(sound, detail::CHANNELS),
    };
    (format, is)
}

/// The first take that plays `format` within its limits over `all`, or why none does.
fn taken<'a>(
    takes: &'a [Take],
    all: &Limits,
    format: &str,
    is: &Limits,
) -> core::result::Result<&'a Take, Option<String>> {
    let mut why = None;
    for take in takes.iter().filter(|t| format_takes(&t.format, format)) {
        match exceeds(is, &take.limits.over(all)) {
            None => return Ok(take),
            Some(reason) => why = why.or(Some(reason)),
        }
    }
    Err(why)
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
            .find(|w| format_takes(&t.format, w))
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
    Some(Planned {
        choice: Choice {
            how: how.to_string(),
            format: format.to_string(),
            takes,
            changes,
            limits: Limits {
                max_edge: edge,
                ..Limits::default()
            },
            seek: seek::UNITS.to_string(),
            ..Choice::default()
        },
        serve,
    })
}

/// How `item` can be given to a client that asks `ask`, when its type answers units of the formats `unit_formats`.
///
/// # Errors
///
/// `Invalid` for a `prefer` that is neither `original` nor `automatic`, or a track the item does not have.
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
    let tracks: &[Track] = item
        .shape
        .stream
        .as_ref()
        .map_or(&[], |s| s.tracks.as_slice());
    let picture = chosen(tracks, shape::track::VIDEO, ask.tracks.picture, "picture")?;
    let sound = chosen(tracks, shape::track::AUDIO, ask.tracks.sound, "sound")?;
    chosen(tracks, shape::track::SUBTITLE, ask.tracks.text, "text")?;
    let (format, is) = original(item, picture, sound);

    let original_taken = taken(&ask.takes, &ask.limits, &format, &is);
    let mut why = original_taken.as_ref().err().map(|reason| match reason {
        Some(reason) => format!("the original, {format}, is taken but {reason}"),
        None => format!("the original, {format}, is in none of the formats taken"),
    });
    let mut choices = vec![Planned {
        choice: Choice {
            how: how::ORIGINAL.to_string(),
            format: format.clone(),
            takes: original_taken.is_ok(),
            changes: Vec::new(),
            limits: is,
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
                .any(|t| DOCUMENTS.iter().any(|d| format_takes(&t.format, d)));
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
            choices.extend(pictures(ask, page, original_taken.is_ok()));
        }
    }

    if ask.takes.is_empty() || choices.iter().any(|c| c.choice.takes) {
        why = None;
    } else if let Some(said) = &mut why {
        said.push_str("; this node makes no other format that is taken");
    }
    // A size asked of a choice whose size is not known (a picture never probed for it) is not shown to be met: such
    // a choice comes after one that meets it.
    let sized =
        |l: &Limits| l.max_width.is_some() || l.max_height.is_some() || l.max_edge.is_some();
    let size_asked = sized(&ask.limits) || ask.takes.iter().any(|t| sized(&t.limits));
    // Stable: among equals, the original, then units as they are, then converted.
    choices.sort_by_key(|c| {
        let original = c.choice.how == how::ORIGINAL;
        let unproven = size_asked && c.choice.limits.max_edge.is_none();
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
            tracks: tracks.to_vec(),
            units: sequence.and_then(|s| s.count),
            duration_ms: item.shape.stream.as_ref().and_then(|s| s.duration_ms),
        },
        choices,
        why,
    })
}
