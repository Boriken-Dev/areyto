//! What the engines at hand can make of an item, as the plain [`Way`]s the core compares with what a client takes.
//!
//! Every way is a stream in segments a playlist lists: the picture handed on as it is or encoded, the sound likewise.
//! [`cibucan_media::plan::plan`] says whether an engine makes it and what changes. A way is named by a short text
//! ([`Recipe`]) that is read back and planned again when a segment is asked for, so nothing a request holds is taken
//! for more than a choice among what the item's own plan offers.

use areyto_api::codecs;
use areyto_api::guatiao::FromValue;
use areyto_api::playback::{self, PlaybackAsk, how};
use areyto_api::shape::{self, Track, detail};
use areyto_core::Item;
use areyto_core::playback::{Chosen, Way, Ways, format_takes};
use cibucan_kit::segment;
use cibucan_kit::slice::Places;
use cibucan_media::formats::{codec, family_of, tag_of};
use cibucan_media::limits::{self, Limits, property};
use cibucan_media::plan::{self, Accept, Request, change};
use cibucan_media::{Abilities, Media, Spec, StreamSpec};

/// The format of a playlist.
pub const PLAYLIST: &str = "application/vnd.apple.mpegurl";
/// The format of a segment.
pub const SEGMENT: &str = "video/mp2t";

/// The picture codecs a segment carries as they are.
const PICTURES: [&str; 3] = [codec::H264, codec::HEVC, codec::MPEG2];
/// The sound codecs a segment carries as they are.
const SOUNDS: [&str; 5] = [codec::AAC, codec::MP3, codec::AC3, codec::EAC3, codec::MP2];

/// The limits a way may be held to, each with the letter it is written with.
const LIMITS: [(char, &str); 6] = [
    ('w', limits::MAX_WIDTH),
    ('h', limits::MAX_HEIGHT),
    ('e', limits::MAX_EDGE),
    ('r', limits::MAX_RATE_KBPS),
    ('f', limits::MAX_FRAME_RATE),
    ('c', limits::MAX_CHANNELS),
];

/// What is known of an item's file beyond what the catalog holds, read from its index alone.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The container it is, as an engine is told it.
    pub container: &'static str,
    /// Where it can be begun.
    pub places: Places,
    /// Its size in bytes.
    pub size: u64,
}

/// What is done with one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    /// Its place among the item's tracks of its kind.
    pub track: u32,
    /// Whether it is encoded again.
    pub encoded: bool,
}

/// A way in a short text: `v0copy-a1aac-c2` is the first picture as it is and the second sound as AAC in at most two
/// channels; `v0h264-a0copy-h720-r3000` the picture encoded to at most 720 lines at 3,000 kilobits a second.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recipe {
    /// The picture; none for sound alone.
    pub picture: Option<Taken>,
    /// The sound.
    pub sound: Option<Taken>,
    /// What it is held to.
    pub limits: Limits,
}

/// The longest text a way is.
const LONGEST: usize = 96;

impl core::fmt::Display for Recipe {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut parts = Vec::new();
        for (letter, taken, codec) in [('v', self.picture, "h264"), ('a', self.sound, "aac")] {
            if let Some(taken) = taken {
                let how = if taken.encoded { codec } else { "copy" };
                parts.push(format!("{letter}{}{how}", taken.track));
            }
        }
        for (letter, name) in LIMITS {
            if let Some(most) = self.limits.get(name) {
                parts.push(format!("{letter}{most}"));
            }
        }
        f.write_str(&parts.join("-"))
    }
}

impl Recipe {
    /// Reads one back; `None` for text no recipe is written as.
    pub fn parse(text: &str) -> Option<Recipe> {
        if text.len() > LONGEST {
            return None;
        }
        let mut recipe = Recipe::default();
        for part in text.split('-') {
            let letter = part.chars().next()?;
            let rest = part.get(1..)?;
            if let Some((_, name)) = LIMITS.iter().find(|(l, _)| *l == letter) {
                recipe.limits.set(name, rest.parse().ok()?);
                continue;
            }
            let digits = rest.find(|c: char| !c.is_ascii_digit())?;
            let taken = Taken {
                track: rest[..digits].parse().ok()?,
                encoded: match (letter, &rest[digits..]) {
                    ('v' | 'a', "copy") => false,
                    ('v', "h264") | ('a', "aac") => true,
                    _ => return None,
                },
            };
            match letter {
                'v' => recipe.picture = Some(taken),
                _ => recipe.sound = Some(taken),
            }
        }
        // One way has one name: what is cached under it, and compared with the plan, is written the same.
        (recipe.to_string() == text).then_some(recipe)
    }
}

