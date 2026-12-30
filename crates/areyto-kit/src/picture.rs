//! A picture read, turned as it says, fitted to a size and written in a format the caller draws: a comic's page, a
//! photograph, what a card shows.
//!
//! A picture made smaller is a new file, so what its own file said of it is kept: its turn is done to the pixels, and
//! its RGB colour profile goes with it.

use std::io::{BufRead, Cursor, Seek};

use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::Unit;
use areyto_api::{error, formats};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::metadata::Orientation;
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, ImageResult, Limits,
    RgbImage,
};

/// WebP.
pub const WEBP: &str = "image/webp";
/// GIF.
pub const GIF: &str = "image/gif";
/// TIFF.
pub const TIFF: &str = "image/tiff";

/// The formats a fitted picture is written in, in the order chosen when the caller names none of them first.
pub const WRITES: [&str; 3] = [formats::JPEG, formats::PNG, WEBP];

/// The most pixels a fitted picture may have on its longer side.
pub const MAX_EDGE: u32 = 8192;

/// The most bytes a picture may take decoded: a picture larger than this is refused, not read.
pub const MAX_DECODED: u64 = 512 * 1024 * 1024;

/// The most bytes of a colour profile that goes along with a fitted picture.
const MAX_PROFILE: usize = 1024 * 1024;

/// The MIME type of a picture's bytes, by their signature; `None` for bytes this does not tell.
pub fn format_of(bytes: &[u8]) -> Option<&'static str> {
    named(image::guess_format(bytes).ok()?)
}

