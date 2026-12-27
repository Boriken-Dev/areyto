//! What outlets of media lists share: how a rendition is named in a path, the names below it, the query and the times
//! a list writes, which renditions go together, and whether renditions are cut at the same places.
//!
//! Every name below an item's address that an outlet writes besides its entry is `<folder>/<file>`: [`folder`] of the
//! rendition's id, and a file [`read_file`] reads back exactly. Reading is strict: only what [`file_name`] writes is a name.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use cibucan::outlet::{Item, Piece, Pieces, Rendition};
use guatiao::{Map, Timestamp};

use crate::facts::{self, kind};
use crate::formats::{Format, known};

/// How far apart two renditions may put the same cut, in milliseconds: each is made by itself, and writes the time of
/// a picture or of a frame of sound a little differently.
pub const SAME_MS: u64 = 100;
/// How far ahead of the last piece the one being made may begin before the clock is taken to have begun again, in
/// milliseconds.
const JUMP_MS: u64 = 60_000;

/// The pieces of each rendition a list is written from, by the rendition's id.
pub type Cuts = BTreeMap<String, Pieces>;

/// The type and subtype of the format of `rendition`, lowercased, without its parameters.
pub fn essence(format: &str) -> String {
    match Format::parse(format) {
        Ok(format) => format.essence().to_string(),
        Err(_) => format
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
    }
}

/// The `codecs` parameter of a format as it is written (RFC 6381 entries, by commas); `None` when it says none.
pub fn codecs(format: &str) -> Option<String> {
    let format = Format::parse(format).ok()?;
    let listed = format.parameter("codecs")?.trim();
    (!listed.is_empty()).then(|| listed.to_string())
}

/// Whether `rendition` holds a track of `of` ([`facts::kind`]): by its tracks, and by the top of its format's type when
/// it lists none (`video` pictures, `audio` sound, `text` text).
pub fn holds(rendition: &Rendition, of: &str) -> bool {
    if !rendition.tracks.is_empty() {
        return rendition.tracks.iter().any(|track| track.kind == of);
    }
    let essence = essence(&rendition.format);
    let top = essence.split('/').next().unwrap_or_default();
    matches!(
        (top, of),
        ("video", kind::PICTURE) | ("audio", kind::SOUND) | ("text", kind::TEXT)
    )
}

/// The facts of `rendition` as a whole, then those of each of its tracks of `of`.
fn facts_of<'a>(rendition: &'a Rendition, of: &'a str) -> impl Iterator<Item = &'a Map> {
    core::iter::once(&rendition.facts).chain(
        rendition
            .tracks
            .iter()
            .filter(move |track| track.kind == of)
            .map(|track| &track.facts),
    )
}

/// The number `name` of `rendition`, or of its first track of `of` that says it.
pub fn number_of(rendition: &Rendition, of: &str, name: &str) -> Option<u64> {
    facts_of(rendition, of).find_map(|facts| facts::number(facts, name))
}

/// The text `name` of `rendition`, or of its first track of `of` that says it.
pub fn text_of<'a>(rendition: &'a Rendition, of: &'a str, name: &str) -> Option<&'a str> {
    facts_of(rendition, of).find_map(|facts| facts::text(facts, name))
}

/// Whether `name` is said to be so of `rendition`, or of a track of `of` of it.
pub fn yes_of(rendition: &Rendition, of: &str, name: &str) -> bool {
    facts_of(rendition, of).any(|facts| facts::yes(facts, name))
}

/// Whether a list may claim that each piece of `rendition` is read whole from its own beginning: of pictures only on
/// the host's word ([`facts::WHOLE_START`]), of anything else always.
pub fn whole_start(rendition: &Rendition) -> bool {
    !holds(rendition, kind::PICTURE) || yes_of(rendition, kind::PICTURE, facts::WHOLE_START)
}

/// The bits a second of a rendition, average and peak, where they are known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rates {
    /// The average.
    pub average: Option<u64>,
    /// The peak.
    pub peak: Option<u64>,
}