/// A way with what makes it.
#[derive(Debug, Clone)]
pub struct Made {
    /// The way, as the core is told it.
    pub way: Way,
    /// What the engine is opened with, but for where it begins.
    pub spec: Spec,
    /// The engine, by its place among those asked.
    pub engine: usize,
    /// The engine's ability.
    pub ability: usize,
    /// Each segment's time and length, in milliseconds.
    pub segments: Vec<(u64, u64)>,
    /// Whether pictures are handed on, and segments begin where the file has a place to begin at.
    pub handed_on: bool,
}

fn number(track: &Track, key: &str) -> Option<f64> {
    f64::from_value(track.detail.get(key)?)
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.0)
}

fn whole(track: &Track, key: &str) -> Option<u64> {
    number(track, key).map(|n| n.round() as u64)
}

/// The codec of `track` in the planner's words; `None` for one it does not know.
fn family(track: &Track) -> Option<String> {
    // The name says more than the `codecs` parameter: one of those stands for every layer of MPEG sound.
    let named = match track.codec.as_deref().unwrap_or_default() {
        "mpeg1" => codec::MPEG1.to_string(),
        "mpeg2" => codec::MPEG2.to_string(),
        "wmv3" => codec::VC1.to_string(),
        "pcm_float" => codec::PCM.to_string(),
        "" => track
            .detail
            .get(detail::CODECS)
            .and_then(|v| String::from_value(v).ok())
            .map(|codecs| family_of(&codecs))?,
        other => family_of(other),
    };
    cibucan_media::formats::medium_of(&named).map(|_| named)
}

/// A codec's name for a person.
fn shown(name: &str) -> String {
    match name {
        "ac3" => "AC-3".to_string(),
        "eac3" => "E-AC-3".to_string(),
        codec::MPEG1 => "MPEG-1".to_string(),
        codec::MPEG2 => "MPEG-2".to_string(),
        other => codecs::shown(other).map_or_else(|| other.to_uppercase(), str::to_string),
    }
}

fn of_kind<'a>(item: &'a Item, kind: &str, at: Option<u32>) -> Option<&'a Track> {
    let stream = item.shape.stream.as_ref()?;
    stream
        .tracks
        .iter()
        .filter(|t| t.kind == kind)
        .nth(at? as usize)
}

/// How long `item` runs, in milliseconds.
fn duration(item: &Item, facts: &Facts) -> Option<u64> {
    item.shape
        .stream
        .as_ref()
        .and_then(|s| s.duration_ms)
        .or(facts.places.duration_ms)
        .filter(|ms| *ms > 0)
}

/// The rate of the whole file, in kilobits a second.
fn rate_kbps(item: &Item, facts: &Facts) -> Option<u64> {
    // Bits over milliseconds are kilobits over seconds.
    facts
        .size
        .saturating_mul(8)
        .checked_div(duration(item, facts)?)
}

/// H.264's `codecs` entry for an encoded picture: High, at the level its size and rate need, so what a client says it
/// plays is held against no less than it is given.
fn encoded_codecs(width: u64, height: u64, thousandths: u64) -> String {
    let blocks = width.div_ceil(16) * height.div_ceil(16);
    let a_second = blocks.saturating_mul(thousandths.max(1_000)) / 1_000;
    // The largest picture and the most blocks a second of a level, H.264 table A-1.
    let level = [
        (3_600, 108_000, 0x1f),
        (8_192, 245_760, 0x28),
        (8_704, 522_240, 0x2a),
        (36_864, 983_040, 0x33),
    ]
    .into_iter()
    .find(|(picture, second, _)| blocks <= *picture && a_second <= *second)
    .map_or(0x34, |(_, _, level)| level);
    format!("avc1.6400{level:02x}")
}

/// The most a picture encoded again only to change how it is coded takes, in kilobits a second.
fn same_again(height: u64) -> u64 {
    match height {
        0..=480 => 2_500,
        481..=720 => 5_000,
        721..=1080 => 10_000,
        _ => 25_000,
    }
}

