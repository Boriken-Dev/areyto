//! Playback planning, listings and segment making shared by the stream providers.

#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

pub mod avi;
pub mod cues;
mod file;
pub mod matroska;
mod page;
mod playback;
pub mod program;
mod run;
#[cfg(feature = "testing")]
pub mod testing;
mod ways;

/// A file shorter than it says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Short {
    /// The bytes it says it has, from its beginning: where its container's largest part ends.
    pub said: u64,
    /// The bytes it has.
    pub has: u64,
}

impl core::fmt::Display for Short {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "the file is cut short: it says it has {} bytes and has {}",
            self.said, self.has
        )
    }
}

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::kinds::output::{
    Engine, Lent, Making, Measure, Offer, Offers, Original, OutputAsk, OutputInfo, OutputItem,
    Variant, given, is_key,
};
use areyto_api::playback::{Limits, PlaybackAsk, Take, TrackChoice, limit, seek};
use areyto_api::{error, formats, shape};
use cibucan::Signal;
use cibucan::outlet::{Item, Listing, OutletInfo, Piece, Pieces, Rendition, Track};
use cibucan_media::facts::{self, kind};
use cibucan_media::{Abilities, edges};
use sha2::{Digest as _, Sha256};

pub use page::page;
use playback::{Chosen, Way, chosen_tracks, original, taken};
use ways::{INDEX, PLAYLIST, Recipe, SEGMENT, Sized};

/// Settings for an output in pieces.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Settings {
    /// Where pictures are encoded: `software`, an engine's device id, or absent for the engine's choice.
    pub device: Option<String>,
    /// Smaller sizes a film is offered in beside its own.
    pub sizes: Vec<Size>,
}

/// One size of film offered when the original is larger or takes clearly more bandwidth.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct Size {
    /// A unique name shown to the viewer.
    pub name: String,
    /// The most lines of picture.
    pub height: u32,
    /// The most it takes in kilobits a second.
    pub rate_kbps: u64,
}

impl Settings {
    /// Checks the size names and bounds, then orders the sizes highest first for the planner.
    ///
    /// # Errors
    ///
    /// A missing or repeated name, a name with control characters, or a zero bound.
    pub fn in_order(mut self) -> Result<Self, ProviderError> {
        for (at, size) in self.sizes.iter().enumerate() {
            let name = &size.name;
            if name.trim().is_empty() || name.chars().any(char::is_control) {
                return Err(error::bad_value("every size needs a one-line name"));
            }
            if self.sizes[..at].iter().any(|other| other.name == *name) {
                return Err(error::bad_value(&format!("two sizes are named {name:?}")));
            }
            if size.height == 0 || size.rate_kbps == 0 {
                return Err(error::bad_value(&format!(
                    "size {name:?}: height and rate_kbps must be above zero"
                )));
            }
        }
        self.sizes
            .sort_by_key(|size| core::cmp::Reverse((size.height, size.rate_kbps)));
        Ok(self)
    }
}

const LIMITS: [(&str, &str, &str); 6] = [
    (limit::MAX_WIDTH, "Width", "px"),
    (limit::MAX_HEIGHT, "Height", "px"),
    (limit::MAX_EDGE, "Longer side", "px"),
    (limit::MAX_RATE_KBPS, "Bit rate", "kbps"),
    (limit::MAX_FRAME_RATE, "Frame rate", "fps"),
    (limit::MAX_CHANNELS, "Channels", "channels"),
];

const TRACKS: [&str; 3] = ["picture", "sound", "text"];

/// Describes one provider of the shared output.
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo {
    OutputInfo {
        id: id.to_string(),
        title: title.to_string(),
        takes: vec![takes.to_string()],
        gives: vec![SEGMENT.to_string()],
        pieces: true,
        measures: LIMITS
            .iter()
            .map(|(id, title, unit)| Measure {
                id: (*id).to_string(),
                title: (*title).to_string(),
                unit: Some((*unit).to_string()),
            })
            .collect(),
        limits: LIMITS.iter().map(|(id, _, _)| (*id).to_string()).collect(),
        tracks: TRACKS.iter().map(|id| (*id).to_string()).collect(),
        ..OutputInfo::default()
    }
}

fn read_limits(limits: &Map) -> Result<Limits, ProviderError> {
    Limits::from_value(&Value::from(limits.clone()))
        .map_err(|why| error::bad_value(&why.to_string()))
}

fn measures(limits: &Limits) -> Map {
    limits
        .to_value()
        .ok()
        .and_then(|value| Map::try_from(value).ok())
        .unwrap_or_default()
}

