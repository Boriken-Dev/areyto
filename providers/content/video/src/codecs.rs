//! What a track's codec is, exactly: the `codecs` parameter a client compares (RFC 6381), its profile, level and bit
//! depth, and whether its picture is interlaced, read from a container's codec private data: `avcC`, `hvcC`, `av1C`,
//! VP9's features, an MPEG-2 sequence extension, AAC's AudioSpecificConfig, and the Windows structures behind
//! Matroska's `V_MS/VFW/FOURCC` (`BITMAPINFOHEADER`) and `A_MS/ACM` (`WAVEFORMATEX`), which AVI carries too. A program
//! stream has no such thing: its pictures and sound say what they are in their own headers.

use areyto_api::guatiao::Map;
use areyto_api::shape::detail;

/// A codec, as far as its private data says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Codec {
    /// Its short name: `h264`, `hevc`, `vc1`, `ac3`.
    pub name: String,
    /// The `codecs` parameter: `avc1.640028`.
    pub codecs: Option<String>,
    /// Its profile, as its specification names it.
    pub profile: Option<String>,
    /// Its level, as its specification writes it.
    pub level: Option<String>,
    /// Bits per sample.
    pub bit_depth: Option<u32>,
    /// Whether the picture is interlaced.
    pub interlaced: Option<bool>,
    /// The Windows four-character code or format tag it was named by, for `V_MS/VFW/FOURCC` and `A_MS/ACM`.
    pub tag: Option<String>,
}

impl Codec {
    fn named(name: &str, codecs: Option<&str>) -> Codec {
        Codec {
            name: name.to_string(),
            codecs: codecs.map(String::from),
            ..Codec::default()
        }
    }

    /// Writes what is known into a track's detail.
    pub fn fill(&self, out: &mut Map) {
        if let Some(codecs) = &self.codecs {
            out.set(detail::CODECS, codecs.as_str());
        }
        if let Some(profile) = &self.profile {
            out.set(detail::PROFILE, profile.as_str());
        }
        if let Some(level) = &self.level {
            out.set(detail::LEVEL, level.as_str());
        }
        if let Some(depth) = self.bit_depth {
            out.set(detail::BIT_DEPTH, u64::from(depth));
        }
        if let Some(interlaced) = self.interlaced {
            out.set(detail::INTERLACED, interlaced);
        }
        if let Some(tag) = &self.tag {
            out.set("tag", tag.as_str());
        }
    }
}

fn avc_profile(idc: u8) -> Option<&'static str> {
    Some(match idc {
        66 => "Baseline",
        77 => "Main",
        88 => "Extended",
        100 => "High",
        110 => "High 10",
        122 => "High 4:2:2",
        244 => "High 4:4:4 Predictive",
        44 => "CAVLC 4:4:4 Intra",
        _ => return None,
    })
}

/// AVC from its profile, constraint flags and level, the sample entry naming it (`avc1`, `avc3`).
pub fn avc(entry: &str, profile: u8, constraints: u8, level: u8, bit_depth: Option<u8>) -> Codec {
    let depth = bit_depth.map(u32::from).or(match profile {
        66 | 77 | 88 | 100 => Some(8),
        _ => None,
    });
    Codec {
        name: "h264".to_string(),
        codecs: Some(format!("{entry}.{profile:02x}{constraints:02x}{level:02x}")),
        profile: avc_profile(profile).map(String::from),
        level: Some(format!("{}.{}", level / 10, level % 10)),
        bit_depth: depth,
        ..Codec::default()
    }
}

/// AVC from an `avcC` box's body (Matroska's `V_MPEG4/ISO/AVC` private data).
pub fn avc_config(bytes: &[u8]) -> Option<Codec> {
    let (&profile, &constraints, &level) = (bytes.get(1)?, bytes.get(2)?, bytes.get(3)?);
    // The high profiles carry the bit depth after the parameter sets.
    let mut at = 5;
    let sets = usize::from(*bytes.get(at)? & 0x1f);
    at += 1;
    let skip = |at: &mut usize, count: usize| -> Option<()> {
        for _ in 0..count {
            let len = usize::from(u16::from_be_bytes([*bytes.get(*at)?, *bytes.get(*at + 1)?]));
            *at += 2 + len;
        }
        Some(())
    };
    let depth = (|| {
        skip(&mut at, sets)?;
        let pictures = usize::from(*bytes.get(at)?);
        at += 1;
        skip(&mut at, pictures)?;
        matches!(profile, 100 | 110 | 122 | 144 | 244)
            .then(|| bytes.get(at + 1).map(|b| (b & 0x07) + 8))
            .flatten()
    })();
    Some(avc("avc1", profile, constraints, level, depth))
}

