//! What a picture's file holds that can be drawn, whatever the catalog calls it.

use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};

use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::{error, formats};
use areyto_kit::from_io;
use areyto_kit::picture::{Header, Picture, header};

use crate::heif::Heif;
use crate::raw::{self, Inner};
use crate::{MAX_PICTURE, format, sniff};

/// How much of a file is read to tell what it is; a picture's header is seldom further in.
const HEAD: u64 = 64 * 1024;

/// What there is to draw of a file.
#[derive(Debug, Clone)]
pub(crate) enum Holds {
    /// The file is a picture this decodes.
    Own(Header),
    /// It is a raw with a finished JPEG inside, shown at this size once turned.
    Raw(Inner, (u32, u32)),
    /// It is a HEIF picture, whose tiles are decoded by a step the node lends.
    Tiled(Box<Heif>),
    /// Nothing, and why: `unsupported` for what this does not draw, else what is wrong with the file; in words.
    Nothing(Status, String),
}

/// A file looked into.
#[derive(Debug, Clone)]
pub(crate) struct Look {
    /// What it is, as its bytes say.
    pub format: &'static str,
    pub holds: Holds,
}

impl Look {
    /// The size of what is drawn, upright.
    pub fn size(&self) -> Option<(u32, u32)> {
        match &self.holds {
            Holds::Own(header) => Some((header.width, header.height)),
            Holds::Raw(_, size) => Some(*size),
            Holds::Tiled(heif) => Some(heif.picture.shown()),
            Holds::Nothing(..) => None,
        }
    }

    /// Whether what is drawn may be transparent.
    pub fn alpha(&self) -> bool {
        matches!(&self.holds, Holds::Own(header) if header.alpha)
    }
}

/// Looks into the file `from`, which the catalog calls `known`.
///
/// # Errors
///
/// `bad_value` for a file that is no picture; what reading answers.
pub(crate) fn look(
    from: &mut (impl Read + Seek),
    known: Option<&str>,
) -> Result<Look, ProviderError> {
    let mut head = Vec::new();
    from.seek(SeekFrom::Start(0))
        .and_then(|_| from.by_ref().take(HEAD).read_to_end(&mut head))
        .map_err(|e| from_io(&e))?;
    let format = sniff(&head).ok_or_else(|| error::bad_value("not a picture this reads"))?;
    if format == format::TIFF || format::RAWS.contains(&format) {
        return tiff(from, format, known);
    }
    let holds = match format {
        format::HEIC => heif(from)?,
        format::AVIF => not_drawn("AVIF pictures are not made smaller here"),
        _ => own(from, &head)?,
    };
    Ok(Look { format, holds })
}

fn not_drawn(why: &str) -> Holds {
    Holds::Nothing(Status::GUATIAO_ERR_UNSUPPORTED, why.to_string())
}

/// A HEIF picture, by what its boxes say; one that makes no sense is nothing, and says why.
fn heif(from: &mut (impl Read + Seek)) -> Result<Holds, ProviderError> {
    let read = crate::heif::read(from).and_then(|heif| {
        crate::heic::drawable(&heif)?;
        Ok(heif)
    });
    match read {
        Ok(heif) => Ok(Holds::Tiled(Box::new(heif))),
        Err(why)
            if matches!(
                why.status,
                Status::GUATIAO_ERR_BAD_VALUE | Status::GUATIAO_ERR_UNSUPPORTED
            ) =>
        {
            Ok(Holds::Nothing(why.status, why.message().to_string()))
        }
        Err(why) => Err(why),
    }
}

