//! A picture fitted to a size and written in a format the caller draws, for a content type's
//! [`unit`](areyto_api::ContentType::unit): a comic's page, a photograph.

use std::io::Cursor;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::Unit;
use areyto_api::{error, formats};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};

/// WebP.
pub const WEBP: &str = "image/webp";
/// GIF.
pub const GIF: &str = "image/gif";

/// The formats a fitted picture is written in, in the order chosen when the caller names none of them first.
pub const WRITES: [&str; 3] = [formats::JPEG, formats::PNG, WEBP];

/// The most pixels a fitted picture may have on its longer side.
pub const MAX_EDGE: u32 = 8192;

/// The most bytes a picture may take decoded: a picture larger than this is refused, not read.
pub const MAX_DECODED: u64 = 512 * 1024 * 1024;

/// The MIME type of a picture's bytes, by their signature; `None` for bytes this does not tell.
pub fn format_of(bytes: &[u8]) -> Option<&'static str> {
    let format = image::guess_format(bytes).ok()?;
    Some(match format {
        ImageFormat::Jpeg => formats::JPEG,
        ImageFormat::Png => formats::PNG,
        ImageFormat::WebP => WEBP,
        ImageFormat::Gif => GIF,
        ImageFormat::Bmp => "image/bmp",
        ImageFormat::Avif => "image/avif",
        ImageFormat::Tiff => "image/tiff",
        _ => return None,
    })
}

/// Whether `format` is one of `takes` (patterns such as `image/*` allowed); an empty `takes` takes any.
pub fn taken(takes: &[String], format: &str) -> bool {
    takes.is_empty() || takes.iter().any(|t| formats::matches(t, format))
}

/// The format a fitted picture is written in: the first of `takes` this writes, else JPEG when `takes` is empty or
/// a pattern, PNG for a picture with transparency.
fn output(takes: &[String], alpha: bool) -> Option<&'static str> {
    if takes.is_empty() {
        return Some(if alpha { formats::PNG } else { formats::JPEG });
    }
    takes.iter().find_map(|t| {
        let fits = |f: &&str| formats::matches(t, f);
        // A pattern names several: transparency keeps PNG first.
        if alpha {
            [formats::PNG, WEBP, formats::JPEG].into_iter().find(fits)
        } else {
            WRITES.into_iter().find(fits)
        }
    })
}

/// The widest or tallest picture decoded, in pixels.
pub const MAX_SIDE: u32 = 16_384;

/// The quality JPEG is written at, 1 to 100.
pub const QUALITY: u8 = 85;

/// The picture `bytes` hold, within [`MAX_SIDE`] and [`MAX_DECODED`].
pub(crate) fn decoded(bytes: &[u8]) -> Result<DynamicImage, ProviderError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| crate::from_io(&e))?;
    if reader.format().is_none() {
        return Err(error::bad_value("not a picture this build decodes"));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| error::bad_value(&format!("a picture that does not decode: {e}")))
}

/// `picture` no larger than `edge` on its longer side; never enlarged.
pub(crate) fn within(picture: DynamicImage, edge: u32) -> DynamicImage {
    if picture.width().max(picture.height()) > edge {
        picture.thumbnail(edge, edge)
    } else {
        picture
    }
}

/// Whether a pixel of `picture` is not fully opaque.
pub(crate) fn translucent(picture: &DynamicImage) -> bool {
    picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p.0[3] < u8::MAX)
}

/// `picture` written as `format`, one of [`WRITES`]: JPEG at [`QUALITY`], without its transparency.
pub(crate) fn written(picture: &DynamicImage, format: &str) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::new();
    match format {
        formats::PNG => picture.write_to(&mut Cursor::new(&mut out), ImageFormat::Png),
        WEBP => DynamicImage::ImageRgba8(picture.to_rgba8())
            .write_to(&mut Cursor::new(&mut out), ImageFormat::WebP),
        _ => JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&picture.to_rgb8()),
    }
    .map_err(|e| error::internal(&format!("the picture could not be written: {e}")))?;
    Ok(out)
}

/// `bytes`, a picture, as [`Unit`]: as they are when no `edge` is asked and their format is one of `takes`, else
/// decoded, made no larger than `edge` pixels on the longer side (never larger than it was), and written in the
/// first of `takes` this writes ([`WRITES`]).
///
/// # Errors
///
/// `bad_value` for bytes that are no picture this reads; `refused` for an `edge` of 0 or over [`MAX_EDGE`], a
/// picture over [`MAX_DECODED`] decoded, or `takes` naming no format this writes.
pub fn fit(bytes: &[u8], edge: Option<u32>, takes: &[String]) -> Result<Unit, ProviderError> {
    if let Some(edge) = edge
        && !(1..=MAX_EDGE).contains(&edge)
    {
        return Err(error::refused(&format!(
            "an edge of {edge} pixels: from 1 to {MAX_EDGE}"
        )));
    }
    let own = format_of(bytes);
    if edge.is_none()
        && let Some(own) = own.filter(|f| taken(takes, f))
    {
        let size = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()
            .and_then(|r| r.into_dimensions().ok());
        return Ok(Unit {
            format: own.to_string(),
            bytes: bytes.to_vec().into(),
            path: None,
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
        });
    }
    let picture = decoded(bytes)?;
    let alpha = translucent(&picture);
    let to = output(takes, alpha).ok_or_else(|| {
        error::refused(&format!(
            "none of the formats asked ({}) is one this writes ({})",
            takes.join(", "),
            WRITES.join(", ")
        ))
    })?;
    let picture = match edge {
        Some(edge) => within(picture, edge),
        None => picture,
    };
    let out = written(&picture, to)?;
    Ok(Unit {
        format: to.to_string(),
        bytes: out.into(),
        path: None,
        width: Some(picture.width()),
        height: Some(picture.height()),
    })
}
