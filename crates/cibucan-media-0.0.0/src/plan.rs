//! Every way a client can have an item, best first.
//!
//! [`plan`] compares what the item is with what the client takes, and keeps **only the differences**. For each format
//! the client takes, in its order of liking, and each ability that could make it, it names what would change, one
//! thing at a time, and what would come out:
//!
//! | route | when |
//! | --- | --- |
//! | `original` | nothing changes: the item as it is |
//! | `container` | only the format around the tracks changes: they are copied into another |
//! | `converted` | a track is coded again: another codec, a limit, a picture deinterlaced |
//!
//! The original is always in the answer, marked [`Way::accepted`] when the client said it takes it, so a client may
//! ask for it anyway. A limit the original already meets changes nothing; a limit on a medium the item does not have
//! (a picture's width, for sound alone) does not apply; a limit on something the item does not declare is enforced
//! rather than assumed met. Ways are ordered by: taken by the client, fewest changes, nothing coded again, the
//! client's liking, hardware over software for the same output, then cost.
//!
//! A format that lists no codecs and implies none (`image/png`) is its own codec: its one track changes when the
//! format does. An ability that lists no codecs in its `to` is a repackager when it is `lossless`, and otherwise
//! writes its own format's one codec (a picture resizer's `image/jpeg`).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;

use guatiao::{FromValue, Map, Schema, ToValue};

use crate::formats::{Format, medium};
use crate::limits::{self, Limits, property};
use crate::models::{Abilities, Ability, Media, Spec, StreamInfo, StreamSpec};
use crate::{device_kind, downmix};

/// The routes a [`Way`] takes.
pub mod route {
    /// Nothing changes.
    pub const ORIGINAL: &str = "original";
    /// The tracks are copied into another format.
    pub const CONTAINER: &str = "container";
    /// A track is coded again.
    pub const CONVERTED: &str = "converted";
}

/// What a [`Change`] changes, beside the limits, which it names by their own names.
pub mod change {
    /// The format around the tracks, or a whole item's format.
    pub const FORMAT: &str = "format";
    /// The picture's codec.
    pub const PICTURE: &str = "picture";
    /// The sound's codec.
    pub const SOUND: &str = "sound";
    /// An interlaced picture made progressive.
    pub const DEINTERLACE: &str = "deinterlace";
}

/// One format a client takes, with the limits it takes it under.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Accept {
    /// The format, with the codecs it takes in it; a pattern is allowed (`image/*`). No codecs listed for a medium:
    /// any of it.
    pub format: String,
    /// What it takes the format under.
    #[map(default)]
    pub limits: Limits,
}

/// What [`plan`] is asked.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Request {
    /// What the item is.
    pub input: Media,
    /// What the client takes, in its order of liking.
    pub accepts: Vec<Accept>,
    /// The limits asked for besides the client's: a person's choice, a link's width.
    #[map(default)]
    pub limits: Limits,
    /// What each engine at hand can do.
    #[map(default)]
    pub engines: Vec<Abilities>,
}

/// One thing that changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Change {
    /// What: [`change`], or a limit's name.
    pub what: String,
    /// What it was, when known.
    pub from: Option<String>,
    /// What it becomes.
    pub to: Option<String>,
}

/// One way the client can have the item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Way {
    /// [`route`].
    pub route: String,
    /// Whether the client said it takes what comes out. Only the original may be in the answer without.
    pub accepted: bool,
    /// What comes out.
    pub output: Media,
    /// What changes, one thing at a time; empty for the original.
    #[map(default)]
    pub changes: Vec<Change>,
    /// The engine that makes it, by its place in [`Request::engines`].
    pub engine: Option<u32>,
    /// The ability of that engine, by its place.
    pub ability: Option<u32>,
    /// The device it runs on, when the ability lists devices.
    pub device: Option<String>,
    /// Whether that device is hardware.
    #[map(default)]
    pub hardware: bool,
    /// Whether nothing is coded again.
    #[map(default)]
    pub lossless: bool,
    /// The ability's cost.
    #[map(default)]
    pub cost: f32,
    /// What to open the engine with; absent for the original.
    pub spec: Option<Spec>,
}

