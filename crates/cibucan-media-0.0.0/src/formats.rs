//! Formats are MIME types with parameters, as text: `video/mp2t; codecs="avc1.640028,mp4a.40.2"`, `image/png`.
//!
//! Text crosses every boundary, so an engine can name a format this build has never heard of. [`Format`] reads one;
//! a pattern (`image/*`, `*/*`) stands for every format of that top-level type. The `codecs` parameter is
//! [RFC 6381](https://www.rfc-editor.org/rfc/rfc6381)'s list: what the tracks of an item of that format are coded in.
//! [`codec`] names a codec the way the planner compares them (`h264`, `aac`); [`family_of`] reads RFC 6381's
//! spellings into those names, and [`tag_of`] writes them back.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

/// Well-known formats, as their MIME types.
pub mod known {
    /// MPEG transport stream: what HLS segments are.
    pub const MPEG_TS: &str = "video/mp2t";
    /// MP4; an engine writing it as a stream writes it fragmented.
    pub const MP4: &str = "video/mp4";
    /// MP4 holding sound alone.
    pub const AUDIO_MP4: &str = "audio/mp4";
    /// Matroska.
    pub const MATROSKA: &str = "video/x-matroska";
    /// Matroska holding sound alone.
    pub const AUDIO_MATROSKA: &str = "audio/x-matroska";
    /// WebM, Matroska's subset for the web.
    pub const WEBM: &str = "video/webm";
    /// MP3 frames one after another.
    pub const MP3: &str = "audio/mpeg";
    /// AAC frames one after another, each with its own header (ADTS).
    pub const ADTS: &str = "audio/aac";
    /// JPEG.
    pub const JPEG: &str = "image/jpeg";
    /// PNG.
    pub const PNG: &str = "image/png";
    /// WebP.
    pub const WEBP: &str = "image/webp";
    /// A portable pixmap (`P6`): colour pictures uncompressed.
    pub const PPM: &str = "image/x-portable-pixmap";
    /// A portable graymap (`P5`): grey pictures uncompressed.
    pub const PGM: &str = "image/x-portable-graymap";
}

/// Codecs by the names the planner compares: one name a codec, whatever its profile or level.
pub mod codec {
    /// MPEG-2 video.
    pub const MPEG2: &str = "mpeg2video";
    /// H.264 / AVC.
    pub const H264: &str = "h264";
    /// H.265 / HEVC.
    pub const HEVC: &str = "hevc";
    /// AV1.
    pub const AV1: &str = "av1";
    /// VP9.
    pub const VP9: &str = "vp9";
    /// VP8.
    pub const VP8: &str = "vp8";
    /// MPEG-1 video.
    pub const MPEG1: &str = "mpeg1video";
    /// MPEG-4 Part 2.
    pub const MPEG4: &str = "mpeg4";
    /// VC-1.
    pub const VC1: &str = "vc1";
    /// AAC.
    pub const AAC: &str = "aac";
    /// Dolby Digital.
    pub const AC3: &str = "ac3";
    /// Dolby Digital Plus.
    pub const EAC3: &str = "eac3";
    /// Dolby AC-4.
    pub const AC4: &str = "ac4";
    /// MPEG-1 Audio Layer II.
    pub const MP2: &str = "mp2";
    /// MPEG-1 Audio Layer III.
    pub const MP3: &str = "mp3";
    /// Opus.
    pub const OPUS: &str = "opus";
    /// FLAC.
    pub const FLAC: &str = "flac";
    /// DTS, with or without its lossless part.
    pub const DTS: &str = "dts";
    /// Dolby TrueHD.
    pub const TRUEHD: &str = "truehd";
    /// Sound as its samples, of any width.
    pub const PCM: &str = "pcm";
    /// Vorbis.
    pub const VORBIS: &str = "vorbis";
}

/// What a codec codes, or a limit applies to.
pub mod medium {
    /// Moving or still pictures.
    pub const PICTURE: &str = "picture";
    /// Sound.
    pub const SOUND: &str = "sound";
}

/// The codecs of pictures, by [`codec`]'s names.
const PICTURE_CODECS: [&str; 9] = [
    codec::MPEG2,
    codec::H264,
    codec::HEVC,
    codec::AV1,
    codec::VP9,
    codec::VP8,
    codec::MPEG1,
    codec::MPEG4,
    codec::VC1,
];