fn hevc_profile(idc: u8) -> Option<&'static str> {
    Some(match idc {
        1 => "Main",
        2 => "Main 10",
        3 => "Main Still Picture",
        4 => "Range Extensions",
        _ => return None,
    })
}

/// What HEVC's decoder configuration says, as fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HevcConfig {
    /// `general_profile_space`.
    pub profile_space: u8,
    /// `general_tier_flag`.
    pub high_tier: bool,
    /// `general_profile_idc`.
    pub profile: u8,
    /// `general_profile_compatibility_flags`, as written.
    pub compatibility: [u8; 4],
    /// `general_constraint_indicator_flags`, as written.
    pub constraints: [u8; 6],
    /// `general_level_idc`.
    pub level: u8,
    /// `bitDepthLumaMinus8` plus 8.
    pub bit_depth: u8,
    /// Whether it holds its video, sequence and picture parameter sets.
    pub holds_parameter_sets: bool,
}

/// HEVC as ISO/IEC 14496-15 Annex E writes it. `entry` is the sample entry when the container names one (`hvc1`,
/// `hev1`); otherwise `hvc1` when the configuration holds every parameter set, else `hev1` (they come in band).
pub fn hevc(config: &HevcConfig, entry: Option<&str>) -> Codec {
    let entry = entry.unwrap_or(if config.holds_parameter_sets {
        "hvc1"
    } else {
        "hev1"
    });
    let space = match config.profile_space {
        1 => "A",
        2 => "B",
        3 => "C",
        _ => "",
    };
    let compatibility = u32::from_be_bytes(config.compatibility).reverse_bits();
    let mut constraints: Vec<String> = config
        .constraints
        .iter()
        .map(|b| format!("{b:X}"))
        .collect();
    while constraints.last().is_some_and(|c| c == "0") {
        constraints.pop();
    }
    let mut codecs = format!(
        "{entry}.{space}{}.{compatibility:X}.{}{}",
        config.profile,
        if config.high_tier { "H" } else { "L" },
        config.level
    );
    for c in constraints {
        codecs.push('.');
        codecs.push_str(&c);
    }
    let level = u32::from(config.level);
    Codec {
        name: "hevc".to_string(),
        codecs: Some(codecs),
        profile: hevc_profile(config.profile).map(String::from),
        level: Some(format!("{}.{}", level / 30, (level % 30) / 3)),
        bit_depth: Some(u32::from(config.bit_depth)),
        ..Codec::default()
    }
}

/// HEVC from an `hvcC` box's body (Matroska's `V_MPEGH/ISO/HEVC` private data).
pub fn hevc_config(bytes: &[u8]) -> Option<Codec> {
    if bytes.len() < 23 {
        return None;
    }
    let first = bytes[1];
    let mut held = [false; 3];
    let mut at = 23;
    for _ in 0..bytes[22] {
        let kind = *bytes.get(at)? & 0x3f;
        let count = u16::from_be_bytes([*bytes.get(at + 1)?, *bytes.get(at + 2)?]);
        at += 3;
        for _ in 0..count {
            let len = usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
            at += 2 + len;
        }
        if let Some(slot) = kind
            .checked_sub(32)
            .and_then(|i| held.get_mut(usize::from(i)))
        {
            *slot = count > 0;
        }
    }
    let config = HevcConfig {
        profile_space: first >> 6,
        high_tier: first & 0x20 != 0,
        profile: first & 0x1f,
        compatibility: bytes[2..6].try_into().ok()?,
        constraints: bytes[6..12].try_into().ok()?,
        level: bytes[12],
        bit_depth: (bytes[17] & 0x07) + 8,
        holds_parameter_sets: held.iter().all(|h| *h),
    };
    Some(hevc(&config, None))
}