/// A TIFF, or a raw: which of them is said by directories that may lie anywhere in the file.
fn tiff(
    from: &mut (impl Read + Seek),
    format: &'static str,
    known: Option<&str>,
) -> Result<Look, ProviderError> {
    let looked = raw::look(from)?;
    // What told the catalog may have been the file's name alone.
    let by_name = || format::RAWS.into_iter().find(|raw| Some(*raw) == known);
    let told = Some(format).filter(|format| *format != format::TIFF);
    let Some(format) = looked.format.or(told).or_else(by_name) else {
        let holds = own(from, &[])?;
        return Ok(Look {
            format: format::TIFF,
            holds,
        });
    };
    let holds = match looked.inner {
        None => not_drawn(&format!(
            "{}: this raw holds no finished picture (a JPEG) of its camera's that is read here, and a sensor's own \
             data is not developed",
            format::title(format)
        )),
        Some(inner) => {
            let size = match inner.turn {
                Some(5..=8) => (inner.height, inner.width),
                Some(_) => (inner.width, inner.height),
                // The raw does not say how it is turned; the JPEG may.
                None => {
                    let bytes = raw::bytes(from, &inner)?;
                    header(Cursor::new(bytes)).map(|h| (h.width, h.height))?
                }
            };
            Holds::Raw(inner, size)
        }
    };
    Ok(Look { format, holds })
}

/// A picture this decodes, by its header: in `head`, else read from the file itself.
fn own(from: &mut (impl Read + Seek), head: &[u8]) -> Result<Holds, ProviderError> {
    if let Ok(found) = header(Cursor::new(head)) {
        return Ok(Holds::Own(found));
    }
    from.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    Ok(match header(BufReader::new(from)) {
        Ok(found) => Holds::Own(found),
        Err(why) => Holds::Nothing(why.status, why.message().to_string()),
    })
}

/// The whole of `from`, at most [`MAX_PICTURE`] bytes.
pub(crate) fn whole(from: &mut (impl Read + Seek)) -> Result<Vec<u8>, ProviderError> {
    let mut bytes = Vec::new();
    from.seek(SeekFrom::Start(0))
        .and_then(|_| from.take(MAX_PICTURE + 1).read_to_end(&mut bytes))
        .map_err(|e| from_io(&e))?;
    if bytes.len() as u64 > MAX_PICTURE {
        return Err(error::refused("a picture larger than 256 MiB"));
    }
    Ok(bytes)
}

/// The picture `look` found in `from`, decoded and upright.
///
/// # Errors
///
/// Why, where there is nothing to draw; what reading and decoding answer.
pub(crate) fn picture(
    from: &mut (impl Read + Seek),
    look: &Look,
) -> Result<Picture, ProviderError> {
    match &look.holds {
        Holds::Own(_) => Picture::read(&whole(from)?),
        Holds::Raw(inner, _) => Picture::read_turned(&raw::bytes(from, inner)?, inner.turn),
        Holds::Tiled(_) => Err(error::unsupported(
            "HEIC: it is decoded by a converter of the node's, which only its outputs are lent",
        )),
        Holds::Nothing(status, why) => Err(ProviderError::new(*status, why)),
    }
}

/// The bytes a client that takes `JPEG` can be given as they are: of a raw whose JPEG needs no turn but its own.
pub(crate) fn finished(
    from: &mut (impl Read + Seek),
    look: &Look,
) -> Result<Option<Vec<u8>>, ProviderError> {
    match &look.holds {
        Holds::Raw(inner, _) if inner.turn.is_none() => raw::bytes(from, inner).map(Some),
        Holds::Raw(inner, _) if inner.turn == Some(1) => {
            let bytes = raw::bytes(from, inner)?;
            // One that says a turn of its own would be turned by whoever shows it.
            let upright = header(Cursor::new(&bytes))
                .is_ok_and(|h| (h.width, h.height) == (inner.width, inner.height))
                && !says_turn(&bytes);
            Ok(upright.then_some(bytes))
        }
        _ => Ok(None),
    }
}

/// Whether the JPEG `bytes` has an EXIF segment, which may turn it.
fn says_turn(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(HEAD as usize)]
        .windows(6)
        .any(|six| six == b"Exif\0\0")
}

/// The formats a fitted picture may be written in, for one that may be transparent or not, best first.
pub(crate) fn written_in(alpha: bool) -> [&'static str; 3] {
    let webp = areyto_kit::picture::WEBP;
    if alpha {
        [formats::PNG, webp, formats::JPEG]
    } else {
        [formats::JPEG, formats::PNG, webp]
    }
}
