//! A picture fitted to a size and written in a format the caller draws, for a content type's
//! [`unit`](areyto_api::ContentType::unit): a comic's page, a photograph.

use std::io::Cursor;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::Unit;
use areyto_api::{error, formats};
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

fn decoded(bytes: &[u8]) -> Result<DynamicImage, ProviderError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| error::bad_value(&format!("not a picture this can read: {e}")))?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| error::bad_value(&format!("not a picture this can read: {e}")))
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
    let alpha = picture.color().has_alpha();
    let to = output(takes, alpha).ok_or_else(|| {
        error::refused(&format!(
            "none of the formats asked ({}) is one this writes ({})",
            takes.join(", "),
            WRITES.join(", ")
        ))
    })?;
    let picture = match edge {
        Some(edge) if picture.width().max(picture.height()) > edge => picture.thumbnail(edge, edge),
        _ => picture,
    };
    let (picture, kind) = match to {
        formats::PNG => (picture, ImageFormat::Png),
        WEBP => (
            DynamicImage::ImageRgba8(picture.to_rgba8()),
            ImageFormat::WebP,
        ),
        _ => (
            DynamicImage::ImageRgb8(picture.to_rgb8()),
            ImageFormat::Jpeg,
        ),
    };
    let mut out = Cursor::new(Vec::new());
    picture
        .write_to(&mut out, kind)
        .map_err(|e| error::internal(&format!("the picture could not be written: {e}")))?;
    Ok(Unit {
        format: to.to_string(),
        bytes: out.into_inner().into(),
        path: None,
        width: Some(picture.width()),
        height: Some(picture.height()),
    })
}