fn playback_ask(ask: OutputAsk) -> Result<PlaybackAsk, ProviderError> {
    let takes = ask
        .takes
        .into_iter()
        .map(|take| {
            Ok(Take {
                format: take.format,
                limits: read_limits(&take.limits)?,
            })
        })
        .collect::<Result<_, ProviderError>>()?;
    let tracks = TrackChoice::from_value(&Value::from(ask.tracks))
        .map_err(|why| error::bad_value(&why.to_string()))?;
    Ok(PlaybackAsk {
        takes,
        tracks,
        limits: read_limits(&ask.limits)?,
        prefer: ask.prefer,
    })
}

fn supported(item: &OutputItem, content_type: &str) -> bool {
    item.content_type == content_type
        && item.shape.structure == shape::structure::STREAM
        && ways::concerns(item)
}

fn outlets(lent: &mut dyn Lent) -> Result<Vec<OutletInfo>, ProviderError> {
    // Each supported outlet has its own plan and key. Only MPEG-TS through HLS for now: a handed-on picture
    // does not have stable times in fragmented MP4.
    Ok(lent
        .outlets()?
        .into_iter()
        .filter(|outlet| {
            outlet.id == "cibucan_hls"
                && outlet.whole
                && outlet
                    .takes
                    .iter()
                    .any(|format| formats::matches(format, SEGMENT))
        })
        .collect())
}

fn engines(lent: &mut dyn Lent) -> Result<(Vec<Engine>, Vec<Abilities>), ProviderError> {
    let engines = lent.engines()?;
    let abilities = engines
        .iter()
        .map(|engine| edges::abilities_of(&engine.edges))
        .collect();
    Ok((engines, abilities))
}

/// Names a recipe for this item, outlet and settings. Bump the version when the same plan cuts different bytes.
/// The suffix checks association and cache identity. The recipe is still checked against the item's tracks and
/// the current conversion plan before use.
fn key(item: &OutputItem, outlet: &OutletInfo, settings: &Settings, plan: &str) -> String {
    let mut hash = Sha256::new();
    for field in [
        "areyto/segments/3",
        &item.id,
        &outlet.id,
        plan,
        settings.device.as_deref().unwrap_or_default(),
    ] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    for size in &settings.sizes {
        hash.update((size.name.len() as u64).to_le_bytes());
        hash.update(size.name.as_bytes());
        hash.update(size.height.to_le_bytes());
        hash.update(size.rate_kbps.to_le_bytes());
    }
    let suffix: String = hash.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{plan}.{suffix}")
}

fn offer(
    item: &OutputItem,
    outlet: &OutletInfo,
    settings: &Settings,
    way: Way,
    played: bool,
) -> Offer {
    Offer {
        key: key(item, outlet, settings, &way.id),
        format: way.format.replacen(PLAYLIST, SEGMENT, 1),
        how: way.how,
        played,
        differs: way.changes,
        measures: measures(&way.limits),
        variants: way
            .sizes
            .into_iter()
            .map(|size| Variant {
                name: size.name,
                measures: size.limits,
            })
            .collect(),
        seek: Some(seek::TIME.to_string()),
        given: given::PIECES.to_string(),
        through: Some(outlet.id.clone()),
        ..Offer::default()
    }
}

fn own(
    item: &OutputItem,
    chosen: Chosen,
    usual: Chosen,
    ask: &PlaybackAsk,
    rate: Option<u64>,
) -> Original {
    let picture = ways::of_kind(item, shape::track::VIDEO, chosen.picture);
    let sound = ways::of_kind(item, shape::track::AUDIO, chosen.sound);
    let (format, mut limits) = original(item, picture, sound);
    limits.max_rate_kbps = rate;
    let heard = taken(&ask.takes, &ask.limits, &format, &limits);
    let played = heard.is_ok();
    let mut differs: Vec<_> = heard.err().flatten().into_iter().collect();
    if played && chosen != usual {
        differs.push("the original begins on its default tracks".to_string());
    }
    Original {
        format: Some(format),
        played,
        differs,
        measures: measures(&limits),
    }
}

