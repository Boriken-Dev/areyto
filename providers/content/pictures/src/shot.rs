//! What a picture's EXIF says about the shot: when, where, with what.

use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::guatiao::Timestamp;
use areyto_api::guatiao::library::ProviderError;
use areyto_kit::{dates, from_io};
use exif::{DateTime, Exif, In, Tag, Value};

use crate::{format, raw};

/// The most of a file read looking for its EXIF: a TIFF-based RAW is read whole up to it.
pub const MAX_READ: u64 = 64 * 1024 * 1024;

/// When, where and with what a picture was taken, as far as its EXIF says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shot {
    /// The moment, UTC, and the offset it was written with (`-04:00`) when the EXIF has one.
    pub taken: Option<(Timestamp, Option<String>)>,
    /// Latitude and longitude in degrees, altitude in metres.
    pub point: Option<(f64, f64, Option<f64>)>,
    /// How far off the point may be, in metres.
    pub accuracy_m: Option<f64>,
    /// The camera: model, prefixed by its maker unless the model names it.
    pub camera: Option<String>,
    /// The lens model.
    pub lens: Option<String>,
    /// Focal length, millimetres.
    pub focal_mm: Option<f64>,
    /// The f-number.
    pub aperture: Option<f64>,
    /// ISO sensitivity.
    pub iso: Option<u32>,
    /// Pixel width and height.
    pub size: Option<(u32, u32)>,
}

impl Shot {
    /// Whether the EXIF said anything this reads.
    pub fn is_empty(&self) -> bool {
        *self == Shot::default()
    }
}

/// A reader that fails, rather than reads on, past `MAX_READ` bytes.
struct Capped<R> {
    inner: R,
    at: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= MAX_READ {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "no EXIF in the first 64 MiB",
            ));
        }
        let room = usize::try_from(MAX_READ - self.at).unwrap_or(usize::MAX);
        let take = buf.len().min(room);
        let n = self.inner.read(&mut buf[..take])?;
        self.at += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Capped<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.at = self.inner.seek(pos)?;
        Ok(self.at)
    }
}

fn exif_error(e: exif::Error) -> Option<ProviderError> {
    match e {
        // A picture without EXIF is a picture.
        exif::Error::NotFound(_) | exif::Error::BlankValue(_) => None,
        exif::Error::Io(e) => Some(from_io(&e)),
        exif::Error::InvalidFormat("Unknown image format") => {
            Some(error::bad_value("not a picture"))
        }
        e => Some(error::bad_value(&format!("unreadable EXIF: {e}"))),
    }
}

/// Reads the EXIF of the picture `reader` holds: `None` when it has none.
pub fn read(mut reader: impl Read + Seek) -> Result<Option<Shot>, ProviderError> {
    let mut head = Vec::new();
    reader
        .by_ref()
        .take(16)
        .read_to_end(&mut head)
        .and_then(|_| reader.rewind())
        .map_err(|e| from_io(&e))?;
    match crate::sniff(&head) {
        // Its tags are in the JPEG inside.
        Some(format::RAF) => match raw::look(&mut reader)?.inner {
            Some(inner) => container(Cursor::new(raw::bytes(&mut reader, &inner)?)),
            None => Ok(None),
        },
        Some(format::RW2 | format::ORF) => container(raw::AsTiff::new(reader, &head)),
        // Its tags are in boxes of Canon's own.
        Some(format::CR3) => Ok(None),
        _ => container(reader),
    }
}

fn container(reader: impl Read + Seek) -> Result<Option<Shot>, ProviderError> {
    let mut buffered = BufReader::new(Capped {
        inner: reader,
        at: 0,
    });
    match exif::Reader::new().read_from_container(&mut buffered) {
        Ok(exif) => Ok(Some(shot(&exif))),
        Err(e) => match exif_error(e) {
            None => Ok(None),
            Some(e) => Err(e),
        },
    }
}

fn field(exif: &Exif, tag: Tag) -> Option<&Value> {
    exif.get_field(tag, In::PRIMARY).map(|f| &f.value)
}

