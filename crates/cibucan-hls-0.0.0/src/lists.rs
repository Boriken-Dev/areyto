//! The playlists: plain functions over an item and its pieces.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use cibucan::error;
use cibucan::guatiao::library::ProviderError;
use cibucan::outlet::{Item, Making, Part, Pieces, Rendition};
use cibucan_media::facts::{self, kind};
use cibucan_media::outlets::{
    self, Cuts, File, Offered, codecs, cut_alike, essence, folder, making_jumped, moment, rates,
    seconds,
};

use crate::{ENTRY, TAKES};

/// The renditions of `item` the playlists name: those a player chooses among first, then those beside them. A media
/// playlist is written from the pieces of all of them.
pub fn listed(item: &Item) -> Vec<&Rendition> {
    outlets::renditions(&outlets::offered(item, &TAKES))
}

/// A text inside a quoted string of a playlist, which holds no quote and no line's end.
fn quoted(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// What a name of `rendition` is asked for with.
fn asked_with(item: &Item, rendition: &Rendition) -> String {
    outlets::query(item.query.as_deref(), rendition.query.as_deref())
}

/// One rendition of a group beside the variants (`EXT-X-MEDIA`).
#[derive(Debug, PartialEq, Eq)]
struct Member {
    name: String,
    language: Option<String>,
    default: bool,
    autoselect: bool,
    channels: Option<u64>,
    uri: Option<String>,
}

/// What a member is made of, before the group decides its name and whether it is taken by default.
struct Candidate {
    title: Option<String>,
    language: Option<String>,
    fallback: String,
    default: bool,
    channels: Option<u64>,
    uri: Option<String>,
}

fn candidate(item: &Item, rendition: &Rendition, of: &str) -> Candidate {
    let text = |name| outlets::text_of(rendition, of, name).map(ToString::to_string);
    Candidate {
        title: text(facts::TITLE),
        language: text(facts::LANGUAGE),
        fallback: rendition.id.clone(),
        default: outlets::yes_of(rendition, of, facts::DEFAULT),
        channels: (of == kind::SOUND)
            .then(|| outlets::number_of(rendition, of, facts::CHANNELS))
            .flatten(),
        uri: Some(format!(
            "{}/{ENTRY}{}",
            folder(&rendition.id),
            asked_with(item, rendition)
        )),
    }
}

/// The sound a rendition holds itself, listed in its group with no address: it is in the variant's own pieces.
fn own_sound(rendition: &Rendition) -> Option<Candidate> {
    let track = rendition.tracks.iter().find(|t| t.kind == kind::SOUND)?;
    let text = |name| facts::text(&track.facts, name).map(ToString::to_string);
    Some(Candidate {
        title: text(facts::TITLE),
        language: text(facts::LANGUAGE),
        fallback: "main".to_string(),
        default: facts::yes(&track.facts, facts::DEFAULT),
        channels: facts::number(&track.facts, facts::CHANNELS),
        uri: None,
    })
}

/// A group's members: their names told apart, one at most the default, and one of each language a player may take by
/// itself. `first` says the first is the default when none says it is, as the item's order says which to begin with.
fn members(candidates: Vec<Candidate>, first: bool) -> Vec<Member> {
    let default = candidates
        .iter()
        .position(|one| one.default)
        .or((first && !candidates.is_empty()).then_some(0));
    let default_language = default.map(|at| candidates[at].language.clone());
    let mut found: Vec<Member> = Vec::with_capacity(candidates.len());
    let mut languages: Vec<Option<String>> = Vec::new();
    for (at, one) in candidates.into_iter().enumerate() {
        let base = quoted(
            one.title
                .as_deref()
                .or(one.language.as_deref())
                .unwrap_or(&one.fallback),
        );
        let mut name = base.clone();
        let mut again = 1;
        while found.iter().any(|have| have.name == name) {
            again += 1;
            name = format!("{base} {again}");
        }
        let is_default = default == Some(at);
        let autoselect = is_default
            || (default_language.as_ref() != Some(&one.language)
                && !languages.contains(&one.language));
        languages.push(one.language.clone());
        found.push(Member {
            name,
            language: one.language,
            default: is_default,
            autoselect,
            channels: one.channels,
            uri: one.uri,
        });
    }
    found
}

/// The groups of one type, each set of members once.
struct Groups {
    of: &'static str,
    prefix: &'static str,
    groups: Vec<Vec<Member>>,
}

impl Groups {
    /// The id of the group of `members`, kept when it is a new one; `None` for none.
    fn keep(&mut self, members: Vec<Member>) -> Option<String> {
        if members.is_empty() {
            return None;
        }
        let at = match self.groups.iter().position(|have| *have == members) {
            Some(at) => at,
            None => {
                self.groups.push(members);
                self.groups.len() - 1
            }
        };
        Some(format!("{}{at}", self.prefix))
    }

    fn write(&self, text: &mut String) {
        for (at, group) in self.groups.iter().enumerate() {
            for member in group {
                let yes = |yes: bool| if yes { "YES" } else { "NO" };
                let _ = write!(
                    text,
                    "#EXT-X-MEDIA:TYPE={},GROUP-ID=\"{}{at}\",NAME=\"{}\"",
                    self.of, self.prefix, member.name
                );
                if let Some(language) = &member.language {
                    let _ = write!(text, ",LANGUAGE=\"{}\"", quoted(language));
                }
                let _ = write!(
                    text,
                    ",DEFAULT={},AUTOSELECT={}",
                    yes(member.default),
                    yes(member.autoselect)
                );
                if let Some(channels) = member.channels {
                    let _ = write!(text, ",CHANNELS=\"{channels}\"");
                }
                if let Some(uri) = &member.uri {
                    let _ = write!(text, ",URI=\"{uri}\"");
                }
                text.push('\n');
            }
        }
    }
}

/// The highest rate of any of these, peak or else average; 0 for none that says one.
fn most(renditions: &[&Rendition]) -> u64 {
    renditions
        .iter()
        .filter_map(|r| {
            let rates = rates(r);
            rates.peak.or(rates.average)
        })
        .max()
        .unwrap_or(0)
}

/// The rates of a variant with what plays beside it: `BANDWIDTH`, and `AVERAGE-BANDWIDTH` where every part of it says
/// its average.
///
/// `BANDWIDTH` is required and is the peak. Where only the average of the variant is known it stands there, being the
/// only rate there is; a companion that says no rate adds nothing.
fn bandwidth(one: &Offered<'_>) -> Result<(u64, Option<u64>), ProviderError> {
    let own = rates(one.rendition);
    let Some(peak) = own.peak.or(own.average) else {
        return Err(error::unsupported(
            "a rendition of this item says no bit rate, which a list of several must say of each",
        ));
    };
    let peak = peak
        .saturating_add(most(&one.sound))
        .saturating_add(most(&one.text));
    let sound: Option<Vec<u64>> = one.sound.iter().map(|r| rates(r).average).collect();
    let text = one.text.iter().filter_map(|r| rates(r).average).max();
    let average = own.average.zip(sound).map(|(own, sound)| {
        own.saturating_add(sound.into_iter().max().unwrap_or(0))
            .saturating_add(text.unwrap_or(0))
    });
    Ok((peak, average))
}

/// Every codec of a variant and of what plays beside it; `None` when one of them does not say its own, since a list of
/// some would be taken for all. Text says its own where it has one.
fn all_codecs(one: &Offered<'_>) -> Option<String> {
    let mut entries: Vec<String> = Vec::new();
    let required = core::iter::once(one.rendition).chain(one.sound.iter().copied());
    let mut lists = Vec::new();
    for rendition in required {
        lists.push(codecs(&rendition.format)?);
    }
    lists.extend(one.text.iter().filter_map(|r| codecs(&r.format)));
    for entry in lists.iter().flat_map(|list| list.split(',')) {
        let entry = quoted(entry.trim());
        if !entry.is_empty() && !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    Some(entries.join(","))
}

fn resolution(rendition: &Rendition) -> Option<(u64, u64)> {
    let of = |name| outlets::number_of(rendition, kind::PICTURE, name).filter(|size| *size > 0);
    Some((of(facts::WIDTH)?, of(facts::HEIGHT)?))
}

/// The master playlist of `item`: a variant for each rendition a player chooses among, and the groups beside them.
///
/// # Errors
///
/// Unsupported when no rendition is in a format HLS takes, or one a player chooses among says no bit rate.
pub fn master(item: &Item) -> Result<String, ProviderError> {
    let offered = outlets::offered(item, &TAKES);
    if offered.is_empty() {
        return Err(error::unsupported(
            "no rendition of this item is in a format HLS takes",
        ));
    }
    let mut sound = Groups {
        of: "AUDIO",
        prefix: "sound",
        groups: Vec::new(),
    };
    let mut text = Groups {
        of: "SUBTITLES",
        prefix: "text",
        groups: Vec::new(),
    };
    // A player told the size of some pictures and not of others takes the others for the smallest: all, or none.
    let pictured = offered
        .iter()
        .filter(|one| outlets::holds(one.rendition, kind::PICTURE))
        .all(|one| resolution(one.rendition).is_some());
    let mut variants = String::new();
    for one in &offered {
        let mut beside: Vec<Candidate> = Vec::new();
        if !one.sound.is_empty() {
            beside.extend(own_sound(one.rendition));
        }
        beside.extend(one.sound.iter().map(|r| candidate(item, r, kind::SOUND)));
        let sound_group = sound.keep(members(beside, true));
        let beside = one.text.iter().map(|r| candidate(item, r, kind::TEXT));
        let text_group = text.keep(members(beside.collect(), false));

        let (peak, average) = bandwidth(one)?;
        let _ = write!(variants, "#EXT-X-STREAM-INF:BANDWIDTH={peak}");
        if let Some(average) = average {
            let _ = write!(variants, ",AVERAGE-BANDWIDTH={average}");
        }
        if let Some(codecs) = all_codecs(one) {
            let _ = write!(variants, ",CODECS=\"{codecs}\"");
        }
        if let Some((width, height)) = resolution(one.rendition).filter(|_| pictured) {
            let _ = write!(variants, ",RESOLUTION={width}x{height}");
        }
        let rate = outlets::number_of(one.rendition, kind::PICTURE, facts::FRAME_RATE);
        if let Some(rate) = rate.filter(|rate| *rate > 0) {
            let _ = write!(variants, ",FRAME-RATE={}", seconds(rate));
        }
        if let Some(group) = sound_group {
            let _ = write!(variants, ",AUDIO=\"{group}\"");
        }
        if let Some(group) = text_group {
            let _ = write!(variants, ",SUBTITLES=\"{group}\"");
        }
        let _ = writeln!(
            variants,
            "\n{}/{ENTRY}{}",
            folder(&one.rendition.id),
            asked_with(item, one.rendition)
        );
    }
    let mut list = "#EXTM3U\n#EXT-X-VERSION:3\n".to_string();
    sound.write(&mut list);
    text.write(&mut list);
    list.push_str(&variants);
    Ok(list)
}

/// The longest a piece of any of these is said to be, in whole seconds, rounded up. Every playlist of an item says
/// the same.
fn target<'a>(cuts: impl Iterator<Item = &'a Pieces>) -> u64 {
    let longest = cuts
        .map(|pieces| {
            let listed = pieces.pieces.iter().map(|piece| piece.length_ms).max();
            let making = pieces.making.as_ref().map(|making| lasts(&making.parts));
            let held = pieces.even_ms.max(pieces.longest_ms);
            listed.max(making).max(held).unwrap_or(0)
        })
        .max()
        .unwrap_or(0);
    longest.div_ceil(1000).max(1)
}

/// How long these parts are together.
fn lasts(parts: &[Part]) -> u64 {
    parts
        .iter()
        .fold(0, |sum, part| sum.saturating_add(part.length_ms))
}

/// The longest a part is said to be, in milliseconds: what the host holds to, and no less than any listed.
pub(crate) fn part_target(pieces: &Pieces) -> u64 {
    let listed = pieces.pieces.iter().flat_map(|piece| &piece.parts);
    let making = pieces.making.iter().flat_map(|making| &making.parts);
    listed
        .chain(making)
        .map(|part| part.length_ms)
        .max()
        .max(pieces.part_ms)
        .unwrap_or(0)
        .max(1)
}

/// Whether a playlist of `pieces` is had in parts: a live item's, where the host has parts.
pub(crate) fn in_parts(item: &Item, pieces: &Pieces) -> bool {
    item.live && pieces.part_ms.is_some()
}

/// The time the pieces of `pieces` are dated from, in milliseconds since the Unix epoch. Renditions that are cut alike
/// are dated from one, the earliest of theirs, so that the same moment has the same date in each.
fn dated_from<'a>(pieces: &Pieces, others: impl Iterator<Item = &'a Pieces>) -> Option<i64> {
    let own = pieces.zero_unix_ms?;
    Some(
        others
            .filter(|other| cut_alike(&pieces.pieces, &other.pieces))
            .filter_map(|other| other.zero_unix_ms)
            .fold(own, i64::min),
    )
}