/// Why a request cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlanError {
    /// The item's format does not read as one.
    InputFormat,
    /// An accepted format does not read as one; its place in the list.
    AcceptedFormat(usize),
    /// A limit nobody knows: not well known, and no ability holds an output to it.
    UnknownLimit(String),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::InputFormat => f.write_str("the item's format is not `type/subtype`"),
            PlanError::AcceptedFormat(at) => {
                write!(f, "accepted format {at} is not `type/subtype`")
            }
            PlanError::UnknownLimit(name) => f.write_str(&crate::unknown_limit(name)),
        }
    }
}

impl core::error::Error for PlanError {}

/// One track of an item: its medium and its codec, which for a format that names none is the format itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Track {
    medium: String,
    codec: Option<String>,
    /// The codec is the format's own essence.
    by_format: bool,
}

/// The tracks of an item of `format`.
fn tracks_of(format: &Format) -> Vec<Track> {
    let codecs = format.codecs_or_implied();
    let first_of = |of: &str| {
        codecs
            .iter()
            .find(|family| crate::formats::medium_of(family) == Some(of))
            .cloned()
    };
    let track = |of: &str, codec: Option<String>| Track {
        medium: of.to_string(),
        codec,
        by_format: false,
    };
    match format.top() {
        "video" | "audio" if !codecs.is_empty() => {
            let mut tracks = Vec::new();
            if let Some(codec) = first_of(medium::PICTURE) {
                tracks.push(track(medium::PICTURE, Some(codec)));
            }
            if let Some(codec) = first_of(medium::SOUND) {
                tracks.push(track(medium::SOUND, Some(codec)));
            }
            tracks
        }
        // Codecs nobody said: a picture, and sound, are taken to be there, coded in what nobody knows.
        "video" => alloc::vec![track(medium::PICTURE, None), track(medium::SOUND, None)],
        "audio" => alloc::vec![track(medium::SOUND, None)],
        top => {
            let of = if top == "image" { medium::PICTURE } else { top };
            alloc::vec![Track {
                medium: of.to_string(),
                codec: Some(format.essence().to_string()),
                by_format: true,
            }]
        }
    }
}

/// A limit's value as the item has it: the larger of two for `max_edge`, 100 for an unknown quality (an original's),
/// the property named after it for a limit that is not well known (`max_pages` is measured on `pages`).
fn measured(name: &str, properties: &Limits) -> Option<u64> {
    match limits::measure(name) {
        Some(measure) if name == limits::QUALITY => {
            Some(properties.get(measure.properties[0]).unwrap_or(100))
        }
        Some(measure) => {
            let mut most = None;
            for property in measure.properties {
                let value = properties.get(property)?;
                most = Some(most.map_or(value, |have: u64| have.max(value)));
            }
            most
        }
        None => properties.get(name.strip_prefix("max_").unwrap_or(name)),
    }
}

/// The medium a limit is held on: its own, or for one of the whole item the picture where there is one.
fn medium_held(name: &str, tracks: &[Track]) -> Option<String> {
    match limits::measure(name).and_then(|measure| measure.medium) {
        Some(of) => tracks
            .iter()
            .any(|track| track.medium == of)
            .then(|| of.to_string()),
        None => tracks
            .iter()
            .find(|track| track.medium == medium::PICTURE)
            .or_else(|| tracks.first())
            .map(|track| track.medium.clone()),
    }
}

/// The limits of `limits` the item does not meet, each with the medium it is held on. A limit on a medium the item
/// does not have is not there.
fn unmet(limits: &Limits, input: &Media, tracks: &[Track]) -> Vec<(String, u64, String)> {
    limits
        .iter()
        .filter_map(|(name, value)| {
            let held_on = medium_held(name, tracks)?;
            let met = measured(name, &input.properties).is_some_and(|have| have <= value);
            (!met).then(|| (name.to_string(), value, held_on))
        })
        .collect()
}

