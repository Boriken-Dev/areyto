//! One picture of a film, or of a stretch of it: the first that is not blank.

use alloc::sync::Arc;
use std::io::Read;

use areyto_api::facets::Selector;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{
    Engine, Lent, Measure, Offer, Offers, OutputAsk, OutputInfo, OutputItem, Wanted, given, is_key,
};
use areyto_api::playback::{how, limit, seek};
use areyto_api::shape::{structure, track};
use areyto_api::{ByteStream, error, formats, names, selector};
use areyto_kit::Memory;
use cibucan::model::{Described, Limit, Open, compare};
use cibucan::{BYTES, RunHandle};
use cibucan_media::forms::{layout, property};
use cibucan_media::limits::property::INTERLACED;
use sha2::{Digest as _, Sha256};

use crate::file::{self, File};
use crate::pull::{Reading, SILENT, Woken};
use crate::run;

extern crate alloc;

/// The parts of an engine a still is made by.
const EDGES: [&str; 4] = ["split", "decode", "filter.picture", "still.image/jpeg"];
/// What the engine calls the turn a picture still needs.
const ROTATION: &str = "rotation";
/// The longer side when none is asked, and the longest.
const USUAL_EDGE: u32 = 512;
const LONGEST_EDGE: u32 = 2048;
/// How far on a picture that is not blank is looked for, in milliseconds.
const LOOK_MS: u64 = 10_000;
/// How far into a file that has no way in one may lie: all before it is read and decoded.
const READ_THROUGH_MS: u64 = 60_000;
/// The most a still's bytes may be.
const MOST_BYTES: usize = 16 * 1024 * 1024;

/// Describes one provider of stills.
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo {
    OutputInfo {
        id: id.to_string(),
        title: title.to_string(),
        takes: vec![takes.to_string()],
        gives: vec![formats::JPEG.to_string()],
        accompanies: true,
        selectors: vec![names::selector::TIME.to_string()],
        limits: vec![limit::MAX_EDGE.to_string()],
        measures: vec![Measure {
            id: limit::MAX_EDGE.to_string(),
            title: "Longer side".to_string(),
            unit: Some("px".to_string()),
        }],
        ..OutputInfo::default()
    }
}

/// Which still: looked for from a time on until another, and how large.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Still {
    from_ms: u64,
    until_ms: u64,
    edge: u32,
}

impl Still {
    /// What `ask` wants of `item`.
    fn asked(item: &OutputItem, ask: &OutputAsk) -> Result<Still, ProviderError> {
        let length = item
            .shape
            .stream
            .as_ref()
            .and_then(|stream| stream.duration_ms)
            .filter(|ms| *ms > 0);
        let (from_ms, end) = match &ask.selector {
            Some(Selector { kind, value }) if kind == names::selector::TIME => {
                let range = selector::time(value)?;
                (range.start_ms, range.end_ms.or(length))
            }
            Some(other) => {
                return Err(error::unsupported(&format!(
                    "no still of a '{}' slice",
                    other.kind
                )));
            }
            None => (0, length),
        };
        if length.is_some_and(|length| from_ms >= length) {
            return Err(error::bad_value("a time past the end"));
        }
        let looked = from_ms.saturating_add(LOOK_MS);
        let edge = match ask.limits.get(limit::MAX_EDGE) {
            None => USUAL_EDGE,
            Some(value) => <u32 as areyto_api::guatiao::FromValue>::from_value(value)
                .map_err(|_| error::bad_value("`max_edge` is a number of pixels"))?,
        };
        Ok(Still {
            from_ms,
            until_ms: end.map_or(looked, |end| looked.min(end.max(from_ms))),
            edge: edge.clamp(2, LONGEST_EDGE),
        })
    }

    /// Names it, for `item`. Bump the version when the same key would give another picture.
    fn key(&self, item: &OutputItem) -> String {
        let mut hash = Sha256::new();
        hash.update(b"areyto/still/1\0");
        hash.update(item.id.as_bytes());
        format!(
            "{}.{}.{}.{}",
            self.from_ms,
            self.until_ms,
            self.edge,
            areyto_kit::hex(&hash.finalize()[..8])
        )
    }

    fn of(key: &str, item: &OutputItem) -> Option<Still> {
        let mut numbers = key.splitn(4, '.');
        let mut number = || numbers.next()?.parse::<u64>().ok();
        let still = Still {
            from_ms: number()?,
            until_ms: number()?,
            edge: u32::try_from(number()?).ok()?,
        };
        let sound = still.from_ms <= still.until_ms
            && still.until_ms - still.from_ms <= LOOK_MS
            && (2..=LONGEST_EDGE).contains(&still.edge);
        (sound && still.key(item) == key).then_some(still)
    }
}

fn supported(item: &OutputItem, content_type: &str) -> bool {
    item.content_type == content_type
        && item.shape.structure == structure::STREAM
        && item
            .shape
            .stream
            .iter()
            .flat_map(|stream| &stream.tracks)
            .any(|found| found.kind == track::VIDEO)
}