/// AV1 from its sequence profile, level, tier and bit depth.
pub fn av1(
    profile: u8,
    level: u8,
    high_tier: bool,
    high_bitdepth: bool,
    twelve_bit: bool,
) -> Codec {
    let depth = match (high_bitdepth, twelve_bit) {
        (true, true) => 12,
        (true, false) => 10,
        _ => 8,
    };
    Codec {
        name: "av1".to_string(),
        codecs: Some(format!(
            "av01.{profile}.{level:02}{}.{depth:02}",
            if high_tier { "H" } else { "M" }
        )),
        profile: Some(
            match profile {
                0 => "Main",
                1 => "High",
                _ => "Professional",
            }
            .to_string(),
        ),
        bit_depth: Some(depth),
        ..Codec::default()
    }
}

/// AV1 from an `av1C` box's body (Matroska's `V_AV1` private data).
pub fn av1_config(bytes: &[u8]) -> Option<Codec> {
    let (a, b) = (*bytes.get(1)?, *bytes.get(2)?);
    Some(av1(
        a >> 5,
        a & 0x1f,
        b & 0x80 != 0,
        b & 0x40 != 0,
        b & 0x20 != 0,
    ))
}

/// VP9 from its profile, level and bit depth.
pub fn vp9(profile: u8, level: u8, depth: u8) -> Codec {
    Codec {
        name: "vp9".to_string(),
        codecs: Some(format!("vp09.{profile:02}.{level:02}.{depth:02}")),
        profile: Some(profile.to_string()),
        level: Some(format!("{}.{}", level / 10, level % 10)),
        bit_depth: Some(u32::from(depth)),
        ..Codec::default()
    }
}

/// VP9 from Matroska's private data, a list of features (1 profile, 2 level, 3 bit depth); `vp9` alone without it.
pub fn vp9_private(bytes: Option<&[u8]>) -> Codec {
    let (mut profile, mut level, mut depth) = (None, None, None);
    let mut at = 0;
    let bytes = bytes.unwrap_or_default();
    while let (Some(&id), Some(&len)) = (bytes.get(at), bytes.get(at + 1)) {
        let value = bytes.get(at + 2).copied();
        match (id, len) {
            (1, 1) => profile = value,
            (2, 1) => level = value,
            (3, 1) => depth = value,
            _ => {}
        }
        at += 2 + usize::from(len);
    }
    match (profile, level, depth) {
        (Some(p), Some(l), Some(d)) => vp9(p, l, d),
        _ => Codec::named("vp9", Some("vp9")),
    }
}

/// MPEG-2 video from its sequence header and extension (Matroska's `V_MPEG2` private data): profile, level, and
/// whether the sequence is interlaced.
pub fn mpeg2_private(bytes: Option<&[u8]>) -> Codec {
    let mut codec = Codec::named("mpeg2", Some("mp4v.61"));
    let bytes = bytes.unwrap_or_default();
    // The sequence extension: start code 0xB5, its id (1) in the next byte's high nibble.
    let extension = bytes
        .windows(6)
        .find(|w| w[..4] == [0, 0, 1, 0xb5] && w[4] >> 4 == 1);
    if let Some(w) = extension {
        let (profile, level) = (w[4] & 0x07, w[5] >> 4);
        codec.profile = Some(
            match profile {
                5 => "Simple",
                4 => "Main",
                3 => "SNR Scalable",
                2 => "Spatially Scalable",
                1 => "High",
                _ => "4:2:2",
            }
            .to_string(),
        );
        codec.level = Some(
            match level {
                10 => "Low",
                8 => "Main",
                6 => "High 1440",
                4 => "High",
                _ => "other",
            }
            .to_string(),
        );
        codec.codecs = Some(
            match profile {
                5 => "mp4v.60",
                1 => "mp4v.64",
                _ => "mp4v.61",
            }
            .to_string(),
        );
        codec.interlaced = Some(w[5] & 0x08 == 0);
        codec.bit_depth = Some(8);
    }
    codec
}