/// What `properties` become under the limits that change them. A moving picture's sides are made even, as its
/// encoders require; a still picture's are not.
fn shaped(
    properties: &Limits,
    unmet: &[(String, u64, String)],
    deinterlaced: bool,
    moving: bool,
) -> Limits {
    let mut out = properties.clone();
    let limit = |name: &str| unmet.iter().find(|(n, _, _)| n == name).map(|(_, v, _)| *v);
    if let (Some(width), Some(height)) = (
        properties.get(property::WIDTH),
        properties.get(property::HEIGHT),
    ) && width > 0
        && height > 0
    {
        // The scale as a fraction, so a side held to a limit comes out exactly at it.
        let mut by: (u128, u128) = (1, 1);
        let mut within = |most: Option<u64>, side: u64| {
            if let Some(most) = most
                && u128::from(most) * by.1 < u128::from(side) * by.0
            {
                by = (u128::from(most), u128::from(side));
            }
        };
        within(limit(limits::MAX_WIDTH), width);
        within(limit(limits::MAX_HEIGHT), height);
        within(limit(limits::MAX_EDGE), width.max(height));
        if by.0 < by.1 {
            let even = |side: u64| {
                let scaled = u128::from(side) * by.0 / by.1;
                let step = if moving { 2 } else { 1 };
                u64::try_from(scaled / step).unwrap_or(u64::MAX).max(1)
                    * u64::try_from(step).unwrap_or(1)
            };
            out.set(property::WIDTH, even(width));
            out.set(property::HEIGHT, even(height));
        }
    }
    let lower = |out: &mut Limits, property: &str, name: &str| {
        if let (Some(have), Some(most)) = (properties.get(property), limit(name)) {
            out.set(property, have.min(most));
        }
    };
    lower(&mut out, property::FRAME_RATE, limits::MAX_FRAME_RATE);
    lower(&mut out, property::CHANNELS, limits::MAX_CHANNELS);
    lower(&mut out, property::SAMPLE_RATE, limits::MAX_SAMPLE_RATE);
    if let Some(most) = limit(limits::MAX_RATE_KBPS) {
        let rate = properties
            .get(property::RATE_KBPS)
            .map_or(most, |have| have.min(most));
        out.set(property::RATE_KBPS, rate);
    }
    if let Some(quality) = limit(limits::QUALITY) {
        out.set(property::QUALITY, quality);
    }
    if deinterlaced {
        out.set(property::INTERLACED, 0);
    }
    out
}

/// Every way the client can have the item, best first.
///
/// # Errors
///
/// [`PlanError`] when a format does not read, or a limit is one nobody knows.
pub fn plan(request: &Request) -> Result<Vec<Way>, PlanError> {
    let input = Format::parse(&request.input.format).map_err(|_| PlanError::InputFormat)?;
    let accepts: Vec<Format> = request
        .accepts
        .iter()
        .enumerate()
        .map(|(at, accept)| {
            Format::parse(&accept.format).map_err(|_| PlanError::AcceptedFormat(at))
        })
        .collect::<Result<_, _>>()?;
    let held_anywhere = |name: &str| {
        request
            .engines
            .iter()
            .flat_map(|engine| &engine.abilities)
            .any(|ability| ability.limits.iter().any(|held| held == name))
    };
    let asked = request
        .accepts
        .iter()
        .flat_map(|accept| accept.limits.names())
        .chain(request.limits.names());
    for name in asked {
        if limits::measure(name).is_none() && !held_anywhere(name) {
            return Err(PlanError::UnknownLimit(name.to_string()));
        }
    }

    let tracks = tracks_of(&input);
    let mut original = Way {
        route: route::ORIGINAL.to_string(),
        accepted: false,
        output: request.input.clone(),
        lossless: true,
        ..Way::default()
    };
    let mut original_liking = usize::MAX;
    let mut ways: Vec<(usize, Way)> = Vec::new();
    for (liking, (accept, wanted)) in request.accepts.iter().zip(&accepts).enumerate() {
        let limits = request.limits.tightest(&accept.limits);
        let unmet = unmet(&limits, &request.input, &tracks);
        let takes_codec = |track: &Track| match &track.codec {
            Some(_) if track.by_format => true,
            Some(codec) => {
                let listed = of_medium(&wanted.codecs_or_implied(), &track.medium);
                listed.is_empty() || listed.contains(codec)
            }
            None => of_medium(&wanted.codecs_or_implied(), &track.medium).is_empty(),
        };
        if wanted.covers_essence(input.essence())
            && tracks.iter().all(takes_codec)
            && unmet.is_empty()
        {
            original.accepted = true;
            original_liking = original_liking.min(liking);
            continue;
        }
        for (engine_at, engine) in request.engines.iter().enumerate() {
            for (ability_at, ability) in engine.abilities.iter().enumerate() {
                let through = Through {
                    input: &request.input,
                    input_format: &input,
                    tracks: &tracks,
                    wanted,
                    unmet: &unmet,
                    ability,
                };
                for mut way in through.ways() {
                    way.engine = Some(engine_at as u32);
                    way.ability = Some(ability_at as u32);
                    ways.push((liking, way));
                }
            }
        }
    }
    ways.push((original_liking, original));
    ways.sort_by(|(a_liking, a), (b_liking, b)| order(a, *a_liking, b, *b_liking));
    let mut kept: Vec<Way> = Vec::new();
    for (_, way) in ways {
        let same = |have: &Way| {
            have.route == way.route
                && have.output == way.output
                && have.engine == way.engine
                && have.ability == way.ability
                && have.device == way.device
        };
        if !kept.iter().any(same) {
            kept.push(way);
        }
    }
    Ok(kept)
}