/// Plans `recipe` over `item` with `engines`. `None` when it is not a way the item has: a track it lacks, a codec a
/// segment does not carry, a file that cannot be begun part of the way through, an engine that makes no such thing.
pub fn make(item: &Item, facts: &Facts, engines: &[Abilities], recipe: &Recipe) -> Option<Made> {
    let picture = of_kind(item, shape::track::VIDEO, recipe.picture.map(|p| p.track));
    let sound = of_kind(item, shape::track::AUDIO, recipe.sound.map(|s| s.track));
    if picture.is_some() != recipe.picture.is_some()
        || sound.is_some() != recipe.sound.is_some()
        || (picture.is_none() && sound.is_none())
    {
        return None;
    }
    // Sound is only ever encoded in one or two channels, and nothing smaller than this is a picture or a rate.
    let mixed = recipe.sound.is_some_and(|s| s.encoded)
        && recipe.limits.get(limits::MAX_CHANNELS).is_none()
        && sound
            .and_then(|track| whole(track, detail::CHANNELS))
            .is_none_or(|channels| channels > 2);
    let too_small = LIMITS.iter().any(|(letter, name)| {
        let least = match letter {
            'c' => 1,
            'f' => 1_000,
            _ => 16,
        };
        recipe.limits.get(name).is_some_and(|most| most < least)
    });
    if mixed || too_small {
        return None;
    }
    let duration_ms = duration(item, facts)?;
    let handed_on = recipe.picture.is_some_and(|p| !p.encoded);
    if handed_on && facts.places.begins_ms.is_empty() {
        return None;
    }

    let mut properties = Limits::new();
    let mut have = Vec::new();
    let mut want = Vec::new();
    if let (Some(track), Some(taken)) = (picture, recipe.picture) {
        let is = family(track)?;
        if !taken.encoded && !PICTURES.contains(&is.as_str()) {
            return None;
        }
        for (key, name) in [
            (detail::WIDTH, property::WIDTH),
            (detail::HEIGHT, property::HEIGHT),
        ] {
            if let Some(value) = whole(track, key) {
                properties.set(name, value);
            }
        }
        if let Some(rate) = number(track, detail::FRAME_RATE) {
            properties.set(property::FRAME_RATE, (rate * 1_000.0).round() as u64);
        }
        if let Some(interlaced) = track
            .detail
            .get(detail::INTERLACED)
            .and_then(|v| bool::from_value(v).ok())
        {
            properties.set(property::INTERLACED, u64::from(interlaced));
        }
        have.push(tag_of(&is));
        want.push(tag_of(if taken.encoded { codec::H264 } else { &is }));
    }
    if let (Some(track), Some(taken)) = (sound, recipe.sound) {
        let is = family(track)?;
        if !taken.encoded && !SOUNDS.contains(&is.as_str()) {
            return None;
        }
        for (key, name) in [
            (detail::CHANNELS, property::CHANNELS),
            (detail::SAMPLE_RATE, property::SAMPLE_RATE),
        ] {
            if let Some(value) = whole(track, key) {
                properties.set(name, value);
            }
        }
        have.push(tag_of(&is));
        want.push(tag_of(if taken.encoded { codec::AAC } else { &is }));
    }
    let with =
        |essence: &str, tags: &[String]| format!("{essence}; codecs=\"{}\"", tags.join(", "));
    let ways = plan::plan(&Request {
        input: Media {
            format: with(facts.container, &have),
            properties,
        },
        accepts: vec![Accept {
            format: with(SEGMENT, &want),
            limits: recipe.limits.clone(),
        }],
        limits: Limits::new(),
        engines: engines.to_vec(),
    })
    .ok()?;
    let found = plan::first_conversion(&ways)?;
    let mut spec = found.spec.clone()?;

    // What is encoded is what the plan says; a recipe that says otherwise is not this item's.
    let changed = |what: &str| found.changes.iter().any(|c| c.what == what);
    let held = |name: &&str| spec.limits.get(name).is_some();
    let picture_coded = changed(change::PICTURE)
        || [
            limits::MAX_WIDTH,
            limits::MAX_HEIGHT,
            limits::MAX_EDGE,
            limits::MAX_FRAME_RATE,
            limits::MAX_RATE_KBPS,
        ]
        .iter()
        .any(held);
    let sound_coded = changed(change::SOUND) || held(&limits::MAX_CHANNELS);
    if recipe.picture.is_some_and(|p| p.encoded != picture_coded)
        || recipe.sound.is_some_and(|s| s.encoded != sound_coded)
    {
        return None;
    }
    let recipe = Recipe {
        limits: spec.limits.clone(),
        ..recipe.clone()
    };
    spec.stream = Some(StreamSpec {
        keep_clock: Some(true),
        // An item is all there: its encoder may look ahead, which is faster.
        whole: Some(true),
        picture_track: recipe.picture.map(|p| p.track),
        sound_track: recipe.sound.map(|s| s.track),
        ..spec.stream.unwrap_or_default()
    });

    let out = &found.output.properties;
    let small = |name: &str| out.get(name).and_then(|n| u32::try_from(n).ok());
    let (width, height) = (small(property::WIDTH), small(property::HEIGHT));
    let mut tags = Vec::new();
    if let (Some(track), Some(taken)) = (picture, recipe.picture) {
        tags.push(match taken.encoded {
            true => encoded_codecs(
                width.map_or(1_920, u64::from),
                height.map_or(1_080, u64::from),
                out.get(property::FRAME_RATE).unwrap_or(30_000),
            ),
            false => own_codecs(track)?,
        });
    }
    if let (Some(track), Some(taken)) = (sound, recipe.sound) {
        tags.push(match taken.encoded {
            true => tag_of(codec::AAC),
            false => own_codecs(track)?,
        });
    }
    let way = Way {
        id: recipe.to_string(),
        how: match picture_coded || sound_coded {
            true => how::CONVERTED,
            false => how::CONTAINER,
        }
        .to_string(),
        format: format!("{PLAYLIST}; codecs=\"{}\"", tags.join(",")),
        changes: words(picture, sound, &recipe, found),
        limits: playback::Limits {
            max_width: width,
            max_height: height,
            max_edge: width.zip(height).map(|(w, h)| w.max(h)),
            max_rate_kbps: match picture_coded {
                true => spec.limits.get(limits::MAX_RATE_KBPS),
                false => rate_kbps(item, facts).filter(|_| picture.is_some()),
            },
            max_frame_rate: out.get(property::FRAME_RATE).map(|n| n as f64 / 1_000.0),
            max_channels: small(property::CHANNELS),
        },
        last: false,
    };
    Some(Made {
        way,
        spec,
        engine: found.engine? as usize,
        ability: found.ability? as usize,
        segments: match handed_on {
            true => segment::segments_at(&facts.places.begins_ms, duration_ms),
            false => segment::segments_of(duration_ms),
        },
        handed_on,
    })
}