/// The codec a `BITMAPINFOHEADER` names (Matroska's `V_MS/VFW/FOURCC` private data) by its four-character code.
pub fn bitmap_info(bytes: Option<&[u8]>) -> Codec {
    let Some(code) = bytes.and_then(|b| b.get(16..20)) else {
        return Codec::named("v_ms/vfw/fourcc", None);
    };
    let tag = String::from_utf8_lossy(code)
        .trim_matches(['\0', ' '])
        .to_string();
    let (name, codecs) = match tag.to_ascii_uppercase().as_str() {
        "WVC1" => ("vc1", Some("vc-1")),
        "WMV3" => ("wmv3", Some("vc-1")),
        "WMV1" | "WMV2" => ("wmv", None),
        "XVID" | "DIVX" | "DX50" | "FMP4" | "MP4V" | "MP4S" | "M4S2" | "3IV2" => {
            ("mpeg4", Some("mp4v.20"))
        }
        "DIV3" | "DIV4" | "DIV5" | "DIV6" | "MP43" | "AP41" | "COL1" => ("msmpeg4v3", None),
        "MP42" => ("msmpeg4v2", None),
        "H264" | "X264" | "AVC1" => ("h264", Some("avc1")),
        "HEVC" | "HVC1" => ("hevc", Some("hvc1")),
        "MJPG" => ("mjpeg", None),
        "MPG1" => ("mpeg1", Some("mp4v.6a")),
        "MPG2" | "MPEG" => ("mpeg2", Some("mp4v.61")),
        _ => ("unknown", None),
    };
    Codec {
        name: name.to_string(),
        codecs: codecs.map(String::from),
        tag: Some(tag),
        ..Codec::default()
    }
}

fn wave_tag(tag: u16) -> (&'static str, Option<&'static str>) {
    match tag {
        0x0001 => ("pcm", Some("1")),
        0x0003 => ("pcm_float", Some("3")),
        0x0050 => ("mp2", Some("mp4a.69")),
        0x0055 => ("mp3", Some("mp3")),
        0x00ff | 0x1610 | 0x706d | 0xa106 => ("aac", Some("mp4a.40.2")),
        0x0160 | 0x0161 => ("wma", None),
        0x0162 => ("wmapro", None),
        0x2000 => ("ac3", Some("ac-3")),
        0x2001 => ("dts", Some("dtsc")),
        0x566f | 0x674f..=0x6751 | 0x676f..=0x6771 => ("vorbis", Some("vorbis")),
        0xf1ac => ("flac", Some("flac")),
        _ => ("unknown", None),
    }
}

/// The codec a `WAVEFORMATEX` names (Matroska's `A_MS/ACM` private data) by its format tag, an extensible one by
/// its sub-format.
pub fn wave_format(bytes: Option<&[u8]>) -> Codec {
    let word = |b: &[u8], at: usize| Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
    let Some(bytes) = bytes else {
        return Codec::named("a_ms/acm", None);
    };
    let Some(mut tag) = word(bytes, 0) else {
        return Codec::named("a_ms/acm", None);
    };
    if tag == 0xfffe
        && let Some(sub) = word(bytes, 24)
    {
        tag = sub;
    }
    let (name, codecs) = wave_tag(tag);
    Codec {
        name: name.to_string(),
        codecs: codecs.map(String::from),
        bit_depth: word(bytes, 14).map(u32::from).filter(|d| *d > 0),
        tag: Some(format!("0x{tag:04X}")),
        ..Codec::default()
    }
}

fn aac_profile(object: u8) -> Option<&'static str> {
    Some(match object {
        1 => "Main",
        2 => "LC",
        3 => "SSR",
        4 => "LTP",
        5 => "HE-AAC",
        29 => "HE-AAC v2",
        _ => return None,
    })
}

/// AAC from its audio object type.
pub fn aac(object: u8) -> Codec {
    Codec {
        name: "aac".to_string(),
        codecs: Some(format!("mp4a.40.{object}")),
        profile: aac_profile(object).map(String::from),
        ..Codec::default()
    }
}

/// AAC from an AudioSpecificConfig (Matroska's `A_AAC` private data), or by the codec id's profile without one.
pub fn aac_config(bytes: Option<&[u8]>, id: &str) -> Codec {
    let object = bytes.and_then(|b| {
        let first = *b.first()? >> 3;
        if first == 31 {
            let next = u16::from_be_bytes([*b.first()?, *b.get(1)?]);
            u8::try_from(32 + ((next >> 5) & 0x3f)).ok()
        } else {
            Some(first)
        }
    });
    let object = object.or(match id.rsplit('/').next() {
        Some("MAIN") => Some(1),
        Some("LC") => Some(2),
        Some("SSR") => Some(3),
        Some("LTP") => Some(4),
        Some("SBR") => Some(5),
        _ => None,
    });
    object.map_or_else(|| Codec::named("aac", Some("mp4a.40")), aac)
}