fn ascii(exif: &Exif, tag: Tag) -> Option<String> {
    let Some(Value::Ascii(parts)) = field(exif, tag) else {
        return None;
    };
    let text = String::from_utf8_lossy(parts.first()?);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn rational(exif: &Exif, tag: Tag, index: usize) -> Option<f64> {
    let value = match field(exif, tag)? {
        Value::Rational(r) => r.get(index)?.to_f64(),
        Value::SRational(r) => r.get(index)?.to_f64(),
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// Degrees from the three rationals EXIF writes them as, signed by their reference letter.
fn degrees(exif: &Exif, tag: Tag, reference: Tag, negative: char) -> Option<f64> {
    let d = rational(exif, tag, 0)?;
    let m = rational(exif, tag, 1).unwrap_or(0.0);
    let s = rational(exif, tag, 2).unwrap_or(0.0);
    let value = d + m / 60.0 + s / 3600.0;
    let sign = match ascii(exif, reference) {
        Some(r) if r.starts_with(negative) => -1.0,
        _ => 1.0,
    };
    Some(sign * value)
}

fn taken(exif: &Exif) -> Option<(Timestamp, Option<String>)> {
    let (date_tag, offset_tag, subsec_tag) = if field(exif, Tag::DateTimeOriginal).is_some() {
        (
            Tag::DateTimeOriginal,
            Tag::OffsetTimeOriginal,
            Tag::SubSecTimeOriginal,
        )
    } else {
        (
            Tag::DateTimeDigitized,
            Tag::OffsetTimeDigitized,
            Tag::SubSecTimeDigitized,
        )
    };
    let Some(Value::Ascii(parts)) = field(exif, date_tag) else {
        return None;
    };
    let mut when = DateTime::from_ascii(parts.first()?).ok()?;
    if let Some(Value::Ascii(sub)) = field(exif, subsec_tag) {
        let _ = sub.first().map(|s| when.parse_subsec(s));
    }
    let mut zone = None;
    if let Some(Value::Ascii(offset)) = field(exif, offset_tag)
        && let Some(text) = offset.first().filter(|o| when.parse_offset(o).is_ok())
    {
        zone = Some(
            String::from_utf8_lossy(text)
                .trim_end_matches('\0')
                .to_string(),
        );
    }
    let day = dates::date(
        i32::from(when.year),
        Some(u32::from(when.month)),
        Some(u32::from(when.day)),
    )?;
    let clock = i64::from(when.hour) * 3600 + i64::from(when.minute) * 60 + i64::from(when.second);
    let offset = i64::from(when.offset.unwrap_or(0)) * 60;
    let seconds = day
        .start
        .seconds()
        .checked_add(clock)?
        .checked_sub(offset)?;
    let at = Timestamp::from_unix(seconds, when.nanosecond.unwrap_or(0)).ok()?;
    Some((at, zone))
}

fn camera(exif: &Exif) -> Option<String> {
    let make = ascii(exif, Tag::Make);
    let model = ascii(exif, Tag::Model);
    match (make, model) {
        (Some(make), Some(model)) => {
            let first = make
                .split_whitespace()
                .next()
                .unwrap_or(&make)
                .to_lowercase();
            if model.to_lowercase().starts_with(&first) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (make, model) => model.or(make),
    }
}

fn shot(exif: &Exif) -> Shot {
    let point = match (
        degrees(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, 'S'),
        degrees(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, 'W'),
    ) {
        (Some(lat), Some(lon))
            if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
        {
            let below = matches!(field(exif, Tag::GPSAltitudeRef), Some(Value::Byte(b)) if b.first() == Some(&1));
            let alt = rational(exif, Tag::GPSAltitude, 0).map(|a| if below { -a } else { a });
            Some((lat, lon, alt))
        }
        _ => None,
    };
    let uint = |tag: Tag| field(exif, tag).and_then(|v| v.get_uint(0));
    Shot {
        taken: taken(exif),
        point,
        accuracy_m: point.and(rational(exif, Tag::GPSHPositioningError, 0)),
        camera: camera(exif),
        lens: ascii(exif, Tag::LensModel),
        focal_mm: rational(exif, Tag::FocalLength, 0),
        aperture: rational(exif, Tag::FNumber, 0),
        iso: uint(Tag::PhotographicSensitivity),
        size: uint(Tag::PixelXDimension).zip(uint(Tag::PixelYDimension)),
    }
}