/// The medium a codec named as in [`codec`] codes: `picture` or `sound`, or `None` for one this build does not know.
pub fn medium_of(family: &str) -> Option<&'static str> {
    if PICTURE_CODECS.contains(&family) {
        return Some(medium::PICTURE);
    }
    const SOUND: [&str; 12] = [
        codec::AAC,
        codec::AC3,
        codec::EAC3,
        codec::AC4,
        codec::MP2,
        codec::MP3,
        codec::OPUS,
        codec::FLAC,
        codec::DTS,
        codec::TRUEHD,
        codec::PCM,
        codec::VORBIS,
    ];
    SOUND.contains(&family).then_some(medium::SOUND)
}

/// The codec an RFC 6381 entry (`avc1.640028`, `mp4a.40.2`, `ec-3`) or one of [`codec`]'s names stands for. An entry
/// this build does not know is answered as itself, lowercased, so two spellings of an unknown codec still compare.
pub fn family_of(entry: &str) -> String {
    let entry = entry.trim().to_ascii_lowercase();
    let (head, rest) = match entry.split_once('.') {
        Some((head, rest)) => (head, rest),
        None => (entry.as_str(), ""),
    };
    let family = match head {
        "avc1" | "avc3" | "h264" => codec::H264,
        "hvc1" | "hev1" | "hevc" | "h265" => codec::HEVC,
        "av01" | "av1" => codec::AV1,
        "vp09" | "vp9" => codec::VP9,
        "mp2v" | "mpeg2video" => codec::MPEG2,
        // MPEG-4 Systems object types: 0x60 to 0x65 are MPEG-2 video.
        "mp4v" if matches!(rest, "60" | "61" | "62" | "63" | "64" | "65") => codec::MPEG2,
        "mp4v" if rest.eq_ignore_ascii_case("6a") => codec::MPEG1,
        "mp4v" if rest.split('.').next() == Some("20") => codec::MPEG4,
        "vp08" | "vp8" => codec::VP8,
        "vc-1" | "vc1" => codec::VC1,
        "dtsc" | "dtsh" | "dtsl" | "dtse" | "dtsx" | "dts" => codec::DTS,
        "mlpa" | "truehd" => codec::TRUEHD,
        "mp4a" => match rest.split('.').next().unwrap_or_default() {
            "40" | "66" | "67" | "68" => codec::AAC,
            "6b" | "69" => codec::MP3,
            _ => return entry.clone(),
        },
        "ac-3" | "ac3" => codec::AC3,
        "ec-3" | "eac3" => codec::EAC3,
        "ac-4" | "ac4" => codec::AC4,
        "mp2" => codec::MP2,
        "mp3" => codec::MP3,
        "aac" => codec::AAC,
        "opus" | "op" => codec::OPUS,
        "flac" | "fl" => codec::FLAC,
        _ => return entry.clone(),
    };
    family.to_string()
}

/// How a codec named as in [`codec`] is written in a `codecs` parameter: the RFC 6381 entry players read, without a
/// profile or level where the codec has none to say. A name this build does not know is written as it is.
pub fn tag_of(family: &str) -> String {
    match family {
        codec::H264 => "avc1",
        codec::HEVC => "hvc1",
        codec::AV1 => "av01",
        codec::VP9 => "vp09",
        codec::MPEG2 => "mp4v.61",
        codec::AAC => "mp4a.40.2",
        codec::MP3 => "mp4a.6b",
        codec::AC3 => "ac-3",
        codec::EAC3 => "ec-3",
        codec::AC4 => "ac-4",
        codec::MP2 => "mp2",
        codec::MPEG1 => "mp4v.6a",
        codec::MPEG4 => "mp4v.20",
        codec::VC1 => "vc-1",
        codec::DTS => "dtsc",
        codec::TRUEHD => "mlpa",
        codec::OPUS => "opus",
        codec::FLAC => "flac",
        other => other,
    }
    .to_string()
}

/// The one codec a format of sound alone holds by being that format (`audio/mpeg` is MP3), when it says no other.
pub fn implied_codec(essence: &str) -> Option<&'static str> {
    match essence {
        known::MP3 => Some(codec::MP3),
        known::ADTS => Some(codec::AAC),
        "audio/flac" => Some(codec::FLAC),
        "audio/opus" => Some(codec::OPUS),
        "audio/ac3" => Some(codec::AC3),
        "audio/eac3" => Some(codec::EAC3),
        _ => None,
    }
}