/// A Matroska track's codec from its codec id and private data.
pub fn matroska(id: &str, private: Option<&[u8]>) -> Codec {
    let known = |name: &str, codecs: Option<&str>| Codec::named(name, codecs);
    let starts = |prefix: &str| id == prefix || id.starts_with(&format!("{prefix}/"));
    match id {
        "V_MPEG4/ISO/AVC" => private
            .and_then(avc_config)
            .unwrap_or(known("h264", Some("avc1"))),
        "V_MPEGH/ISO/HEVC" => private
            .and_then(hevc_config)
            .unwrap_or(known("hevc", Some("hev1"))),
        "V_AV1" => private
            .and_then(av1_config)
            .unwrap_or(known("av1", Some("av01"))),
        "V_VP8" => known("vp8", Some("vp8")),
        "V_VP9" => vp9_private(private),
        "V_MPEG1" => known("mpeg1", Some("mp4v.6a")),
        "V_MPEG2" => mpeg2_private(private),
        "V_MS/VFW/FOURCC" => bitmap_info(private),
        "A_MS/ACM" => wave_format(private),
        "A_OPUS" => known("opus", Some("opus")),
        "A_VORBIS" => known("vorbis", Some("vorbis")),
        "A_FLAC" => known("flac", Some("flac")),
        "A_AC3" => known("ac3", Some("ac-3")),
        "A_EAC3" => known("eac3", Some("ec-3")),
        "A_TRUEHD" => known("truehd", Some("mlpa")),
        "A_MPEG/L3" => known("mp3", Some("mp3")),
        "A_MPEG/L2" => known("mp2", Some("mp4a.69")),
        _ if starts("V_MPEG4/ISO") => known("mpeg4", Some("mp4v.20")),
        _ if starts("A_AAC") => aac_config(private, id),
        _ if starts("A_DTS") => known("dts", Some(if id == "A_DTS" { "dtsc" } else { "dtsh" })),
        _ if starts("A_PCM") => known("pcm", Some("1")),
        "S_TEXT/UTF8" => known("subrip", None),
        "S_TEXT/ASS" => known("ass", None),
        "S_TEXT/SSA" => known("ssa", None),
        "S_TEXT/WEBVTT" => known("webvtt", Some("wvtt")),
        "S_HDMV/PGS" => known("pgs", None),
        "S_VOBSUB" => known("vobsub", None),
        other => known(&other.to_ascii_lowercase(), None),
    }
}

/// What a picture's own header says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Picture {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    /// Frames a second as a fraction.
    pub frame_rate: Option<(u64, u64)>,
    /// The shape it is shown in, `16:9`, when that is not its pixels'.
    pub aspect: Option<String>,
}

/// What a sound's own frame header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sound {
    pub codec: Codec,
    pub channels: u32,
    pub rate: u32,
}

/// Where the start code of `code` begins in `bytes`.
fn start_code(bytes: &[u8], code: impl Fn(u8) -> bool) -> Option<usize> {
    bytes
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && code(w[3]))
}

