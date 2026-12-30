//! What a picture is given in: itself where the asker draws it at the size asked, else one made from it.
//!
//! An offer is one unit, and its key says the format and the longer side it is made at, so the same picture asked at
//! the same size is made once and found again.

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Status};
use areyto_api::kinds::output::{
    Lent, Measure, Offer, Offers, Original, Output, OutputAsk, OutputInfo, OutputItem, Wanted,
    given,
};
use areyto_api::playback::{how, limit, seek};
use areyto_api::{ByteStream, error, formats, shape};
use areyto_kit::picture::{MAX_EDGE, WEBP, fitted};
use areyto_kit::{Memory, Reader};

use crate::look::{self, Holds, Look};
use crate::{ID, OUTPUT_ID, format, heic};

/// What a made picture is kept under begins with; raised when the same key would give other bytes.
const KEPT: &str = "picture-1";

/// The most a node keeps under one name; a larger picture is kept in parts.
const PART: usize = 4 * 1024 * 1024;

const MEASURES: [(&str, &str); 3] = [
    (limit::MAX_EDGE, "Longer side"),
    (limit::MAX_WIDTH, "Width"),
    (limit::MAX_HEIGHT, "Height"),
];

/// A picture in a format a browser draws, at the size asked.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "areyto_output_pictures", name = "Pictures at a size")]
pub struct PictureOutput;

/// How a made picture is written, and how long its longer side is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    format: &'static str,
    edge: u32,
}

const WRITTEN: [(&str, &str); 3] = [
    ("jpeg", formats::JPEG),
    ("png", formats::PNG),
    ("webp", WEBP),
];

impl Made {
    fn key(self) -> String {
        let name = WRITTEN
            .iter()
            .find(|(_, format)| *format == self.format)
            .map_or("jpeg", |(name, _)| name);
        format!("{name}-{}", self.edge)
    }

    /// The one `key` names, for a picture whose longer side is `longer`.
    fn of(key: &str, longer: u32) -> Option<Made> {
        let (name, edge) = key.split_once('-')?;
        let format = WRITTEN.iter().find(|(known, _)| *known == name)?.1;
        let made = Made {
            format,
            edge: edge.parse().ok()?,
        };
        let fits = (1..=longer.min(MAX_EDGE)).contains(&made.edge);
        (fits && made.key() == key).then_some(made)
    }
}

fn measures((width, height): (u32, u32)) -> Map {
    let mut measures = Map::new();
    measures.set(limit::MAX_EDGE, width.max(height));
    measures.set(limit::MAX_WIDTH, width);
    measures.set(limit::MAX_HEIGHT, height);
    measures
}

/// The longer side a picture of `size` may have within `limits`; `None` when they do not bound it.
fn bound(limits: &Map, (width, height): (u32, u32)) -> Result<Option<u32>, ProviderError> {
    let asked = |name: &str| {
        limits
            .get(name)
            .map(|value| {
                u32::from_value(value)
                    .ok()
                    .filter(|most| *most > 0)
                    .ok_or_else(|| {
                        error::bad_value(&format!("{name} is a number of pixels, from 1"))
                    })
            })
            .transpose()
    };
    let longer = width.max(height);
    // The longer side when `side` is made no more than `most`.
    let of = |most: Option<u32>, side: u32| {
        most.map(|most| {
            let edge = u64::from(longer) * u64::from(most) / u64::from(side.max(1));
            u32::try_from(edge).unwrap_or(u32::MAX).max(1)
        })
    };
    Ok([
        asked(limit::MAX_EDGE)?,
        of(asked(limit::MAX_WIDTH)?, width),
        of(asked(limit::MAX_HEIGHT)?, height),
    ]
    .into_iter()
    .flatten()
    .min())
}

fn offer(look: &Look, size: (u32, u32), made: Made, played: bool) -> Offer {
    let mut differs = Vec::new();
    if let Holds::Raw(..) = look.holds {
        differs.push(format!(
            "the picture the camera made of it, {} by {}, not the sensor's own data",
            size.0, size.1
        ));
    }
    if made.edge < size.0.max(size.1) {
        differs.push(format!("fitted to {} pixels on its longer side", made.edge));
    }
    differs.push(format!("written as {}", made.format));
    Offer {
        key: made.key(),
        format: made.format.to_string(),
        how: how::CONVERTED.to_string(),
        played,
        differs,
        measures: measures(fitted(size, made.edge)),
        seek: Some(seek::UNITS.to_string()),
        given: given::UNITS.to_string(),
        units: Some(1),
        ..Offer::default()
    }
}

fn supported(item: &OutputItem) -> bool {
    item.content_type == ID && item.shape.structure == shape::structure::SINGLE
}

fn looked(item: &OutputItem, lent: &mut dyn Lent) -> Result<Look, ProviderError> {
    let mut stream = lent.open(0)?;
    look::look(&mut Reader::new(&mut *stream), item.format.as_deref())
}

/// The picture kept under `name`, when every part of it still is.
fn recalled(lent: &mut dyn Lent, name: &str) -> Result<Option<Vec<u8>>, ProviderError> {
    let Some(length) = lent.recall(name)? else {
        return Ok(None);
    };
    let Ok(length) = <[u8; 8]>::try_from(length.as_ref()).map(u64::from_le_bytes) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < length {
        match lent.recall(&format!("{name}/{}", bytes.len() / PART))? {
            Some(part) if !part.as_ref().is_empty() => bytes.extend_from_slice(part.as_ref()),
            _ => return Ok(None),
        }
    }
    Ok((bytes.len() as u64 == length).then_some(bytes))
}