/// Why a text is not a format.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FormatError {
    /// No `/` between a type and a subtype, or one of them empty.
    NoType,
    /// A parameter with no `=`, or a quoted value never closed.
    BadParameter,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FormatError::NoType => "a format is `type/subtype`",
            FormatError::BadParameter => "a format's parameter is `name=value`",
        })
    }
}

impl core::error::Error for FormatError {}

/// A format, read: its type and subtype, lowercased, and its parameters in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    essence: String,
    parameters: Vec<(String, String)>,
}

impl Format {
    /// Reads `text`.
    ///
    /// # Errors
    ///
    /// [`FormatError`] when it is not `type/subtype` followed by `; name=value` parameters.
    pub fn parse(text: &str) -> Result<Format, FormatError> {
        let mut parts = split_parameters(text)?.into_iter();
        let essence = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
        let Some((kind, sub)) = essence.split_once('/') else {
            return Err(FormatError::NoType);
        };
        if kind.is_empty() || sub.is_empty() || sub.contains('/') {
            return Err(FormatError::NoType);
        }
        let mut parameters = Vec::new();
        for part in parts {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (name, value) = part.split_once('=').ok_or(FormatError::BadParameter)?;
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .unwrap_or(value);
            parameters.push((name.trim().to_ascii_lowercase(), value.to_string()));
        }
        Ok(Format {
            essence,
            parameters,
        })
    }

    /// A format of this essence (`video/mp4`) with these codecs, by [`codec`]'s names, written as RFC 6381 entries.
    pub fn with_codecs(essence: &str, families: &[String]) -> Format {
        let mut format = Format {
            essence: essence.to_ascii_lowercase(),
            parameters: Vec::new(),
        };
        if !families.is_empty() {
            let tags: Vec<String> = families.iter().map(|family| tag_of(family)).collect();
            format
                .parameters
                .push(("codecs".to_string(), tags.join(",")));
        }
        format
    }

    /// `type/subtype`, lowercased.
    pub fn essence(&self) -> &str {
        &self.essence
    }

    /// The top-level type: `video`, `audio`, `image`, `application`, or `*`.
    pub fn top(&self) -> &str {
        self.essence.split('/').next().unwrap_or_default()
    }

    /// Whether this stands for many formats: `image/*`, `*/*`.
    pub fn is_pattern(&self) -> bool {
        self.essence.ends_with("/*")
    }