fn named(format: ImageFormat) -> Option<&'static str> {
    Some(match format {
        ImageFormat::Jpeg => formats::JPEG,
        ImageFormat::Png => formats::PNG,
        ImageFormat::WebP => WEBP,
        ImageFormat::Gif => GIF,
        ImageFormat::Bmp => "image/bmp",
        ImageFormat::Avif => "image/avif",
        ImageFormat::Tiff => TIFF,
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

fn unread(why: &image::ImageError) -> ProviderError {
    error::bad_value(&format!("a picture that does not decode: {why}"))
}

/// The size `width` by `height` has once turned.
fn sized(width: u32, height: u32, turn: Orientation) -> (u32, u32) {
    match turn {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

/// The size of a picture of `width` by `height` made no longer than `edge` on its longer side; never enlarged.
pub fn fitted((width, height): (u32, u32), edge: u32) -> (u32, u32) {
    let longer = width.max(height).max(1);
    let to = |side: u32| {
        let side = (u64::from(side) * u64::from(edge) + u64::from(longer) / 2) / u64::from(longer);
        u32::try_from(side).unwrap_or(edge).max(1)
    };
    if longer <= edge {
        (width, height)
    } else {
        (to(width), to(height))
    }
}

/// What a picture's header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Its MIME type, by its signature.
    pub format: &'static str,
    /// Its width as it is shown: turned as the file says.
    pub width: u32,
    /// Its height as it is shown.
    pub height: u32,
    /// Whether its pixels can be transparent.
    pub alpha: bool,
}

/// What the header of the picture `reader` holds says, with none of its pixels decoded.
///
/// # Errors
///
/// `bad_value` for bytes that are no picture this reads, or a header cut short.
pub fn header(reader: impl BufRead + Seek) -> Result<Header, ProviderError> {
    let reader = ImageReader::new(reader)
        .with_guessed_format()
        .map_err(|e| crate::from_io(&e))?;
    let format = reader
        .format()
        .and_then(named)
        .ok_or_else(|| error::bad_value("not a picture this build decodes"))?;
    let mut decoder = reader.into_decoder().map_err(|e| unread(&e))?;
    let (width, height) = decoder.dimensions();
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (width, height) = sized(width, height, turn);
    Ok(Header {
        format,
        width,
        height,
        alpha: decoder.color_type().has_alpha(),
    })
}

/// A picture in memory, upright, with the colour profile its file came with.
#[derive(Debug, Clone)]
pub struct Picture {
    pixels: DynamicImage,
    profile: Option<Vec<u8>>,
}

impl Picture {
    /// The picture `bytes` hold, within [`MAX_SIDE`] and [`MAX_DECODED`], turned as its file says.
    ///
    /// # Errors
    ///
    /// `bad_value` for bytes that are no picture this reads, or one past the bounds.
    pub fn read(bytes: &[u8]) -> Result<Picture, ProviderError> {
        Picture::read_turned(bytes, None)
    }

    /// As [`read`](Picture::read), turned by `turn` when it is given, an EXIF orientation from 1 to 8, in place of
    /// what the bytes themselves say: a picture inside another file is turned as that file says.
    ///
    /// # Errors
    ///
    /// As [`read`](Picture::read).
    pub fn read_turned(bytes: &[u8], turn: Option<u8>) -> Result<Picture, ProviderError> {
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
        let mut decoder = reader.into_decoder().map_err(|e| unread(&e))?;
        // The limits are the decoder's to keep for what it takes itself; the pixels are taken here.
        if decoder.total_bytes() > MAX_DECODED {
            return Err(error::refused("a picture of more than 512 MiB decoded"));
        }
        let own = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let profile = decoder.icc_profile().ok().flatten();
        let mut pixels = DynamicImage::from_decoder(decoder).map_err(|e| unread(&e))?;
        pixels.apply_orientation(turn.and_then(Orientation::from_exif).unwrap_or(own));
        Ok(Picture {
            pixels,
            profile: profile.and_then(rgb_profile),
        })
    }

    /// The picture of `width` by `height` whose rows of red, green and blue bytes are `pixels`, with the ICC profile
    /// those are in; none is sRGB.
    ///
    /// # Errors
    ///
    /// `bad_value` when `pixels` is not of that size.
    pub fn of_rgb(
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        profile: Option<Vec<u8>>,
    ) -> Result<Picture, ProviderError> {
        let pixels = RgbImage::from_raw(width, height, pixels)
            .ok_or_else(|| error::bad_value("pixels that are not of the picture's size"))?;
        Ok(Picture {
            pixels: DynamicImage::ImageRgb8(pixels),
            profile: profile.and_then(rgb_profile),
        })
    }

    /// Its width and height, in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.pixels.width(), self.pixels.height())
    }

    /// The picture no larger than `edge` on its longer side; never enlarged.
    #[must_use]
    pub fn within(mut self, edge: u32) -> Picture {
        if self.pixels.width().max(self.pixels.height()) > edge {
            self.pixels = self.pixels.thumbnail(edge, edge);
        }
        self
    }

    /// Whether a pixel of it is not fully opaque.
    pub fn translucent(&self) -> bool {
        self.pixels.color().has_alpha() && self.pixels.to_rgba8().pixels().any(|p| p.0[3] < u8::MAX)
    }

    /// Its bytes written as `format`, one of [`WRITES`]: JPEG at [`QUALITY`], without its transparency.
    ///
    /// # Errors
    ///
    /// `internal` when it could not be written.
    pub fn written(&self, format: &str) -> Result<Vec<u8>, ProviderError> {
        let mut out = Vec::new();
        self.write(format, &mut out)
            .map_err(|e| error::internal(&format!("the picture could not be written: {e}")))?;
        Ok(out)
    }

    fn write(&self, format: &str, out: &mut Vec<u8>) -> ImageResult<()> {
        match format {
            formats::PNG => self
                .pixels
                .write_with_encoder(self.profiled(PngEncoder::new(out))),
            WEBP => self
                .pixels
                .to_rgba8()
                .write_with_encoder(self.profiled(WebPEncoder::new_lossless(out))),
            _ => self
                .pixels
                .to_rgb8()
                .write_with_encoder(self.profiled(JpegEncoder::new_with_quality(out, QUALITY))),
        }
    }

    /// `encoder`, told the picture's profile.
    fn profiled<E: ImageEncoder>(&self, mut encoder: E) -> E {
        // A profile of three colours says nothing of greys.
        if self.pixels.color().has_color()
            && let Some(profile) = &self.profile
        {
            // One a format cannot hold is left out, as it is where there is none.
            let _ = encoder.set_icc_profile(profile.clone());
        }
        encoder
    }

    /// The picture as a [`Unit`], made no larger than `edge` when it is given and written in the first of `takes`
    /// this writes.
    ///
    /// # Errors
    ///
    /// `refused` for `takes` naming no format this writes.
    pub fn unit(self, edge: Option<u32>, takes: &[String]) -> Result<Unit, ProviderError> {
        let to = output(takes, self.translucent()).ok_or_else(|| {
            error::refused(&format!(
                "none of the formats asked ({}) is one this writes ({})",
                takes.join(", "),
                WRITES.join(", ")
            ))
        })?;
        let picture = match edge {
            Some(edge) => self.within(edge),
            None => self,
        };
        let (width, height) = picture.size();
        Ok(Unit {
            format: to.to_string(),
            bytes: picture.written(to)?.into(),
            path: None,
            width: Some(width),
            height: Some(height),
        })
    }
}

/// `profile` when it is one of RGB, which is what is written: a CMYK picture's says nothing of it once converted.
fn rgb_profile(profile: Vec<u8>) -> Option<Vec<u8>> {
    let rgb = profile.get(16..20) == Some(b"RGB ") && profile.len() <= MAX_PROFILE;
    rgb.then_some(profile)
}

/// Refuses an `edge` no picture is fitted to.
///
/// # Errors
///
/// `refused` for one of 0 or over [`MAX_EDGE`].
pub fn check_edge(edge: Option<u32>) -> Result<(), ProviderError> {
    match edge {
        Some(edge) if !(1..=MAX_EDGE).contains(&edge) => Err(error::refused(&format!(
            "an edge of {edge} pixels: from 1 to {MAX_EDGE}"
        ))),
        _ => Ok(()),
    }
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
    check_edge(edge)?;
    if edge.is_none()
        && let Some(own) = format_of(bytes).filter(|f| taken(takes, f))
    {
        let size = header(Cursor::new(bytes)).ok();
        return Ok(Unit {
            format: own.to_string(),
            bytes: bytes.to_vec().into(),
            path: None,
            width: size.as_ref().map(|s| s.width),
            height: size.as_ref().map(|s| s.height),
        });
    }
    Picture::read(bytes)?.unit(edge, takes)
}
