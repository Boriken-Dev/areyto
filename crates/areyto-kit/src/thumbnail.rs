//! A picture fitted to an edge: decoded (JPEG, PNG, WebP, GIF, BMP, TIFF), turned as it says, made no larger than the
//! edge on its longer side, and encoded as JPEG, or as PNG when it has transparency.

use std::io::Read;

use areyto_api::guatiao::Bytes;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::models::Image;
use areyto_api::{ByteStream, error, formats};

pub use crate::picture::{MAX_SIDE, QUALITY};
use crate::picture::{Picture, format_of};
use crate::{Reader, from_io};

/// The largest encoded picture read, in bytes.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `bytes`, a picture, no larger than `edge` pixels on its longer side.
///
/// A smaller picture is not enlarged. A JPEG that already fits is answered as it is; anything else is encoded again:
/// as PNG when a pixel is not fully opaque, else as JPEG at [`QUALITY`].
///
/// # Errors
///
/// `bad_value` for an `edge` of 0, a format this build does not decode, a picture that does not decode, or one wider
/// or taller than [`MAX_SIDE`].
pub fn fit(bytes: &[u8], edge: u32) -> Result<Image, ProviderError> {
    if edge == 0 {
        return Err(error::bad_value("an edge of 0 pixels"));
    }
    let whole = Picture::read(bytes)?;
    let (width, height) = whole.size();
    if width.max(height) <= edge && format_of(bytes) == Some(formats::JPEG) {
        return Ok(Image {
            mime: formats::JPEG.to_string(),
            bytes: Bytes(bytes.to_vec()),
        });
    }
    written(whole, edge)
}

/// `picture` no larger than `edge` pixels on its longer side, as PNG when a pixel is not fully opaque, else as JPEG.
///
/// # Errors
///
/// `bad_value` for an `edge` of 0.
pub fn written(picture: Picture, edge: u32) -> Result<Image, ProviderError> {
    if edge == 0 {
        return Err(error::bad_value("an edge of 0 pixels"));
    }
    let fitted = picture.within(edge);
    let mime = if fitted.translucent() {
        formats::PNG
    } else {
        formats::JPEG
    };
    Ok(Image {
        mime: mime.to_string(),
        bytes: Bytes(fitted.written(mime)?),
    })
}

/// Reads `stream` whole, at most [`MAX_BYTES`], and [`fit`]s it.
///
/// # Errors
///
/// `refused` for a stream longer than [`MAX_BYTES`]; what reading answers; what [`fit`] answers.
pub fn fit_stream(stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
    let bytes = read_capped(Reader::new(stream), MAX_BYTES)?;
    fit(&bytes, edge)
}

/// `reader` read to its end, refused when longer than `max` bytes.
///
/// # Errors
///
/// `refused` past `max`; what reading answers, as [`from_io`] turns it.
pub fn read_capped(reader: impl Read, max: u64) -> Result<Vec<u8>, ProviderError> {
    let mut bytes = Vec::new();
    reader
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| from_io(&e))?;
    if bytes.len() as u64 > max {
        return Err(error::refused(&format!(
            "a picture larger than {max} bytes"
        )));
    }
    Ok(bytes)
}