    /// A parameter's value, by its name in any case.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.parameters
            .iter()
            .find(|(have, _)| *have == name)
            .map(|(_, value)| value.as_str())
    }

    /// The codecs the `codecs` parameter lists, as [`codec`]'s names, in its order. Empty when it says none.
    pub fn codecs(&self) -> Vec<String> {
        self.parameter("codecs")
            .map(|list| {
                list.split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .map(family_of)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The codecs an item of this format is in: those listed, else the one its essence implies.
    pub fn codecs_or_implied(&self) -> Vec<String> {
        let listed = self.codecs();
        if !listed.is_empty() {
            return listed;
        }
        implied_codec(&self.essence)
            .map(|family| alloc::vec![family.to_string()])
            .unwrap_or_default()
    }

    /// The first codec of `medium` this format lists or implies.
    pub fn codec_of(&self, of: &str) -> Option<String> {
        self.codecs_or_implied()
            .into_iter()
            .find(|family| medium_of(family) == Some(of))
    }

    /// Whether this essence, as a pattern or not, covers `essence`.
    pub fn covers_essence(&self, essence: &str) -> bool {
        let essence = essence.to_ascii_lowercase();
        if self.essence == "*/*" || self.essence == essence {
            return true;
        }
        match self.essence.strip_suffix("/*") {
            Some(top) => essence.split('/').next() == Some(top),
            None => false,
        }
    }

    /// Whether `format` is one of the formats this stands for: its essence is covered, and when this lists codecs,
    /// every codec `format` lists is among them.
    pub fn covers(&self, format: &Format) -> bool {
        if !self.covers_essence(&format.essence) {
            return false;
        }
        let allowed = self.codecs();
        allowed.is_empty() || format.codecs().iter().all(|have| allowed.contains(have))
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.essence)?;
        for (name, value) in &self.parameters {
            let plain = !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._+".contains(c));
            if plain {
                write!(f, "; {name}={value}")?;
            } else {
                write!(f, "; {name}=\"{value}\"")?;
            }
        }
        Ok(())
    }
}

impl core::str::FromStr for Format {
    type Err = FormatError;

    fn from_str(text: &str) -> Result<Format, FormatError> {
        Format::parse(text)
    }
}

/// `text` cut at every `;` outside a quoted value.
fn split_parameters(text: &str) -> Result<Vec<&str>, FormatError> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (at, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if quoted {
        return Err(FormatError::BadParameter);
    }
    parts.push(&text[start..]);
    Ok(parts)
}

/// Whether the pattern `pattern` covers the format `format`, both as text. A text that is not a format covers and is
/// covered by nothing.
pub fn matches(pattern: &str, format: &str) -> bool {
    match (Format::parse(pattern), Format::parse(format)) {
        (Ok(pattern), Ok(format)) => pattern.covers(&format),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_reads_its_essence_and_its_codecs_in_any_spelling() {
        let format =
            Format::parse("Video/MP4; codecs=\"avc1.640028, mp4a.40.2\"").expect("a format");
        assert_eq!(format.essence(), "video/mp4");
        assert_eq!(format.codecs(), ["h264", "aac"]);
        assert_eq!(format.codec_of(medium::SOUND).as_deref(), Some("aac"));
        assert_eq!(
            format.to_string(),
            "video/mp4; codecs=\"avc1.640028, mp4a.40.2\""
        );
    }

    #[test]
    fn a_pattern_covers_every_format_of_its_type_and_only_the_codecs_it_lists() {
        assert!(matches("image/*", "image/png"));
        assert!(!matches("image/*", "video/mp4"));
        assert!(matches("*/*", "audio/mpeg"));
        assert!(matches(
            "video/mp2t; codecs=\"avc1,hvc1,mp4a.40.2\"",
            "video/mp2t; codecs=\"avc1.64001f,mp4a.40.2\""
        ));
        assert!(!matches(
            "video/mp2t; codecs=\"avc1,mp4a.40.2\"",
            "video/mp2t; codecs=\"mp4v.61,ac-3\""
        ));
        assert!(!matches("video", "video/mp4"));
    }

    #[test]
    fn text_that_is_not_a_format_is_refused() {
        assert_eq!(Format::parse("video"), Err(FormatError::NoType));
        assert_eq!(Format::parse("/mp4"), Err(FormatError::NoType));
        assert_eq!(
            Format::parse("video/mp4; codecs=\"avc1"),
            Err(FormatError::BadParameter)
        );
        assert_eq!(
            Format::parse("video/mp4; codecs"),
            Err(FormatError::BadParameter)
        );
    }

    #[test]
    fn a_container_of_one_sound_says_its_codec() {
        let mp3 = Format::parse(known::MP3).expect("a format");
        assert_eq!(mp3.codecs_or_implied(), ["mp3"]);
        assert_eq!(family_of("ec-3"), "eac3");
        assert_eq!(family_of("mp4v.61"), "mpeg2video");
        assert_eq!(family_of("x-unknown.1"), "x-unknown.1");
        assert_eq!(family_of("dtsh"), "dts");
        assert_eq!(family_of("mp4v.20.9"), "mpeg4");
        for family in [
            codec::VP8,
            codec::MPEG1,
            codec::MPEG4,
            codec::VC1,
            codec::DTS,
            codec::TRUEHD,
            codec::PCM,
            codec::VORBIS,
        ] {
            assert_eq!(family_of(&tag_of(family)), family);
            assert!(medium_of(family).is_some(), "{family}");
        }
        assert_eq!(tag_of(codec::H264), "avc1");
    }

    #[test]
    fn written_codecs_read_back_as_the_same_codecs() {
        let format = Format::with_codecs(known::MPEG_TS, &["h264".to_string(), "aac".to_string()]);
        let again = Format::parse(&format.to_string()).expect("a format");
        assert_eq!(again.codecs(), ["h264", "aac"]);
    }
}