/// A track's own `codecs` entry, else its codec's bare one.
fn own_codecs(track: &Track) -> Option<String> {
    track
        .detail
        .get(detail::CODECS)
        .and_then(|v| String::from_value(v).ok())
        .or_else(|| family(track).map(|family| tag_of(&family)))
}

/// What a way changes, for a person.
fn words(
    picture: Option<&Track>,
    sound: Option<&Track>,
    recipe: &Recipe,
    found: &plan::Way,
) -> Vec<String> {
    let mut words = Vec::new();
    let name = |track: &Track| {
        let codec = track.codec.clone().or_else(|| family(track));
        shown(&codec.unwrap_or_default())
    };
    if let (Some(track), Some(Taken { encoded: true, .. })) = (picture, recipe.picture) {
        words.push(format!("picture converted from {} to H.264", name(track)));
        if found.changes.iter().any(|c| c.what == change::DEINTERLACE) {
            words.push("picture deinterlaced".to_string());
        }
        let out = &found.output.properties;
        if let (Some(from), Some(to)) = (whole(track, detail::HEIGHT), out.get(property::HEIGHT))
            && to < from
        {
            words.push(format!("picture made smaller, from {from} lines to {to}"));
        }
        if let Some(rate) = recipe.limits.get(limits::MAX_RATE_KBPS) {
            words.push(format!("held to {rate} kilobits a second"));
        }
    }
    if let (Some(track), Some(Taken { encoded: true, .. })) = (sound, recipe.sound) {
        words.push(format!("sound converted from {} to AAC", name(track)));
        if let (Some(from), Some(most)) = (
            whole(track, detail::CHANNELS),
            recipe.limits.get(limits::MAX_CHANNELS),
        ) && from > most
        {
            let said = |n: u64| codecs::channels(u32::try_from(n).unwrap_or(u32::MAX));
            words.push(format!(
                "sound mixed from {} to {}",
                said(from).to_lowercase(),
                said(most).to_lowercase()
            ));
        }
    }
    if words.is_empty() {
        words.push("put in another container, nothing converted".to_string());
    }
    words
}

/// The limits a client asks of a way: those it takes a playlist under, over those for everything.
fn asked_limits(ask: &PlaybackAsk) -> playback::Limits {
    ask.takes
        .iter()
        .find(|take| format_takes(take.format.split(';').next().unwrap_or_default(), PLAYLIST))
        .map_or_else(|| ask.limits.clone(), |take| take.limits.over(&ask.limits))
}