/// The preference between two ways: taken first, then fewest changes, nothing coded again, the client's liking (which
/// tells different outputs apart), hardware over software for the same output, then cost.
fn order(a: &Way, a_liking: usize, b: &Way, b_liking: usize) -> Ordering {
    b.accepted
        .cmp(&a.accepted)
        .then(a.changes.len().cmp(&b.changes.len()))
        .then(b.lossless.cmp(&a.lossless))
        .then(a_liking.cmp(&b_liking))
        .then(b.hardware.cmp(&a.hardware))
        .then(a.cost.total_cmp(&b.cost))
}

/// The codecs of `codecs` that code `of`.
fn of_medium(codecs: &[String], of: &str) -> Vec<String> {
    codecs
        .iter()
        .filter(|family| crate::formats::medium_of(family) == Some(of))
        .cloned()
        .collect()
}

/// One ability asked to make one accepted format.
struct Through<'a> {
    input: &'a Media,
    input_format: &'a Format,
    tracks: &'a [Track],
    wanted: &'a Format,
    unmet: &'a [(String, u64, String)],
    ability: &'a Ability,
}

impl Through<'_> {
    /// The ways through this ability: one, or one a device that could run it.
    fn ways(&self) -> Vec<Way> {
        let ability = self.ability;
        let (Ok(from), Ok(made)) = (Format::parse(&ability.from), Format::parse(&ability.to))
        else {
            return Vec::new();
        };
        if !from.covers(self.input_format) {
            return Vec::new();
        }
        // The output's essence: the client's, or the ability's where the client gave a pattern.
        let essence = if !self.wanted.is_pattern() {
            self.wanted.essence().to_string()
        } else if !made.is_pattern() && self.wanted.covers_essence(made.essence()) {
            made.essence().to_string()
        } else {
            return Vec::new();
        };
        if !made.covers_essence(&essence) {
            return Vec::new();
        }
        if self
            .unmet
            .iter()
            .any(|(name, _, _)| !ability.limits.iter().any(|held| held == name))
        {
            return Vec::new();
        }
        let writes = made.codecs_or_implied();
        let wanted_codecs = self.wanted.codecs_or_implied();
        let mut out_tracks = Vec::new();
        let mut changes = Vec::new();
        let mut coded = Vec::new();
        for track in self.tracks {
            let limited = self.unmet.iter().any(|(_, _, on)| *on == track.medium);
            let listed = of_medium(&wanted_codecs, &track.medium);
            let keep = if track.by_format {
                !limited && essence == self.input_format.essence()
            } else {
                let taken = match &track.codec {
                    Some(codec) => listed.is_empty() || listed.contains(codec),
                    None => listed.is_empty(),
                };
                let carried = match &track.codec {
                    Some(codec) => ability.lossless || writes.is_empty() || writes.contains(codec),
                    None => ability.lossless || writes.is_empty(),
                };
                !limited && taken && carried
            };
            if keep {
                out_tracks.push(track.codec.clone());
                continue;
            }
            if ability.lossless {
                return Vec::new();
            }
            let codec = if track.by_format {
                if !writes.is_empty() {
                    return Vec::new();
                }
                essence.clone()
            } else {
                let mut choices: Vec<String> = match listed.is_empty() {
                    false => listed.clone(),
                    true => track
                        .codec
                        .iter()
                        .cloned()
                        .chain(of_medium(&writes, &track.medium))
                        .collect(),
                };
                choices.retain(|choice| writes.contains(choice));
                match choices.into_iter().next() {
                    Some(codec) => codec,
                    None => return Vec::new(),
                }
            };
            if !track.by_format && track.codec.as_ref() != Some(&codec) {
                let what = if track.medium == medium::PICTURE {
                    change::PICTURE
                } else {
                    change::SOUND
                };
                changes.push(Change {
                    what: what.to_string(),
                    from: track.codec.clone(),
                    to: Some(codec.clone()),
                });
            }
            coded.push((track.medium.clone(), codec.clone()));
            out_tracks.push(Some(codec));
        }
        if essence != self.input_format.essence() {
            changes.insert(
                0,
                Change {
                    what: change::FORMAT.to_string(),
                    from: Some(self.input_format.essence().to_string()),
                    to: Some(essence.clone()),
                },
            );
        }
        for (name, value, _) in self.unmet {
            changes.push(Change {
                what: name.clone(),
                from: measured(name, &self.input.properties).map(|have| have.to_string()),
                to: Some(value.to_string()),
            });
        }
        let picture_coded = coded
            .iter()
            .find(|(of, _)| of == medium::PICTURE)
            .map(|(_, codec)| codec.clone());
        let deinterlaced =
            picture_coded.is_some() && self.input.properties.get(property::INTERLACED) == Some(1);
        if deinterlaced {
            changes.push(Change {
                what: change::DEINTERLACE.to_string(),
                from: None,
                to: None,
            });
        }
        if changes.is_empty()
            || !confirmed(self.input, &essence, made.is_pattern(), self.unmet, ability)
        {
            return Vec::new();
        }
        let listed: Vec<String> = out_tracks
            .iter()
            .filter_map(|codec| codec.clone())
            .filter(|codec| crate::formats::medium_of(codec).is_some())
            .collect();
        let complete = out_tracks.iter().all(Option::is_some) && listed.len() == out_tracks.len();
        let output = Media {
            format: Format::with_codecs(&essence, if complete { &listed } else { &[] }).to_string(),
            properties: shaped(
                &self.input.properties,
                self.unmet,
                deinterlaced,
                Format::parse(&self.input.format).is_ok_and(|input| input.top() == "video"),
            ),
        };
        let lossless = coded.is_empty();
        let route = if lossless {
            route::CONTAINER
        } else {
            route::CONVERTED
        };
        let limits: Limits = self
            .unmet
            .iter()
            .map(|(name, value, _)| (name.clone(), *value))
            .collect();
        let stream = matches!(self.input_format.top(), "video" | "audio").then(|| StreamSpec {
            input: StreamInfo {
                width: self.input.properties.get(property::WIDTH).map(clamp),
                height: self.input.properties.get(property::HEIGHT).map(clamp),
                rate_kbps: self.input.properties.get(property::RATE_KBPS).map(clamp),
                frame_rate: self.input.properties.get(property::FRAME_RATE).map(clamp),
                interlaced: self
                    .input
                    .properties
                    .get(property::INTERLACED)
                    .map(|v| v == 1),
                has_picture: Some(self.tracks.iter().any(|t| t.medium == medium::PICTURE)),
            },
            deinterlace: deinterlaced.then_some(true),
            downmix: (limits.get(limits::MAX_CHANNELS) == Some(2))
                .then(|| downmix::STEREO.to_string()),
            ..StreamSpec::default()
        });
        let way = |device: Option<&crate::Device>| {
            let hardware = device.is_some_and(|device| device.kind == device_kind::HARDWARE);
            Way {
                route: route.to_string(),
                accepted: true,
                output: output.clone(),
                changes: changes.clone(),
                engine: None,
                ability: None,
                device: device.map(|device| device.id.clone()),
                hardware,
                lossless,
                cost: ability.cost.cpu,
                spec: Some(Spec {
                    from: self.input.format.clone(),
                    to: output.format.clone(),
                    limits: limits.clone(),
                    range: None,
                    device: device.map(|device| device.id.clone()),
                    options: Map::new(),
                    stream: stream.clone(),
                }),
            }
        };
        if lossless || ability.devices.is_empty() {
            return alloc::vec![way(None)];
        }
        let runs = |device: &&crate::Device| match device.kind.as_str() {
            device_kind::HARDWARE => picture_coded
                .as_ref()
                .is_some_and(|codec| device.encodes.contains(codec)),
            _ => true,
        };
        let usable: Vec<&crate::Device> = ability.devices.iter().filter(runs).collect();
        if usable.is_empty() {
            return alloc::vec![way(None)];
        }
        usable.into_iter().map(|device| way(Some(device))).collect()
    }
}