/// The parts of piece `number`, from its first.
fn write_parts(
    text: &mut String,
    number: u64,
    parts: &[Part],
    (prefix, extension, asked): (&str, &str, &str),
) {
    for (at, part) in (0..=u32::MAX).zip(parts) {
        let name = outlets::file_name(File::Part(number, at), extension);
        let begins = if part.begins { ",INDEPENDENT=YES" } else { "" };
        let _ = writeln!(
            text,
            "#EXT-X-PART:DURATION={},URI=\"{prefix}{name}{asked}\"{begins}",
            seconds(part.length_ms)
        );
    }
}

/// What another rendition's playlist has last, for a player moving to it (`EXT-X-RENDITION-REPORT`).
fn report(text: &mut String, item: &Item, rendition: &Rendition, pieces: &Pieces) {
    let making = pieces.making.as_ref().filter(|m| !m.parts.is_empty());
    let (number, parts) = match (making, pieces.pieces.last()) {
        (Some(Making { number, parts, .. }), _) => (*number, parts.len()),
        (None, Some(last)) => (last.number, last.parts.len()),
        (None, None) => return,
    };
    let _ = write!(
        text,
        "#EXT-X-RENDITION-REPORT:URI=\"../{}/{ENTRY}{}\",LAST-MSN={number}",
        folder(&rendition.id),
        asked_with(item, rendition)
    );
    if let Some(last) = parts.checked_sub(1) {
        let _ = write!(text, ",LAST-PART={last}");
    }
    text.push('\n');
}