/// The rates of `rendition`: what it says of itself, or what its only track says. Several tracks' rates are not added
/// up: a peak of a sum is not a sum of peaks, and neither counts what carries them.
pub fn rates(rendition: &Rendition) -> Rates {
    let only = match &rendition.tracks[..] {
        [track] => Some(&track.facts),
        _ => None,
    };
    let of = |name| {
        facts::number(&rendition.facts, name)
            .or_else(|| only.and_then(|facts| facts::number(facts, name)))
            .filter(|rate| *rate > 0)
    };
    Rates {
        average: of(facts::BIT_RATE),
        peak: of(facts::PEAK_BIT_RATE),
    }
}

/// A rendition that is listed by itself, with those that are listed beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Offered<'a> {
    /// The rendition.
    pub rendition: &'a Rendition,
    /// The renditions of sound its `beside` names, in that order.
    pub sound: Vec<&'a Rendition>,
    /// The renditions of text its `beside` names, in that order.
    pub text: Vec<&'a Rendition>,
}

/// The renditions of `item` whose format is one of `takes` (essences or patterns), each listed by itself with what goes
/// beside it, in the item's order.
///
/// One that another names in `beside` and that holds no pictures goes beside and not by itself. Text goes by itself
/// only where there is nothing but text. A second rendition of an id is passed over.
pub fn offered<'a>(item: &'a Item, takes: &[&str]) -> Vec<Offered<'a>> {
    let mut taken: Vec<&Rendition> = Vec::new();
    for rendition in &item.renditions {
        let essence = essence(&rendition.format);
        let fits = takes
            .iter()
            .any(|pattern| crate::formats::matches(pattern, &essence));
        if fits && !taken.iter().any(|have| have.id == rendition.id) {
            taken.push(rendition);
        }
    }
    let beside = |rendition: &Rendition| {
        !holds(rendition, kind::PICTURE)
            && taken
                .iter()
                .any(|other| other.id != rendition.id && other.beside.contains(&rendition.id))
    };
    let only_text = |rendition: &Rendition| {
        holds(rendition, kind::TEXT)
            && !holds(rendition, kind::PICTURE)
            && !holds(rendition, kind::SOUND)
    };
    let more_than_text = taken.iter().any(|r| !beside(r) && !only_text(r));
    taken
        .iter()
        .copied()
        .filter(|r| !beside(r) && !(more_than_text && only_text(r)))
        .map(|rendition| {
            let mut sound: Vec<&Rendition> = Vec::new();
            let mut text: Vec<&Rendition> = Vec::new();
            for id in &rendition.beside {
                let Some(other) = taken.iter().copied().find(|r| r.id == *id) else {
                    continue;
                };
                if other.id == rendition.id || !beside(other) {
                    continue;
                }
                let list = if holds(other, kind::SOUND) {
                    &mut sound
                } else if holds(other, kind::TEXT) {
                    &mut text
                } else {
                    continue;
                };
                if !list.iter().any(|have| have.id == other.id) {
                    list.push(other);
                }
            }
            Offered {
                rendition,
                sound,
                text,
            }
        })
        .collect()
}

/// Every rendition of `offered`, each once: those listed by themselves, then those beside them.
pub fn renditions<'a>(offered: &[Offered<'a>]) -> Vec<&'a Rendition> {
    let mut all: Vec<&Rendition> = Vec::new();
    let by_themselves = offered.iter().map(|one| one.rendition);
    let beside = offered
        .iter()
        .flat_map(|one| one.sound.iter().chain(&one.text).copied());
    for rendition in by_themselves.chain(beside) {
        if !all.iter().any(|have| have.id == rendition.id) {
            all.push(rendition);
        }
    }
    all
}

/// The folder of the rendition `id`: any text, made fit to be one step of a path, a URL, an XML attribute and a quoted
/// string, and different for every id. ASCII letters, digits and `-` stand for themselves; every other byte is `_` and
/// its two hex digits; the empty id is `_`.
pub fn folder(id: &str) -> String {
    if id.is_empty() {
        return "_".to_string();
    }
    let mut folder = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            folder.push(char::from(byte));
        } else {
            let _ = write!(folder, "_{byte:02x}");
        }
    }
    folder
}