/// Whether `item` is one films and sound are converted from: it has a picture or a sound track, or nothing is known
/// of its tracks and its format says it should have one.
pub fn concerns(item: &Item) -> bool {
    let Some(stream) = &item.shape.stream else {
        return false;
    };
    let ours = |t: &Track| t.kind == shape::track::VIDEO || t.kind == shape::track::AUDIO;
    let format = item.format.as_deref().unwrap_or_default();
    match stream.tracks.is_empty() {
        true => format.starts_with("video/") || format.starts_with("audio/"),
        false => stream.tracks.iter().any(ours),
    }
}

/// Why nothing is made of `item` before its file is looked at; `None` when it may be.
pub fn unknown(item: &Item, chosen: Chosen) -> Option<String> {
    let known = item
        .shape
        .stream
        .as_ref()
        .is_some_and(|s| !s.tracks.is_empty());
    if !known {
        return Some(
            "nothing is known of its tracks, which a scan has not read, so nothing is converted"
                .to_string(),
        );
    }
    for (kind, at, said) in [
        (shape::track::VIDEO, chosen.picture, "picture"),
        (shape::track::AUDIO, chosen.sound, "sound"),
    ] {
        if let Some(track) = of_kind(item, kind, at)
            && family(track).is_none()
        {
            let codec = track.codec.as_deref().unwrap_or("a codec nobody named");
            return Some(format!(
                "its {said} is in {}, which is not converted here",
                shown(codec)
            ));
        }
    }
    None
}

/// Every way `engines` can give `item`, of its `chosen` tracks, to a client that asks `ask`: its container changed,
/// its sound alone converted, its picture converted, each held to what is asked only where it is encoded.
pub fn offered(
    item: &Item,
    facts: &Facts,
    engines: &[Abilities],
    chosen: Chosen,
    ask: &PlaybackAsk,
) -> Ways {
    let asked = asked_limits(ask);
    let mut picture_limits = Limits::new();
    for (name, value) in [
        (limits::MAX_WIDTH, asked.max_width.map(u64::from)),
        (limits::MAX_HEIGHT, asked.max_height.map(u64::from)),
        (limits::MAX_EDGE, asked.max_edge.map(u64::from)),
        (limits::MAX_RATE_KBPS, asked.max_rate_kbps),
        (
            limits::MAX_FRAME_RATE,
            asked.max_frame_rate.map(|n| (n * 1_000.0).round() as u64),
        ),
    ] {
        if let Some(value) = value.filter(|v| *v > 0) {
            picture_limits.set(name, value);
        }
    }
    let channels = asked.max_channels.map_or(2, |most| most.clamp(1, 2));
    let mut out = Ways {
        rate_kbps: rate_kbps(item, facts),
        ..Ways::default()
    };
    let mut push = |made: Option<Made>, last: bool| -> bool {
        let Some(made) = made else { return false };
        if !out.ways.iter().any(|way| way.id == made.way.id) {
            out.ways.push(Way { last, ..made.way });
        }
        true
    };
    let encodings: &[bool] = match chosen.picture {
        Some(_) => &[false, true],
        None => &[false],
    };
    for &picture in encodings {
        for sound in [false, true] {
            let taken = |at: Option<u32>, encoded| at.map(|track| Taken { track, encoded });
            let mut limits = match picture {
                true => picture_limits.clone(),
                false => Limits::new(),
            };
            if sound {
                limits.set(limits::MAX_CHANNELS, u64::from(channels));
            }
            let mut recipe = Recipe {
                picture: taken(chosen.picture, picture),
                sound: taken(chosen.sound, sound),
                limits,
            };
            if push(make(item, facts, engines, &recipe), false) || !picture {
                continue;
            }
            // The picture is H.264 already and within what is asked: encoding it again is for a client that plays
            // none of it as it is (its profile, its level), and for a file with no known place to begin at.
            let height = of_kind(item, shape::track::VIDEO, chosen.picture)
                .and_then(|track| whole(track, detail::HEIGHT));
            recipe
                .limits
                .set(limits::MAX_RATE_KBPS, same_again(height.unwrap_or(1_080)));
            push(make(item, facts, engines, &recipe), true);
        }
    }
    if out.ways.is_empty() {
        out.why = Some(match duration(item, facts) {
            None => "how long it runs is not known, so nothing is converted".to_string(),
            Some(_) => "no converter here makes another form of it".to_string(),
        });
    }
    out
}

#[cfg(test)]
mod tests;