/// Offers what the current engine can produce for the given stream type.
///
/// # Errors
///
/// An invalid ask, or a loan that fails.
pub fn offers(
    content_type: &str,
    settings: &Settings,
    item: OutputItem,
    ask: OutputAsk,
    mut lent: Object<dyn Lent>,
) -> Result<Offers, ProviderError> {
    if !supported(&item, content_type) {
        return Ok(Offers::default());
    }
    if let Some(key) = ask.key {
        return match resolve(content_type, settings, &item, &key, &mut *lent) {
            Ok(found) => Ok(Offers {
                offers: vec![found.offer],
                ..Offers::default()
            }),
            Err(why) if why.status == areyto_api::guatiao::Status::GUATIAO_ERR_NOT_FOUND => {
                Ok(Offers::default())
            }
            Err(why) => Err(why),
        };
    }
    let ask = playback_ask(ask)?;
    let chosen = chosen_tracks(&item, &ask.tracks)?;
    let usual = chosen_tracks(&item, &TrackChoice::default())?;
    let mut answer = Offers {
        original: Some(own(&item, chosen, usual, &ask, None)),
        ..Offers::default()
    };
    if let Some(why) = ways::unknown(&item, chosen) {
        answer.why.push(why);
        return Ok(answer);
    }
    let abilities = match engines(&mut *lent) {
        Ok((_, abilities)) => abilities,
        Err(why) if error::is_busy(&why) => {
            answer.why.push(
                "what this node converts is still being found out; ask again in a moment"
                    .to_string(),
            );
            return Ok(answer);
        }
        Err(why) => return Err(why),
    };
    if abilities.iter().all(|engine| engine.abilities.is_empty()) {
        answer.why.push("this node has no converter".to_string());
        return Ok(answer);
    }
    let outlets = outlets(&mut *lent)?;
    if outlets.is_empty() {
        answer
            .why
            .push("this node has no outlet that can hand out these pieces".to_string());
        return Ok(answer);
    }
    let facts = match file::facts(&mut *lent) {
        Ok(facts) => facts,
        Err(why) => {
            answer.why.push(why.message().to_string());
            return Ok(answer);
        }
    };
    for outlet in outlets {
        let mut ask = ask.clone();
        // The planner compares the listing format. A request can also name an outlet alias or its pieces.
        for take in &mut ask.takes {
            let (essence, parameters) = take.format.split_once(';').unwrap_or((&take.format, ""));
            if outlet
                .also
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(essence))
                || essence.eq_ignore_ascii_case(&outlet.format)
                || essence.eq_ignore_ascii_case(SEGMENT)
            {
                take.format = format!("{PLAYLIST};{parameters}");
            }
        }
        let ways = ways::offered(&item, &facts, &abilities, chosen, &ask, &settings.sizes);
        let original = own(&item, chosen, usual, &ask, ways.rate_kbps);
        let mut any = original.played && chosen == usual;
        answer.original = Some(original);
        answer.why.extend(ways.why);
        for way in ways.ways {
            let played = taken(&ask.takes, &ask.limits, &way.format, &way.limits).is_ok();
            if way.last && any {
                continue;
            }
            if !played && (!ask.takes.is_empty() || way.last) {
                continue;
            }
            any |= played;
            let offer = offer(&item, &outlet, settings, way, played);
            if is_key(&offer.key) {
                answer.offers.push(offer);
            }
        }
    }
    Ok(answer)
}

struct Resolved {
    offer: Offer,
    sizes: Vec<Sized>,
    engines: Vec<Engine>,
}

fn resolve(
    content_type: &str,
    settings: &Settings,
    item: &OutputItem,
    wanted: &str,
    lent: &mut dyn Lent,
) -> Result<Resolved, ProviderError> {
    let none = || error::not_found("no such way of this item");
    if !supported(item, content_type) || !is_key(wanted) {
        return Err(none());
    }
    let (plan, _) = wanted.rsplit_once('.').ok_or_else(none)?;
    let (recipe, group) = plan.split_once('.').ok_or_else(none)?;
    let recipe = Recipe::parse(recipe).ok_or_else(none)?;
    let outlet = outlets(lent)?
        .into_iter()
        .find(|outlet| key(item, outlet, settings, plan) == wanted)
        .ok_or_else(none)?;
    let (engines, abilities) = engines(lent)?;
    if abilities.iter().all(|engine| engine.abilities.is_empty()) {
        return Err(none());
    }
    let facts = file::facts(lent)?;
    let made = ways::make(item, &facts, &abilities, &recipe)
        .filter(|made| made.way.id == recipe.to_string())
        .ok_or_else(none)?;
    // An offer always carries the selected streams together. Text is a separate item, never a rendition here.
    let chosen = chosen_tracks(
        item,
        &TrackChoice {
            picture: recipe.picture.map(|track| track.track),
            sound: recipe.sound.map(|track| track.track),
            text: None,
        },
    )?;
    if chosen.picture != recipe.picture.map(|track| track.track)
        || chosen.sound != recipe.sound.map(|track| track.track)
    {
        return Err(none());
    }
    let mut way = made.way.clone();
    let sizes = if group == INDEX {
        vec![Sized { name: None, made }]
    } else {
        let most = ways::sizes_of(group).ok_or_else(none)?;
        let mut sizes = ways::sizes(item, &facts, &abilities, &recipe, &settings.sizes);
        if let Some(most) = most
            && !sizes.iter().any(|size| {
                size.name.is_some() && size.made.way.limits.max_height == most.checked_add(1)
            })
        {
            return Err(none());
        }
        sizes.retain(|size| ways::within(size, most));
        let largest = sizes.last().filter(|_| sizes.len() > 1).ok_or_else(none)?;
        way.limits = largest.made.way.limits.clone();
        way.sizes = sizes
            .iter()
            .map(|size| areyto_api::playback::Size {
                name: size.name.clone(),
                limits: measures(&size.made.way.limits),
            })
            .collect();
        sizes
    };
    way.id = plan.to_string();
    Ok(Resolved {
        offer: offer(item, &outlet, settings, way, false),
        sizes,
        engines,
    })
}