/// The picture of MPEG-1 or MPEG-2 video from its sequence header: MPEG-2 when a sequence extension follows it.
pub(crate) fn mpeg_picture(bytes: &[u8]) -> Option<Picture> {
    let header = bytes.get(start_code(bytes, |c| c == 0xb3)?..)?;
    let b = header.get(4..8)?;
    let mut width = u32::from(b[0]) << 4 | u32::from(b[1] >> 4);
    let mut height = u32::from(b[1] & 0x0f) << 8 | u32::from(b[2]);
    let (shape, rate) = (b[3] >> 4, b[3] & 0x0f);
    let mut frame_rate = match rate {
        1 => Some((24_000, 1_001)),
        2 => Some((24, 1)),
        3 => Some((25, 1)),
        4 => Some((30_000, 1_001)),
        5 => Some((30, 1)),
        6 => Some((50, 1)),
        7 => Some((60_000, 1_001)),
        8 => Some((60, 1)),
        _ => None,
    };
    // The extension comes before the first group or picture.
    let until = start_code(header, |c| c == 0xb8 || c == 0x00).unwrap_or(header.len());
    let extension = header[..until]
        .windows(10)
        .find(|w| w[..4] == [0, 0, 1, 0xb5] && w[4] >> 4 == 1);
    let codec = match extension {
        Some(w) => {
            width |= u32::from((w[5] & 1) << 1 | w[6] >> 7) << 12;
            height |= u32::from(w[6] >> 5 & 3) << 12;
            let (n, d) = (u64::from(w[9] >> 5 & 3), u64::from(w[9] & 0x1f));
            frame_rate = frame_rate.map(|(num, den)| (num * (n + 1), den * (d + 1)));
            mpeg2_private(Some(w))
        }
        None => matroska("V_MPEG1", None),
    };
    let aspect = match (extension.is_some(), shape) {
        (true, 2) => Some("4:3"),
        (true, 3) | (false, 3 | 6) => Some("16:9"),
        (true, 4) => Some("2.21:1"),
        // MPEG-1 gives a pixel's shape; these are what 4:3 television's come to.
        (false, 8 | 12) => Some("4:3"),
        _ => None,
    };
    (width > 0 && height > 0).then(|| Picture {
        codec,
        width,
        height,
        frame_rate,
        aspect: aspect.map(String::from),
    })
}

/// The bits of a byte string, from the first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.take(1)? == 1)
    }

    /// An unsigned Exp-Golomb number.
    fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.take(zeros)?)
    }

    /// A signed one.
    fn signed(&mut self) -> Option<i64> {
        let code = i64::from(self.golomb()?);
        Some(if code % 2 == 1 {
            (code + 1) / 2
        } else {
            -(code / 2)
        })
    }
}

/// The most of a sequence parameter set read, in bytes.
const SPS_BYTES: usize = 512;
/// The largest side of a picture taken at its word, in pixels.
const MOST_SIDE: u64 = 16_384;