/// Whether the core's planner, given this ability alone as an edge, reaches a flow of `essence` holding every limit
/// the item does not meet: the core decides what joins and what is held, this module what changes.
fn confirmed(
    input: &Media,
    essence: &str,
    any_type: bool,
    unmet: &[(String, u64, String)],
    ability: &Ability,
) -> bool {
    let Some(edge) = crate::edges::edge_of(0, ability, &[]) else {
        return false;
    };
    let mut want = cibucan::Want::of(cibucan::BYTES);
    if !any_type {
        want = want.holding(cibucan::Limit::exactly(
            cibucan::model::bytes::TYPE,
            essence,
        ));
    }
    let held: Limits = unmet
        .iter()
        .map(|(name, value, _)| (name.clone(), *value))
        .collect();
    for limit in crate::edges::core_limits(&held) {
        want = want.holding(limit);
    }
    let request = cibucan::Request {
        have: alloc::vec![crate::edges::described(input)],
        want: alloc::vec![want],
        steps: alloc::vec![cibucan::Edges {
            step: String::new(),
            edges: alloc::vec![edge],
            why: None,
        }],
        ..cibucan::Request::default()
    };
    cibucan::plan(&request).is_ok()
}

/// Every engine's abilities as the core's steps, and the cheapest chain through them from the item to the first
/// format the client takes that can be had: a way the planner above does not answer, through several engines or
/// several abilities one after another.
///
/// # Errors
///
/// [`cibucan::NoWay`] for the last format tried, or for none when the client takes nothing.
pub fn chain(request: &Request) -> Result<(usize, cibucan::Plan), cibucan::NoWay> {
    let steps: Vec<cibucan::Edges> = request
        .engines
        .iter()
        .map(|engine| crate::edges::edges_of(engine, &[]))
        .collect();
    let mut last = cibucan::NoWay::default();
    for (at, accept) in request.accepts.iter().enumerate() {
        let Ok(wanted) = Format::parse(&accept.format) else {
            continue;
        };
        let mut want = cibucan::Want::of(cibucan::BYTES);
        if !wanted.is_pattern() {
            want = want.holding(cibucan::Limit::exactly(
                cibucan::model::bytes::TYPE,
                wanted.essence(),
            ));
        }
        for limit in crate::edges::core_limits(&request.limits.tightest(&accept.limits)) {
            want = want.holding(limit);
        }
        let asked = cibucan::Request {
            have: alloc::vec![crate::edges::described(&request.input)],
            want: alloc::vec![want],
            steps: steps.clone(),
            ..cibucan::Request::default()
        };
        match cibucan::plan(&asked) {
            Ok(plan) => return Ok((at, plan)),
            Err(refused) => last = refused,
        }
    }
    Err(last)
}

/// A property as the 32 bits a stream's facts are kept in.
fn clamp(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The first way of `ways` that is not the original and that the client takes, for a host that has decided to convert.
pub fn first_conversion(ways: &[Way]) -> Option<&Way> {
    ways.iter()
        .find(|way| way.accepted && way.route != route::ORIGINAL)
}

/// Says a way in a line, for a log or a person: `converted: format video/x-matroska -> video/mp2t, max_height 1080 -> 720`.
pub fn describe(way: &Way) -> String {
    let changes: Vec<String> = way
        .changes
        .iter()
        .map(|change| match (&change.from, &change.to) {
            (Some(from), Some(to)) => format!("{} {from} -> {to}", change.what),
            (None, Some(to)) => format!("{} -> {to}", change.what),
            _ => change.what.clone(),
        })
        .collect();
    if changes.is_empty() {
        return way.route.clone();
    }
    format!("{}: {}", way.route, changes.join(", "))
}

#[cfg(test)]
mod tests;
