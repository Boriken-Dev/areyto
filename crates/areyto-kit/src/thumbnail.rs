//! A picture fitted to an edge: decoded (JPEG, PNG, WebP, GIF, BMP), made no larger than the edge on its longer side,
//! and encoded as JPEG, or as PNG when it has transparency.

use std::io::{Cursor, Read};

use areyto_api::guatiao::Bytes;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::models::Image;
use areyto_api::{ByteStream, error, formats};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};

use crate::{Reader, from_io};

/// The largest encoded picture read, in bytes.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The widest or tallest picture decoded, in pixels.
pub const MAX_SIDE: u32 = 16_384;

/// The quality JPEG is written at, 1 to 100.
pub const QUALITY: u8 = 85;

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
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| from_io(&e))?;
    let format = reader
        .format()
        .ok_or_else(|| error::bad_value("not a picture this build decodes"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    let mut reader = reader;
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|e| error::bad_value(&format!("a picture that does not decode: {e}")))?;
    let fits = picture.width().max(picture.height()) <= edge;
    if fits && format == ImageFormat::Jpeg {
        return Ok(Image {
            mime: formats::JPEG.to_string(),
            bytes: Bytes(bytes.to_vec()),
        });
    }
    let fitted = if fits {
        picture
    } else {
        picture.thumbnail(edge, edge)
    };
    encode(&fitted)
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

fn encode(picture: &DynamicImage) -> Result<Image, ProviderError> {
    let mut out = Vec::new();
    let translucent =
        picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p.0[3] < u8::MAX);
    let mime = if translucent {
        picture
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .map_err(|e| error::internal(&format!("a PNG not written: {e}")))?;
        formats::PNG
    } else {
        JpegEncoder::new_with_quality(&mut out, QUALITY)
            .encode_image(&picture.to_rgb8())
            .map_err(|e| error::internal(&format!("a JPEG not written: {e}")))?;
        formats::JPEG
    };
    Ok(Image {
        mime: mime.to_string(),
        bytes: Bytes(out),
    })
}