/// The media playlist of the rendition `id` of `item`. `cuts` holds the pieces of every rendition [`listed`]: its own,
/// and the others' for what all the playlists of an item have to agree on.
///
/// Its names are those below the folder the playlist is in, or below the item where the item has one rendition alone,
/// whose playlist is the entry itself. `None` for a rendition that is not listed, or whose pieces `cuts` lacks.
pub fn playlist(item: &Item, id: &str, cuts: &Cuts) -> Option<String> {
    let listed = listed(item);
    let rendition = *listed.iter().find(|r| r.id == id)?;
    let pieces = cuts.get(id)?;
    let others = || listed.iter().filter_map(|r| cuts.get(&r.id));
    let extension = outlets::extension(&essence(&rendition.format))?;
    let prefix = match listed.len() {
        1 => format!("{}/", folder(id)),
        _ => String::new(),
    };
    let asked = asked_with(item, rendition);
    let named = (prefix.as_str(), extension, asked.as_str());

    let parts = in_parts(item, pieces);
    let ended = !item.live || pieces.ended;
    let target = target(others());
    let making = pieces.making.as_ref().filter(|_| parts && !ended);
    let independent = outlets::whole_start(rendition)
        && pieces
            .pieces
            .iter()
            .map(|piece| &piece.parts[..])
            .chain(making.map(|making| &making.parts[..]))
            .all(|parts| parts.first().is_none_or(|part| part.begins));

    let version = if parts {
        9
    } else if outlets::has_start(extension) {
        7
    } else {
        3
    };
    let mut text = format!("#EXTM3U\n#EXT-X-VERSION:{version}\n");
    if independent {
        text.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
    }
    let _ = writeln!(text, "#EXT-X-TARGETDURATION:{target}");
    if parts {
        let part = part_target(pieces);
        let _ = writeln!(
            text,
            "#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK={}\n#EXT-X-PART-INF:PART-TARGET={}",
            seconds(part.saturating_mul(3)),
            seconds(part)
        );
    }
    let first = pieces.pieces.first().map(|piece| piece.number);
    let first = first.or(making.map(|making| making.number)).unwrap_or(0);
    let _ = writeln!(text, "#EXT-X-MEDIA-SEQUENCE:{first}");
    // The discontinuities that left a live list, for a player to tell those it still has apart.
    if let Some(jumps) = pieces.jumps.filter(|jumps| item.live && *jumps > 0) {
        let _ = writeln!(text, "#EXT-X-DISCONTINUITY-SEQUENCE:{jumps}");
    }
    if !item.live {
        text.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");
    }
    if outlets::has_start(extension) {
        let name = outlets::file_name(File::Start, extension);
        let _ = writeln!(text, "#EXT-X-MAP:URI=\"{prefix}{name}{asked}\"");
    }

    // One zero is known, the newest clock's: pieces from before it last began again have no date.
    let jumped = making_jumped(pieces);
    let zero = dated_from(pieces, others()).filter(|_| item.live && !jumped);
    let dated = pieces
        .pieces
        .iter()
        .rposition(|piece| piece.jumped)
        .unwrap_or(0);
    // Parts are listed of pieces within three target durations of the end.
    let mut after = making.map_or(0, |making| lasts(&making.parts));
    let mut recent = pieces.pieces.len();
    while recent > 0 && after < target.saturating_mul(3000) {
        recent -= 1;
        after = after.saturating_add(pieces.pieces[recent].length_ms);
    }
    for (at, piece) in pieces.pieces.iter().enumerate() {
        if piece.jumped {
            text.push_str("#EXT-X-DISCONTINUITY\n");
        }
        if let Some(zero) = zero.filter(|_| at >= dated) {
            let at = zero.saturating_add_unsigned(piece.start_ms);
            let _ = writeln!(text, "#EXT-X-PROGRAM-DATE-TIME:{}", moment(at));
        }
        if parts && at >= recent {
            write_parts(&mut text, piece.number, &piece.parts, named);
        }
        let name = outlets::file_name(File::Piece(piece.number), extension);
        let _ = writeln!(
            text,
            "#EXTINF:{},\n{prefix}{name}{asked}",
            seconds(piece.length_ms)
        );
    }

    if parts && !ended {
        // The part being made as far as it has got, and the one that comes next, to be asked for before it exists.
        let next = pieces
            .pieces
            .last()
            .map_or(0, |p| p.number.saturating_add(1));
        let (hinted, part) = match making {
            Some(making) => {
                if jumped && !making.parts.is_empty() {
                    text.push_str("#EXT-X-DISCONTINUITY\n");
                }
                write_parts(&mut text, making.number, &making.parts, named);
                if making.full {
                    (making.number.saturating_add(1), 0)
                } else {
                    let made = u32::try_from(making.parts.len()).unwrap_or(u32::MAX);
                    (making.number, made)
                }
            }
            None => (next, 0),
        };
        let name = outlets::file_name(File::Part(hinted, part), extension);
        let _ = writeln!(
            text,
            "#EXT-X-PRELOAD-HINT:TYPE=PART,URI=\"{prefix}{name}{asked}\""
        );
        for other in listed.iter().filter(|other| other.id != rendition.id) {
            let cut = cuts.get(&other.id);
            if let Some(cut) = cut.filter(|cut| in_parts(item, cut) && !cut.ended) {
                report(&mut text, item, other, cut);
            }
        }
    }
    if ended {
        text.push_str("#EXT-X-ENDLIST\n");
    }
    Some(text)
}