/// What a file of a rendition's folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum File {
    /// What every piece needs first: `start.mp4`, of fragmented MP4 alone.
    Start,
    /// A piece by its number: `seg-7.ts`.
    Piece(u64),
    /// A part of a piece: `part-7-2.m4s`.
    Part(u64, u32),
}

/// The extension of the pieces of a format by its essence: `ts`, `m4s` or `vtt`. `None` for a format no list here
/// names files of.
pub fn extension(essence: &str) -> Option<&'static str> {
    match essence {
        known::MPEG_TS => Some("ts"),
        known::MP4 | known::AUDIO_MP4 => Some("m4s"),
        "text/vtt" => Some("vtt"),
        _ => None,
    }
}

/// Whether pieces of this extension need a start, which only fragmented MP4 has.
pub fn has_start(extension: &str) -> bool {
    extension == "m4s"
}

/// The name of `file` in its folder.
pub fn file_name(file: File, extension: &str) -> String {
    match file {
        File::Start => "start.mp4".to_string(),
        File::Piece(number) => format!("seg-{number}.{extension}"),
        File::Part(number, part) => format!("part-{number}-{part}.{extension}"),
    }
}

/// `name` as a folder and a file in it; `None` for anything but two steps.
pub fn split(name: &str) -> Option<(&str, &str)> {
    name.split_once('/')
        .filter(|(folder, file)| !folder.is_empty() && !file.is_empty() && !file.contains('/'))
}

/// A number as [`file_name`] writes one: digits alone, no leading zero, within 64 bits.
pub fn read_number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let plain = text == "0" || !text.starts_with('0');
    (digits && plain).then(|| text.parse().ok()).flatten()
}

/// What `file` is in a folder whose pieces have `extension`; `None` for any name [`file_name`] would not write.
pub fn read_file(file: &str, extension: &str) -> Option<File> {
    if file == "start.mp4" {
        return has_start(extension).then_some(File::Start);
    }
    let stem = file.strip_suffix(extension)?.strip_suffix('.')?;
    if let Some(number) = stem.strip_prefix("seg-") {
        return read_number(number).map(File::Piece);
    }
    let (number, part) = stem.strip_prefix("part-")?.split_once('-')?;
    let part = u32::try_from(read_number(part)?).ok()?;
    Some(File::Part(read_number(number)?, part))
}

