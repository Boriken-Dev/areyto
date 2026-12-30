//! How the client's formats, limits and selected tracks are compared with the streams on offer.

use areyto_api::guatiao::FromValue;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::output::OutputItem;
use areyto_api::playback::{Limits, Size, Take, TrackChoice, limit};
use areyto_api::shape::{self, Track, detail};
use areyto_api::{error, formats};
use cibucan_media::formats::tag_of;

/// One way the node's converters can give an item, as the node says it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Way {
    /// What the node names it by, and reads back when it is asked for.
    pub id: String,
    /// [`how`]: `container` when nothing is encoded again.
    pub how: String,
    /// The format it is given in.
    pub format: String,
    /// What differs from the original, in words.
    pub changes: Vec<String>,
    /// What it will be.
    pub limits: Limits,
    /// The sizes it holds when it holds several, the smallest first.
    pub sizes: Vec<Size>,
    /// Offered only when nothing before it is taken: the same content encoded again for a client that plays its
    /// kind but not as this item has it.
    pub last: bool,
}

/// Every way the node's converters can give an item, cheapest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Ways {
    /// The ways.
    pub ways: Vec<Way>,
    /// Why there is none, or not every one, in words.
    pub why: Option<String>,
    /// The original's kilobits a second, when the node knows them.
    pub rate_kbps: Option<u64>,
}

/// The tracks a client's choice comes to, each by its place among the item's tracks of its kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Chosen {
    /// The picture track; none for an item without one.
    pub picture: Option<u32>,
    /// The sound track.
    pub sound: Option<u32>,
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

/// Whether a client that names codec `take` plays `codec`: the same string; another way to write the same name (`mp3`,
/// `mp4a.6b`); a bare name (`opus`, `avc1`) for any of its detail; an AVC profile at a level at least the codec's, with
/// no constraint the codec lacks.
pub(crate) fn codec_takes(take: &str, codec: &str) -> bool {
    let (take, codec) = (take.to_ascii_lowercase(), codec.to_ascii_lowercase());
    if tag_of(&take) == tag_of(&codec)
        || (!take.contains('.') && codec.split('.').next() == Some(take.as_str()))
    {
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
pub(crate) fn format_takes(take: &str, format: &str) -> bool {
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
pub(crate) fn exceeds(is: &Limits, limits: &Limits) -> Option<String> {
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

/// The track of `kind` chosen and its place among them: the `asked`th of that kind, else its default, else its first.
fn chosen<'a>(
    tracks: &'a [Track],
    kind: &str,
    asked: Option<u32>,
    said: &str,
) -> Result<Option<(u32, &'a Track)>, ProviderError> {
    let of_kind: Vec<&Track> = tracks.iter().filter(|t| t.kind == kind).collect();
    let numbered = |at: usize| Some((u32::try_from(at).ok()?, *of_kind.get(at)?));
    match asked {
        Some(n) => numbered(n as usize).map(Some).ok_or_else(|| {
            error::bad_value(&format!(
                "no {said} track {n}: the item has {} of them",
                of_kind.len()
            ))
        }),
        None => Ok(numbered(
            of_kind
                .iter()
                .position(|t| {
                    t.detail
                        .get(detail::DEFAULT)
                        .and_then(|v| bool::from_value(v).ok())
                        == Some(true)
                })
                .unwrap_or(0),
        )),
    }
}

/// The tracks of `item`'s stream.
fn tracks_of(item: &OutputItem) -> &[Track] {
    item.shape
        .stream
        .as_ref()
        .map_or(&[], |s| s.tracks.as_slice())
}

/// The picture and sound tracks of `item` that `asked` comes to: those asked for, else its defaults, else its first.
///
/// # Errors
///
/// `Invalid` for a track the item does not have.
pub(crate) fn chosen_tracks(
    item: &OutputItem,
    asked: &TrackChoice,
) -> Result<Chosen, ProviderError> {
    let tracks = tracks_of(item);
    chosen(tracks, shape::track::SUBTITLE, asked.text, "text")?;
    let place = |found: Option<(u32, &Track)>| found.map(|(at, _)| at);
    Ok(Chosen {
        picture: place(chosen(
            tracks,
            shape::track::VIDEO,
            asked.picture,
            "picture",
        )?),
        sound: place(chosen(tracks, shape::track::AUDIO, asked.sound, "sound")?),
    })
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
pub(crate) fn original(
    item: &OutputItem,
    picture: Option<&Track>,
    sound: Option<&Track>,
) -> (String, Limits) {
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
pub(crate) fn taken<'a>(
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

#[cfg(test)]
mod tests {
    use super::*;
    const MKV: &str = "video/x-matroska; codecs=\"avc1.640028,ac-3\"";
    #[test]
    fn codecs_and_formats_are_matched_by_table() {
        for (take, codec, plays) in [
            ("avc1.640028", "avc1.640028", true),
            ("avc1.640033", "avc1.640028", true),
            ("avc1.64001f", "avc1.640028", false),
            ("avc1.4d4028", "avc1.640028", false),
            ("avc1", "avc1.640028", true),
            ("AVC1.640028", "avc1.640028", true),
            ("hvc1.1.6.L93.B0", "hev1.1.6.L93.B0", false),
            ("mp4a.40.2", "mp4a.40.2", true),
            ("mp4a.40.2", "mp4a.40.5", false),
            ("mp4a", "mp4a.40.2", true),
            ("opus", "opus", true),
            ("ac-3", "ec-3", false),
            ("mp4a.6b", "mp3", true),
            ("mp3", "mp4a.6B", true),
            ("mp4a.40.2", "mp3", false),
        ] {
            assert_eq!(codec_takes(take, codec), plays, "{take} plays {codec}");
        }
        for (take, format, plays) in [
            ("video/x-matroska", MKV, true),
            ("video/x-matroska; codecs=\"avc1.640028,ac-3\"", MKV, true),
            (
                "video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\"",
                MKV,
                false,
            ),
            ("video/mp4; codecs=\"avc1.640028,ac-3\"", MKV, false),
            ("video/*", MKV, true),
            ("video/mp4; codecs=\"avc1\"", "video/mp4", false),
            ("image/*", "image/jpeg", true),
            ("IMAGE/JPEG", "image/jpeg", true),
            ("*", "application/vnd.tcpdump.pcap", true),
            ("audio/flac", "audio/flac; codecs=\"flac\"", true),
        ] {
            assert_eq!(format_takes(take, format), plays, "{take} plays {format}");
        }
    }
}