/// Lists every piece of the renditions of the selected offer.
///
/// # Errors
///
/// The key is not an offer of this item, or the index could not be read.
pub fn listing(
    content_type: &str,
    settings: &Settings,
    item: OutputItem,
    key: &str,
    mut lent: Object<dyn Lent>,
) -> Result<Object<dyn Listing>, ProviderError> {
    let resolved = resolve(content_type, settings, &item, key, &mut *lent)?;
    Ok(Listed(resolved.sizes).into_object())
}

struct Listed(Vec<Sized>);

impl Listing for Listed {
    fn item(&mut self) -> Result<Item, ProviderError> {
        let rendition = |size: &Sized| {
            let way = &size.made.way;
            let mut facts = Map::new();
            if let Some(rate) = way.limits.max_rate_kbps {
                facts.set(facts::PEAK_BIT_RATE, rate.saturating_mul(1_000).max(1));
                if size.made.handed_on {
                    facts.set(facts::BIT_RATE, rate.saturating_mul(1_000));
                }
            }
            let stream = size.made.spec.stream.as_ref();
            let mut tracks = Vec::new();
            if stream.is_some_and(|stream| stream.picture_track.is_some()) {
                let mut facts = Map::new();
                if size.made.whole_start {
                    facts.set(facts::WHOLE_START, true);
                }
                if let Some(w) = way.limits.max_width {
                    facts.set(facts::WIDTH, w);
                }
                if let Some(h) = way.limits.max_height {
                    facts.set(facts::HEIGHT, h);
                }
                if let Some(rate) = way.limits.max_frame_rate {
                    facts.set(facts::FRAME_RATE, (rate * 1_000.0).round() as u64);
                }
                tracks.push(Track {
                    kind: kind::PICTURE.to_string(),
                    facts,
                });
            }
            if stream.is_some_and(|stream| stream.sound_track.is_some()) {
                tracks.push(Track {
                    kind: kind::SOUND.to_string(),
                    facts: Map::new(),
                });
            }
            Rendition {
                id: way.id.clone(),
                format: way.format.replacen(PLAYLIST, SEGMENT, 1),
                facts,
                tracks,
                ..Rendition::default()
            }
        };
        let length_ms = self
            .0
            .first()
            .and_then(|size| size.made.segments.last())
            .map(|(at, length)| at.saturating_add(*length));
        Ok(Item {
            renditions: self.0.iter().map(rendition).collect(),
            length_ms,
            ..Item::default()
        })
    }

    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError> {
        let size = self
            .0
            .iter()
            .find(|size| size.made.way.id == rendition)
            .ok_or_else(|| error::not_found("no such rendition"))?;
        let segments = &size.made.segments;
        Ok(Pieces {
            pieces: segments
                .iter()
                .enumerate()
                .map(|(number, &(start_ms, length_ms))| Piece {
                    number: number as u64,
                    start_ms,
                    length_ms,
                    ..Piece::default()
                })
                .collect(),
            longest_ms: segments.iter().map(|(_, length)| *length).max(),
            ..Pieces::default()
        })
    }
}

/// Begins making the selected rendition's pieces.
///
/// # Errors
///
/// The offer, rendition or piece is absent, or a loan fails.
pub fn make(
    content_type: &str,
    settings: &Settings,
    item: OutputItem,
    piece: (&str, &str, u64),
    mut lent: Object<dyn Lent>,
    wake: Object<dyn Signal>,
) -> Result<Object<dyn Making>, ProviderError> {
    let (key, rendition, first) = piece;
    let found = resolve(content_type, settings, &item, key, &mut *lent)?;
    let mut made = found
        .sizes
        .into_iter()
        .find(|size| size.made.way.id == rendition)
        .map(|size| size.made)
        .ok_or_else(|| error::not_found("no such rendition"))?;
    let engine = &found.engines[made.engine].id;
    let first = usize::try_from(first)
        .ok()
        .filter(|first| *first < made.segments.len())
        .ok_or_else(|| error::not_found("no such piece"))?;
    if let Some(device) = &settings.device {
        let encodes = Recipe::parse(rendition)
            .and_then(|recipe| recipe.picture)
            .is_some_and(|picture| picture.encoded);
        made.spec.device = Some(if encodes {
            device.clone()
        } else {
            "software".to_string()
        });
    }
    run::begin(made, engine, first, &mut *lent, wake)
}