/// Keeps `bytes` under `name`, its length last, so a picture kept in part is not found.
fn keep(lent: &mut dyn Lent, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
    for (number, part) in bytes.chunks(PART).enumerate() {
        lent.remember(&format!("{name}/{number}"), part)?;
    }
    lent.remember(name, &(bytes.len() as u64).to_le_bytes())
}

/// Whether the node lends what decodes tiles; one that does not know yet is taken to, and is asked again on opening.
fn decodes(lent: &mut dyn Lent) -> Result<bool, ProviderError> {
    match heic::decoder(lent) {
        Ok(found) => Ok(found.is_some()),
        Err(why) if why.status == Status::GUATIAO_ERR_BUSY => Ok(true),
        Err(why) => Err(why),
    }
}

impl Output for PictureOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo {
            id: OUTPUT_ID.to_string(),
            title: "Pictures at a size".to_string(),
            takes: format::ALL.map(String::from).to_vec(),
            gives: WRITTEN.map(|(_, format)| format.to_string()).to_vec(),
            measures: MEASURES
                .map(|(id, title)| Measure {
                    id: id.to_string(),
                    title: title.to_string(),
                    unit: Some("px".to_string()),
                })
                .to_vec(),
            limits: MEASURES.map(|(id, _)| id.to_string()).to_vec(),
            ..OutputInfo::default()
        })
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        mut lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        let mut answer = Offers::default();
        if !supported(&item) {
            return Ok(answer);
        }
        let mut look = looked(&item, &mut *lent)?;
        if let Holds::Tiled(_) = look.holds
            && !decodes(&mut *lent)?
        {
            look.holds = Holds::Nothing(
                Status::GUATIAO_ERR_UNSUPPORTED,
                heic::NO_DECODER.to_string(),
            );
        }
        let size = look.size();
        if let Some(key) = &ask.key {
            if let Some(size) = size
                && let Some(made) = Made::of(key, size.0.max(size.1))
            {
                answer.offers.push(offer(&look, size, made, false));
            }
            return Ok(answer);
        }
        // Each take has bounds of its own, over the ask's.
        let within = |format: &str| -> Result<Option<Option<u32>>, ProviderError> {
            for take in &ask.takes {
                if formats::matches(&take.format, format) {
                    return bound(&ask.limits_for(take), size.unwrap_or_default()).map(Some);
                }
            }
            Ok(None)
        };
        let longer = size.map(|(width, height)| width.max(height));
        let played = match (within(look.format)?, longer) {
            (Some(Some(most)), Some(longer)) => longer <= most,
            // What it is bounded by cannot be held against a picture whose size is not known.
            (Some(Some(_)), None) | (None, _) => false,
            (Some(None), _) => true,
        };
        let larger = match (within(look.format)?.flatten(), longer) {
            (Some(most), Some(longer)) if longer > most => vec![format!(
                "its longer side is {longer} pixels, past the {most} asked"
            )],
            _ => Vec::new(),
        };
        answer.original = Some(Original {
            format: (item.format.as_deref() != Some(look.format)).then(|| look.format.to_string()),
            played,
            differs: larger,
            measures: size.map(measures).unwrap_or_default(),
        });
        if let Holds::Nothing(_, why) = &look.holds {
            answer.why.push(why.clone());
        }
        if played {
            return Ok(answer);
        }
        let Some((size, longer)) = size.zip(longer) else {
            return Ok(answer);
        };
        let writes = look::written_in(look.alpha());
        let mut taken = None;
        for format in writes {
            if let Some(most) = within(format)? {
                taken = Some((format, most));
                break;
            }
        }
        // To who takes none of them, or says nothing, what could be made is said all the same.
        let (format, most) = match taken {
            Some((format, most)) => (format, most),
            None => (writes[0], bound(&ask.limits, size)?),
        };
        let made = Made {
            format,
            edge: longer.min(most.unwrap_or(MAX_EDGE)).min(MAX_EDGE),
        };
        answer
            .offers
            .push(offer(&look, size, made, taken.is_some()));
        Ok(answer)
    }

    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        mut lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let none = || error::not_found("no such picture of this item");
        if !supported(&item) || wanted.unit != Some(0) {
            return Err(none());
        }
        let kept = format!("{KEPT}/{}", wanted.key);
        if let Some(bytes) = recalled(&mut *lent, &kept)? {
            return Ok(Memory::new(bytes).into_object());
        }
        let mut stream = lent.open(0)?;
        let mut from = Reader::new(&mut *stream);
        let look = look::look(&mut from, item.format.as_deref())?;
        let size = look.size().ok_or_else(none)?;
        let made = Made::of(&wanted.key, size.0.max(size.1)).ok_or_else(none)?;
        let picture = match &look.holds {
            Holds::Tiled(heif) => heic::draw(&mut *lent, &mut from, heif, made.edge)?,
            _ => look::picture(&mut from, &look)?.within(made.edge),
        };
        let bytes = picture.written(made.format)?;
        // One not kept is made again.
        let _ = keep(&mut *lent, &kept, &bytes);
        Ok(Memory::new(bytes).into_object())
    }
}