fn engine(engines: &[Engine]) -> Option<&Engine> {
    engines.iter().find(|engine| {
        EDGES
            .iter()
            .all(|name| engine.edges.edges.iter().any(|edge| edge.name == *name))
    })
}

/// The still `ask` wants of the item, where it takes a JPEG and this node has an engine that makes one.
///
/// # Errors
///
/// Bad value for a time past the end or a size that is no number; a loan that fails.
pub fn offers(
    content_type: &str,
    item: OutputItem,
    ask: OutputAsk,
    mut lent: Object<dyn Lent>,
) -> Result<Offers, ProviderError> {
    let mut answer = Offers::default();
    if !supported(&item, content_type) {
        return Ok(answer);
    }
    let still = match &ask.key {
        Some(key) => match Still::of(key, &item) {
            Some(still) => still,
            None => return Ok(answer),
        },
        None => Still::asked(&item, &ask)?,
    };
    match lent.engines() {
        Ok(engines) if engine(&engines).is_some() => {}
        Ok(_) => {
            let why = "this node has no converter that makes a still";
            answer.why.push(why.to_string());
            return Ok(answer);
        }
        Err(why) if error::is_busy(&why) => {
            answer.why.push(
                "what this node converts is still being found out; ask again in a moment"
                    .to_string(),
            );
            return Ok(answer);
        }
        Err(why) => return Err(why),
    }
    let mut measures = Map::new();
    measures.set(limit::MAX_EDGE, still.edge);
    let offer = Offer {
        key: still.key(&item),
        format: formats::JPEG.to_string(),
        how: how::CONVERTED.to_string(),
        played: ask
            .takes
            .iter()
            .any(|take| formats::matches(&take.format, formats::JPEG)),
        measures,
        seek: Some(seek::UNITS.to_string()),
        given: given::UNITS.to_string(),
        units: Some(1),
        ..Offer::default()
    };
    if is_key(&offer.key) {
        answer.offers.push(offer);
    }
    Ok(answer)
}

/// The bytes of a still.
///
/// # Errors
///
/// Not found for a key that is no still of this item; the node's busy answer; unsupported for a file that cannot be
/// read part of the way through; and in words for a film that could not be read.
pub fn open(
    content_type: &str,
    item: OutputItem,
    wanted: Wanted,
    mut lent: Object<dyn Lent>,
) -> Result<Object<dyn ByteStream>, ProviderError> {
    let none = || error::not_found("no such still of this item");
    if !supported(&item, content_type) || wanted.unit.is_some_and(|unit| unit != 0) {
        return Err(none());
    }
    let still = Still::of(&wanted.key, &item).ok_or_else(none)?;
    let engines = lent.engines()?;
    let engine = engine(&engines)
        .ok_or_else(|| error::unsupported("this node has no converter that makes a still"))?;
    let (mut input, begins_ms): (Box<dyn Read>, u64) = match file::facts(&mut *lent) {
        Ok(facts) => {
            let (input, begins_ms) = run::opened(&facts.own, still.from_ms, &mut *lent)?;
            (Box::new(input), begins_ms)
        }
        Err(why) if error::is_unsupported(&why) && still.from_ms <= READ_THROUGH_MS => {
            (Box::new(File::open(&mut *lent)?), 0)
        }
        Err(why) => return Err(why),
    };
    let woken = Arc::new(Woken::default());
    let wake = {
        let woken = Arc::clone(&woken);
        cibucan::flow::signal(move || woken.wake())
    };
    let mut run = RunHandle::new(lent.run(&engine.id, made_by(still, begins_ms), wake)?);
    let reading = Reading {
        called: "a picture of it",
        woken: &woken,
        silent: SILENT,
    };
    let mut bytes: Vec<u8> = Vec::new();
    let went = reading.drive(&mut run, &mut *input, |_, _, units| {
        while let Some(unit) = units.take() {
            bytes.extend_from_slice(unit.bytes(0).unwrap_or_default());
        }
        if bytes.len() > MOST_BYTES {
            return Err(error::bad_value("a still larger than is given"));
        }
        Ok(false)
    });
    let _ = run.cancel();
    went?;
    if bytes.is_empty() {
        return Err(error::not_found("no picture was found there"));
    }
    Ok(Memory::new(bytes).into_object())
}

/// The run that makes `still` of a file whose first picture is shown at `begins_ms`.
fn made_by(still: Still, begins_ms: u64) -> Open {
    let mut options = Map::new();
    options.set("after_ms", still.from_ms.saturating_sub(begins_ms));
    options.set("look_ms", still.until_ms - still.from_ms);
    Open {
        edges: EDGES.map(String::from).to_vec(),
        inputs: vec![Described::new(BYTES)],
        holds: vec![vec![
            Limit::new(property::WIDTH, compare::AT_MOST, still.edge),
            Limit::new(property::HEIGHT, compare::AT_MOST, still.edge),
            Limit::exactly(property::LAYOUT, layout::YUV420P),
            Limit::exactly(INTERLACED, false),
            Limit::exactly(ROTATION, 0u32),
        ]],
        options,
        ..Open::default()
    }
}