/// What a name is asked for with: the item's query and then the rendition's own, after a `?`; empty when there is
/// neither. A byte that may not stand in a URL's query is percent-encoded; `%` is taken to begin an escape already.
pub fn query(item: Option<&str>, own: Option<&str>) -> String {
    let joined: Vec<&str> = [item, own]
        .into_iter()
        .flatten()
        .filter(|query| !query.is_empty())
        .collect();
    if joined.is_empty() {
        return String::new();
    }
    let mut text = String::from("?");
    for byte in joined.join("&").bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

/// Milliseconds as seconds with three places: `1.500`.
pub fn seconds(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

/// A moment, in milliseconds since the Unix epoch, as ISO 8601 writes it in UTC: `2026-01-01T12:30:00.000Z`. One out
/// of the years 0000 to 9999 is held to them.
pub fn moment(unix_ms: i64) -> String {
    const FIRST: i64 = -62_167_219_200_000;
    const LAST: i64 = 253_402_300_799_999;
    let held = unix_ms.clamp(FIRST, LAST);
    let whole = Timestamp::from_unix(held.div_euclid(1000), 0)
        .map(|moment| moment.to_string())
        .unwrap_or_default();
    format!(
        "{}.{:03}Z",
        whole.trim_end_matches('Z'),
        held.rem_euclid(1000)
    )
}

/// The pieces from the last one the clock began again with, or all of them: those on the newest clock.
pub fn since_jump(pieces: &[Piece]) -> &[Piece] {
    let at = pieces.iter().rposition(|piece| piece.jumped).unwrap_or(0);
    &pieces[at..]
}

/// Whether the clock began again with the piece being made: it goes back from where the last one ended, or is far
/// past it. A piece being made says nothing of that itself.
pub fn making_jumped(pieces: &Pieces) -> bool {
    let (Some(last), Some(making)) = (pieces.pieces.last(), &pieces.making) else {
        return false;
    };
    let end = last.start_ms.saturating_add(last.length_ms);
    making.start_ms.saturating_add(SAME_MS) < end || making.start_ms > end.saturating_add(JUMP_MS)
}

/// Whether two renditions' pieces show that they are cut at the same places: over the time both list, on the newest
/// clock, each begins a piece where the other does, within [`SAME_MS`]. Lists with no time in common show nothing.
pub fn cut_alike(one: &[Piece], other: &[Piece]) -> bool {
    let (one, other) = (since_jump(one), since_jump(other));
    let span = |pieces: &[Piece]| {
        let last = pieces.last()?;
        Some((
            pieces.first()?.start_ms,
            last.start_ms.saturating_add(last.length_ms),
        ))
    };
    let (Some((a, b)), Some((c, d))) = (span(one), span(other)) else {
        return false;
    };
    let (from, to) = (a.max(c), b.min(d));
    let within = |pieces: &[Piece]| -> Vec<u64> {
        pieces
            .iter()
            .map(|piece| piece.start_ms)
            .filter(|at| at.saturating_add(SAME_MS) >= from && at.saturating_add(SAME_MS) < to)
            .collect()
    };
    let (one, other) = (within(one), within(other));
    !one.is_empty()
        && one.len() == other.len()
        && one
            .iter()
            .zip(&other)
            .all(|(one, other)| one.abs_diff(*other) <= SAME_MS)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use cibucan::outlet::{Making, Track};

    use super::*;

    fn rendition(id: &str, format: &str, beside: &[&str]) -> Rendition {
        Rendition {
            id: id.to_string(),
            format: format.to_string(),
            beside: beside.iter().map(ToString::to_string).collect(),
            ..Rendition::default()
        }
    }

    fn pieces(starts: &[u64]) -> Vec<Piece> {
        starts
            .iter()
            .zip(0..)
            .map(|(start, number)| Piece {
                number,
                start_ms: *start,
                length_ms: 4000,
                ..Piece::default()
            })
            .collect()
    }

    #[test]
    fn a_folder_is_one_step_of_a_path_and_each_id_has_its_own() {
        for (id, expected) in [
            ("hd-720", "hd-720"),
            ("", "_"),
            ("_", "_5f"),
            ("..", "_2e_2e"),
            ("a/b c", "a_2fb_20c"),
            ("\"$<é", "_22_24_3c_c3_a9"),
        ] {
            assert_eq!(folder(id), expected, "{id:?}");
        }
    }

    #[test]
    fn only_a_name_that_is_written_is_read() {
        for file in [
            File::Piece(0),
            File::Piece(u64::MAX),
            File::Part(7, u32::MAX),
        ] {
            assert_eq!(read_file(&file_name(file, "ts"), "ts"), Some(file));
        }
        assert_eq!(read_file("start.mp4", "m4s"), Some(File::Start));
        assert_eq!(read_file("start.mp4", "ts"), None);
        for name in [
            "",
            "seg-.ts",
            "seg-01.ts",
            "seg-+1.ts",
            "seg- 1.ts",
            "seg-1ts",
            "seg-1.m4s",
            "seg-18446744073709551616.ts",
            "part-1.ts",
            "part-1-.ts",
            "part-1-4294967296.ts",
            "part-1-2-3.ts",
            "SEG-1.ts",
            ".ts",
        ] {
            assert_eq!(read_file(name, "ts"), None, "{name:?}");
        }
        assert_eq!(split("a/b"), Some(("a", "b")));
        for name in ["", "a", "a/", "/b", "a/b/c", "a//b"] {
            assert_eq!(split(name), None, "{name:?}");
        }
    }

    #[test]
    fn queries_are_joined_and_times_written() {
        assert_eq!(query(None, Some("")), "");
        assert_eq!(query(Some("a=1"), None), "?a=1");
        assert_eq!(
            query(Some("a=%20&b=$"), Some("c= \"#")),
            "?a=%20&b=$&c=%20%22%23"
        );
        assert_eq!(seconds(0), "0.000");
        assert_eq!(seconds(12_345), "12.345");
        assert_eq!(moment(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(moment(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(moment(1_767_268_800_500), "2026-01-01T12:00:00.500Z");
        assert_eq!(moment(i64::MIN), "0000-01-01T00:00:00.000Z");
        assert_eq!(moment(i64::MAX), "9999-12-31T23:59:59.999Z");
    }

    #[test]
    fn renditions_go_together_by_what_each_names_beside_it() {
        let item = Item {
            renditions: vec![
                rendition("v", "video/mp4", &["a", "t", "gone", "v", "w"]),
                rendition("a", "audio/mp4", &[]),
                rendition("t", "text/vtt", &[]),
                rendition("w", "video/mp4", &[]),
                rendition("alone", "text/vtt", &[]),
                rendition("v", "video/mp4", &[]),
                rendition("m", "video/x-matroska", &[]),
            ],
            ..Item::default()
        };
        let takes = ["video/mp4", "audio/mp4", "text/vtt"];
        let found = offered(&item, &takes);
        let ids: Vec<&str> = found.iter().map(|one| one.rendition.id.as_str()).collect();
        assert_eq!(ids, ["v", "w"]);
        assert_eq!(found[0].sound[0].id, "a");
        assert_eq!(found[0].text[0].id, "t");
        let all: Vec<&str> = renditions(&found).iter().map(|r| r.id.as_str()).collect();
        assert_eq!(all, ["v", "w", "a", "t"]);
        // Nothing but text goes by itself.
        let text = Item {
            renditions: vec![rendition("alone", "text/vtt", &[])],
            ..Item::default()
        };
        assert_eq!(offered(&text, &takes).len(), 1);
    }

    #[test]
    fn what_a_rendition_holds_and_weighs_is_read_from_it_or_its_tracks() {
        let mut one = rendition("a", "audio/mp4; codecs=\"mp4a.40.2\"", &[]);
        assert!(holds(&one, kind::SOUND) && !holds(&one, kind::PICTURE));
        assert_eq!(codecs(&one.format).as_deref(), Some("mp4a.40.2"));
        assert_eq!(codecs("audio/mp4"), None);
        let mut facts = Map::new();
        facts.set(facts::BIT_RATE, 9u64);
        facts.set(facts::PEAK_BIT_RATE, 0u64);
        one.tracks = vec![Track {
            kind: kind::PICTURE.to_string(),
            facts,
        }];
        assert!(holds(&one, kind::PICTURE) && !holds(&one, kind::SOUND));
        assert_eq!(
            rates(&one),
            Rates {
                average: Some(9),
                peak: None
            }
        );
        // Two tracks' rates are not added up.
        one.tracks.push(one.tracks[0].clone());
        assert_eq!(rates(&one), Rates::default());
    }

    #[test]
    fn renditions_are_cut_alike_where_their_pieces_begin_together() {
        let one = pieces(&[0, 4000, 8000]);
        assert!(cut_alike(&one, &pieces(&[0, 4090, 7950])));
        // A window of the same cuts.
        assert!(cut_alike(&one, &one[1..]));
        assert!(!cut_alike(&one, &pieces(&[0, 4200, 8000])));
        assert!(!cut_alike(&one, &pieces(&[0, 2000, 4000, 6000])));
        assert!(!cut_alike(&one, &pieces(&[60_000])));
        assert!(!cut_alike(&one, &[]));
    }

    #[test]
    fn a_clock_is_seen_to_begin_again_at_the_piece_being_made() {
        let mut cut = Pieces {
            pieces: pieces(&[100_000]),
            making: Some(Making {
                number: 1,
                start_ms: 104_000,
                ..Making::default()
            }),
            ..Pieces::default()
        };
        assert!(!making_jumped(&cut));
        for start in [0, 200_000] {
            cut.making.as_mut().expect("being made").start_ms = start;
            assert!(making_jumped(&cut), "{start}");
        }
    }
}