fn scaling_list(bits: &mut Bits<'_>, length: u32) -> Option<()> {
    let (mut last, mut next) = (8, 8);
    for _ in 0..length {
        if next != 0 {
            next = (last + bits.signed()?).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

fn ratio(width: u64, height: u64) -> String {
    let (mut common, mut rest) = (width, height);
    while rest != 0 {
        (common, rest) = (rest, common % rest);
    }
    let common = common.max(1);
    format!("{}:{}", width / common, height / common)
}

/// The picture of H.264 in a byte stream, from its sequence parameter set (ITU-T H.264 7.3.2.1 and E.1.1).
pub(crate) fn h264_picture(bytes: &[u8]) -> Option<Picture> {
    let from = start_code(bytes, |c| c & 0x9f == 0x07)? + 4;
    let unit = bytes.get(from..)?;
    let unit = &unit[..unit.len().min(SPS_BYTES)];
    let until = unit
        .windows(3)
        .position(|w| w == [0, 0, 1])
        .unwrap_or(unit.len());
    // A byte of 3 after two of 0 is there to keep start codes out, and is no part of it.
    let mut plain = Vec::with_capacity(until);
    for &byte in &unit[..until] {
        if byte == 3 && plain.ends_with(&[0, 0]) {
            continue;
        }
        plain.push(byte);
    }
    let mut bits = Bits {
        bytes: &plain,
        at: 0,
    };
    let profile = u8::try_from(bits.take(8)?).ok()?;
    let constraints = u8::try_from(bits.take(8)?).ok()?;
    let level = u8::try_from(bits.take(8)?).ok()?;
    bits.golomb()?;
    let (mut chroma, mut depth) = (1, None);
    if matches!(
        profile,
        44 | 83 | 86 | 100 | 110 | 118 | 122 | 128 | 134 | 135 | 138 | 139 | 244
    ) {
        chroma = bits.golomb()?;
        if chroma == 3 {
            bits.flag()?;
        }
        depth = u8::try_from(bits.golomb()?.checked_add(8)?).ok();
        bits.golomb()?;
        bits.flag()?;
        if bits.flag()? {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.flag()? {
                    scaling_list(&mut bits, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.golomb()?;
    match bits.golomb()? {
        0 => {
            bits.golomb()?;
        }
        1 => {
            bits.flag()?;
            bits.signed()?;
            bits.signed()?;
            let count = bits.golomb()?;
            if count > 255 {
                return None;
            }
            for _ in 0..count {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.golomb()?;
    bits.flag()?;
    let across = u64::from(bits.golomb()?) + 1;
    let down = u64::from(bits.golomb()?) + 1;
    let frames_only = bits.flag()?;
    if !frames_only {
        bits.flag()?;
    }
    bits.flag()?;
    let fields = if frames_only { 1 } else { 2 };
    let (mut width, mut height) = (across * 16, down * 16 * fields);
    if bits.flag()? {
        let (step_x, step_y) = match chroma {
            1 => (2, 2 * fields),
            2 => (2, fields),
            _ => (1, fields),
        };
        let (left, right) = (u64::from(bits.golomb()?), u64::from(bits.golomb()?));
        let (top, bottom) = (u64::from(bits.golomb()?), u64::from(bits.golomb()?));
        width = width.checked_sub((left + right) * step_x)?;
        height = height.checked_sub((top + bottom) * step_y)?;
    }
    if width == 0 || height == 0 || width > MOST_SIDE || height > MOST_SIDE {
        return None;
    }
    let mut picture = Picture {
        codec: Codec {
            interlaced: Some(!frames_only),
            ..avc("avc1", profile, constraints, level, depth)
        },
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        ..Picture::default()
    };
    // What the usability information says, when the set holds it.
    let mut said = || -> Option<()> {
        if !bits.flag()? {
            return None;
        }
        if bits.flag()? {
            let (x, y) = match bits.take(8)? {
                255 => (bits.take(16)?, bits.take(16)?),
                1 => (1, 1),
                2 => (12, 11),
                3 => (10, 11),
                4 => (16, 11),
                5 => (40, 33),
                6 => (24, 11),
                7 => (20, 11),
                8 => (32, 11),
                9 => (80, 33),
                10 => (18, 11),
                11 => (15, 11),
                12 => (64, 33),
                13 => (160, 99),
                14 => (4, 3),
                15 => (3, 2),
                16 => (2, 1),
                _ => (0, 0),
            };
            if x != y && x > 0 && y > 0 {
                picture.aspect = Some(ratio(width * u64::from(x), height * u64::from(y)));
            }
        }
        if bits.flag()? {
            bits.flag()?;
        }
        if bits.flag()? {
            bits.take(4)?;
            if bits.flag()? {
                bits.take(24)?;
            }
        }
        if bits.flag()? {
            bits.golomb()?;
            bits.golomb()?;
        }
        if bits.flag()? {
            let units = u64::from(bits.take(32)?);
            let scale = u64::from(bits.take(32)?);
            if units > 0 && scale > 0 {
                picture.frame_rate = Some((scale, units * 2));
            }
        }
        Some(())
    };
    said();
    Some(picture)
}

/// The first MPEG audio frame's header in `bytes`: layer, rate and channels. A header is taken when the frame it
/// measures is followed by another like it, or runs past the bytes.
pub(crate) fn mpeg_sound(bytes: &[u8]) -> Option<Sound> {
    const RATES: [u32; 3] = [44_100, 48_000, 32_000];
    const ONE: [[u32; 14]; 3] = [
        [
            32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        [
            32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
    ];
    const LOW: [[u32; 14]; 2] = [
        [
            32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let header = |at: usize| -> Option<(u8, u8, u32, u32, usize)> {
        let h = bytes.get(at..at + 4)?;
        if h[0] != 0xff || h[1] & 0xe0 != 0xe0 {
            return None;
        }
        let version = h[1] >> 3 & 3;
        let layer = 4 - (h[1] >> 1 & 3);
        let (bit_rate, rate) = (usize::from(h[2] >> 4), usize::from(h[2] >> 2 & 3));
        if version == 1 || layer == 4 || bit_rate == 0 || bit_rate == 15 || rate == 3 {
            return None;
        }
        let kbps = match version {
            3 => ONE[usize::from(layer - 1)][bit_rate - 1],
            _ => LOW[usize::from(layer > 1)][bit_rate - 1],
        };
        let rate = RATES[rate] >> [2, 0, 1, 0][usize::from(version)];
        let padding = u32::from(h[2] >> 1 & 1);
        let length = match layer {
            1 => (12_000 * kbps / rate + padding) * 4,
            3 if version != 3 => 72_000 * kbps / rate + padding,
            _ => 144_000 * kbps / rate + padding,
        };
        let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
        Some((
            version,
            layer,
            rate,
            channels,
            usize::try_from(length).ok()?,
        ))
    };
    (0..bytes.len()).find_map(|at| {
        let (version, layer, rate, channels, length) = header(at)?;
        if at + length + 4 <= bytes.len() {
            let next = header(at + length)?;
            (next.0 == version && next.1 == layer && next.2 == rate).then_some(())?;
        }
        let codec = match layer {
            1 => Codec::named("mp1", None),
            2 => matroska("A_MPEG/L2", None),
            _ => matroska("A_MPEG/L3", None),
        };
        Some(Sound {
            codec,
            channels,
            rate,
        })
    })
}

/// The first AC-3 frame's header in `bytes` (ETSI TS 102 366 4.4).
pub(crate) fn ac3_sound(bytes: &[u8]) -> Option<Sound> {
    (0..bytes.len()).find_map(|at| {
        let h = bytes.get(at..at + 8)?;
        let (rate, size, id) = (h[4] >> 6, h[4] & 0x3f, h[5] >> 3);
        if h[..2] != [0x0b, 0x77] || rate == 3 || size > 37 || id > 10 {
            return None;
        }
        let mut bits = Bits {
            bytes: &h[6..],
            at: 0,
        };
        let mode = bits.take(3)?;
        if mode & 1 == 1 && mode != 1 {
            bits.take(2)?;
        }
        if mode & 4 != 0 {
            bits.take(2)?;
        }
        if mode == 2 {
            bits.take(2)?;
        }
        let low = bits.take(1)?;
        Some(Sound {
            codec: matroska("A_AC3", None),
            channels: [2, 1, 2, 3, 3, 4, 4, 5][usize::try_from(mode).ok()?] + low,
            rate: [48_000, 44_100, 32_000][usize::from(rate)],
        })
    })
}

/// The first DTS core frame's header in `bytes` (ETSI TS 102 114 5.3).
pub(crate) fn dts_sound(bytes: &[u8]) -> Option<Sound> {
    let at = bytes
        .windows(4)
        .position(|w| w == [0x7f, 0xfe, 0x80, 0x01])?;
    let mut bits = Bits {
        bytes: bytes.get(at + 4..)?,
        at: 0,
    };
    // Frame type, samples, check, blocks and size.
    bits.take(28)?;
    let arranged = bits.take(6)?;
    let rate = bits.take(4)?;
    // Bit rate, five flags, the extension's kind and two flags.
    bits.take(5 + 5 + 3 + 2)?;
    let low = bits.take(2)?;
    let channels =
        *[1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8].get(usize::try_from(arranged).ok()?)?;
    let rate = match rate {
        1 => 8_000,
        2 => 16_000,
        3 => 32_000,
        6 => 11_025,
        7 => 22_050,
        8 => 44_100,
        11 => 12_000,
        12 => 24_000,
        13 => 48_000,
        _ => return None,
    };
    Some(Sound {
        codec: matroska("A_DTS", None),
        channels: channels + u32::from(low == 1 || low == 2),
        rate,
    })
}

/// The first AAC frame with its own header (ADTS) in `bytes`.
pub(crate) fn adts_sound(bytes: &[u8]) -> Option<Sound> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    (0..bytes.len()).find_map(|at| {
        let h = bytes.get(at..at + 4)?;
        if h[0] != 0xff || h[1] & 0xf6 != 0xf0 {
            return None;
        }
        let rate = *RATES.get(usize::from(h[2] >> 2 & 0x0f))?;
        let arranged = u32::from((h[2] & 1) << 2 | h[3] >> 6);
        Some(Sound {
            codec: aac((h[2] >> 6) + 1),
            channels: if arranged == 7 { 8 } else { arranged },
            rate,
        })
    })
}
