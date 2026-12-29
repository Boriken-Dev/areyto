//! A video's container read for its tracks and length: Matroska and WebM through matroska-demuxer, which is given
//! the intact parts of the file (the streams library's `matroska`), MP4 and QuickTime through mp4-atom, reading the
//! `moov` box and seeking past the media data, and MPEG program streams and AVI through the streams library's
//! readers, which look at the ends of a file alone.

use areyto_kit::chapters::Chapter;
use std::io::{Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::formats;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Number, Status, ToValue};
use areyto_api::shape::{self, Track, detail};
use areyto_content_streams::{Short, avi, matroska as parts, program};
use areyto_kit::from_io;
use matroska_demuxer::{FlagInterlaced, MatroskaFile, TrackType};

use crate::codecs::{self, HevcConfig};
use crate::text;
use mp4_atom::{Atom, Codec, Header, Moov, ReadAtom, ReadFrom};

/// The largest `moov` box read: a movie's index of samples, held in memory while it is read.
pub const MAX_MOOV: u64 = 64 * 1024 * 1024;

/// Top-level MP4 boxes passed over looking for `moov`.
const MAX_BOXES: usize = 4096;

/// Top-level MP4 boxes looked at after `moov` for one that runs past the file's end.
const MAX_AFTER: usize = 64;

/// A video container, by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// Matroska.
    Matroska,
    /// WebM, Matroska's web profile.
    WebM,
    /// MP4 and its kin (`m4v`, `3gp`).
    Mp4,
    /// QuickTime.
    QuickTime,
    /// AVI.
    Avi,
    /// MPEG transport stream.
    MpegTs,
    /// MPEG program stream (`mpg`, `vob`), MPEG-1's system stream among them.
    MpegPs,
}

impl Container {
    /// Its name as a probe's `format` fact.
    pub fn name(self) -> &'static str {
        match self {
            Container::Matroska => "matroska",
            Container::WebM => "webm",
            Container::Mp4 => "mp4",
            Container::QuickTime => "quicktime",
            Container::Avi => "avi",
            Container::MpegTs => "mpegts",
            Container::MpegPs => "mpegps",
        }
    }

    /// Its MIME type.
    pub fn mime(self) -> &'static str {
        match self {
            Container::Matroska => formats::MKV,
            Container::WebM => "video/webm",
            Container::Mp4 => formats::MP4,
            Container::QuickTime => "video/quicktime",
            Container::Avi => "video/x-msvideo",
            Container::MpegTs => "video/mp2t",
            Container::MpegPs => "video/mpeg",
        }
    }
}

/// The container of a file from its first bytes.
pub fn sniff(head: &[u8]) -> Option<Container> {
    if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        // The DocType is in the EBML header, before the Segment begins.
        let header = &head[..head.len().min(256)];
        let end = header
            .windows(4)
            .position(|w| w == [0x18, 0x53, 0x80, 0x67])
            .unwrap_or(header.len());
        let webm = header[..end].windows(4).any(|w| w == b"webm");
        return Some(if webm {
            Container::WebM
        } else {
            Container::Matroska
        });
    }
    if head.get(4..8) == Some(b"ftyp") {
        return Some(if head.get(8..12) == Some(b"qt  ") {
            Container::QuickTime
        } else {
            Container::Mp4
        });
    }
    if head
        .get(4..8)
        .is_some_and(|k| k == b"moov" || k == b"mdat" || k == b"wide" || k == b"free")
    {
        return Some(Container::QuickTime);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"AVI ") {
        return Some(Container::Avi);
    }
    if head.first() == Some(&0x47) && head.get(188) == Some(&0x47) {
        return Some(Container::MpegTs);
    }
    if program::sniff(head) {
        return Some(Container::MpegPs);
    }
    None
}

/// What a container says: its tracks, its length, and the first video track's size.
#[derive(Debug, Clone, Default)]
pub struct Streams {
    /// Its tracks, in the container's order.
    pub tracks: Vec<Track>,
    /// How long it plays.
    pub duration_ms: Option<u64>,
    /// The first video track's width and height in pixels.
    pub size: Option<(u64, u64)>,
    /// The title the container carries.
    pub title: Option<String>,
    /// Its chapters: a Matroska file's first edition, an MP4's Nero chapter list.
    pub chapters: Vec<Chapter>,
    /// What of the file could not be read, in words.
    pub notices: Vec<String>,
}

fn track(kind: &str, codec: Option<&str>, detail: Map) -> Track {
    Track {
        kind: kind.to_string(),
        format: None,
        codec: codec.map(String::from),
        detail,
    }
}

fn language(detail: &mut Map, language: Option<&str>) {
    if let Some(lang) = language.filter(|l| !l.is_empty() && *l != "und") {
        detail.set("language", lang);
    }
}

fn demux_error(e: matroska_demuxer::DemuxError) -> ProviderError {
    match e {
        matroska_demuxer::DemuxError::IoError(io) => from_io(&io),
        other => error::bad_value(&format!("not a Matroska file this can read: {other}")),
    }
}

/// Reads a Matroska or WebM file's segment information, tracks and chapters: whatever of them stands whole.
pub fn matroska<R: Read + Seek>(mut reader: R) -> Result<Streams, ProviderError> {
    match matroska_parts(&mut reader, true) {
        Err(why) if why.status == Status::GUATIAO_ERR_BAD_VALUE => {
            // Damaged chapters cost nothing but themselves.
            let mut streams = matroska_parts(&mut reader, false).map_err(|_| why)?;
            streams
                .notices
                .push("its chapters could not be read".to_string());
            Ok(streams)
        }
        read => read,
    }
}

fn matroska_parts<R: Read + Seek>(
    reader: &mut R,
    chapters: bool,
) -> Result<Streams, ProviderError> {
    let wanted = parts::Wanted {
        chapters,
        ..parts::Wanted::default()
    };
    let view = parts::view(reader, wanted)?;
    let short = view.short();
    let file = MatroskaFile::open(view).map_err(demux_error)?;
    let info = file.info();
    let scale_ns = info.timestamp_scale().get() as f64;
    let mut streams = Streams {
        duration_ms: info
            .duration()
            .map(|d| (d * scale_ns / 1_000_000.0).round() as u64),
        title: info.title().map(String::from),
        notices: short.iter().map(ToString::to_string).collect(),
        ..Streams::default()
    };
    let ms = |ns: u64| ns / 1_000_000;
    if let Some(edition) = file
        .chapters()
        .and_then(|editions| editions.iter().find(|e| !e.chapter_atoms().is_empty()))
    {
        streams.chapters = edition
            .chapter_atoms()
            .iter()
            .map(|atom| Chapter {
                start_ms: ms(atom.time_start()),
                end_ms: atom.time_end().map(ms),
                title: atom
                    .displays()
                    .first()
                    .map(|d| d.string().to_string())
                    .unwrap_or_default(),
            })
            .collect();
    }
    for entry in file.tracks() {
        let kind = match entry.track_type() {
            TrackType::Video => shape::track::VIDEO,
            TrackType::Audio => shape::track::AUDIO,
            TrackType::Subtitle => shape::track::SUBTITLE,
            _ => continue,
        };
        let mut detail = Map::new();
        language(&mut detail, entry.language_bcp47().or(entry.language()));
        if let Some(name) = entry.name() {
            detail.set("name", name);
        }
        detail.set("default", entry.flag_default());
        detail.set("forced", entry.flag_forced());
        let mut codec = codecs::matroska(entry.codec_id(), entry.codec_private());
        if let Some(video) = entry.video() {
            let size = (video.pixel_width().get(), video.pixel_height().get());
            detail.set("width", size.0);
            detail.set("height", size.1);
            streams.size = streams.size.or(Some(size));
            codec.interlaced = match video.flag_interlaced() {
                FlagInterlaced::Interlaced => Some(true),
                FlagInterlaced::Progressive => Some(false),
                FlagInterlaced::Unknown => codec.interlaced,
            };
            if let Some(per_frame) = entry.default_duration() {
                let rate = 1e9 / per_frame.get() as f64;
                // Frames a second to a thousandth: 23.976, not 23.976023976.
                if let Ok(rate) = Number::new(&((rate * 1000.0).round() / 1000.0).to_string()) {
                    detail.set(shape::detail::FRAME_RATE, rate);
                }
            }
        }
        codec.fill(&mut detail);
        if let Some(audio) = entry.audio() {
            detail.set("channels", audio.channels().get());
            if let Ok(rate) = audio.sampling_frequency().to_value() {
                detail.set("sample_rate", rate);
            }
        }
        streams.tracks.push(track(kind, Some(&codec.name), detail));
    }
    Ok(streams)
}

fn atom_error(e: mp4_atom::Error) -> ProviderError {
    match e {
        mp4_atom::Error::Io(io) => from_io(&io),
        other => error::bad_value(&format!("not an MP4 file this can read: {other}")),
    }
}

/// An MP4 sample entry's codec name; `None` for one this does not name.
fn mp4_codec(codec: &Codec) -> Option<&'static str> {
    Some(match codec {
        Codec::Avc1(_) | Codec::Avc3(_) => "h264",
        Codec::Hev1(_) | Codec::Hvc1(_) => "hevc",
        Codec::Vp08(_) => "vp8",
        Codec::Vp09(_) => "vp9",
        Codec::Av01(_) => "av1",
        Codec::Jpeg(_) => "mjpeg",
        Codec::Mp4a(_) => "aac",
        Codec::Mp3(_) => "mp3",
        Codec::Opus(_) => "opus",
        Codec::Flac(_) => "flac",
        Codec::Ac3(_) => "ac3",
        Codec::Eac3(_) => "eac3",
        Codec::Tx3g(_) => "tx3g",
        Codec::Wvtt(_) => "webvtt",
        _ => return None,
    })
}

/// What an MP4 sample entry says of its codec exactly; `None` for one this does not read.
fn mp4_detail(codec: &Codec) -> Option<codecs::Codec> {
    let hevc = |hvcc: &mp4_atom::Hvcc, entry: &str| {
        let config = HevcConfig {
            profile_space: hvcc.general_profile_space,
            high_tier: hvcc.general_tier_flag,
            profile: hvcc.general_profile_idc,
            compatibility: hvcc.general_profile_compatibility_flags,
            constraints: hvcc.general_constraint_indicator_flags,
            level: hvcc.general_level_idc,
            bit_depth: hvcc.bit_depth_luma_minus8 + 8,
            holds_parameter_sets: true,
        };
        codecs::hevc(&config, Some(entry))
    };
    let interlaced = |fiel: &Option<mp4_atom::Fiel>| fiel.as_ref().map(|f| f.field_count == 2);
    Some(match codec {
        Codec::Avc1(v) => {
            let c = &v.avcc;
            let depth = c.ext.as_ref().map(|e| e.bit_depth_luma);
            codecs::Codec {
                interlaced: interlaced(&v.fiel),
                ..codecs::avc(
                    "avc1",
                    c.avc_profile_indication,
                    c.profile_compatibility,
                    c.avc_level_indication,
                    depth,
                )
            }
        }
        Codec::Avc3(v) => {
            let c = &v.avcc;
            let depth = c.ext.as_ref().map(|e| e.bit_depth_luma);
            codecs::Codec {
                interlaced: interlaced(&v.fiel),
                ..codecs::avc(
                    "avc3",
                    c.avc_profile_indication,
                    c.profile_compatibility,
                    c.avc_level_indication,
                    depth,
                )
            }
        }
        Codec::Hvc1(v) => codecs::Codec {
            interlaced: interlaced(&v.fiel),
            ..hevc(&v.hvcc, "hvc1")
        },
        Codec::Hev1(v) => codecs::Codec {
            interlaced: interlaced(&v.fiel),
            ..hevc(&v.hvcc, "hev1")
        },
        Codec::Av01(v) => {
            let c = &v.av1c;
            codecs::av1(
                c.seq_profile,
                c.seq_level_idx_0,
                c.seq_tier_0,
                c.high_bitdepth,
                c.twelve_bit,
            )
        }
        Codec::Vp09(v) => codecs::vp9(v.vpcc.profile, v.vpcc.level, v.vpcc.bit_depth),
        Codec::Mp4a(a) => {
            let config = &a.esds.es_desc.dec_config;
            match config.object_type_indication {
                0x40 | 0x66..=0x68 => match &config.dec_specific {
                    Some(specific) if specific.profile > 0 => codecs::aac(specific.profile),
                    _ => codecs::aac(2),
                },
                0x69 | 0x6b => codecs::matroska("A_MPEG/L3", None),
                _ => return None,
            }
        }
        Codec::Mp3(_) => codecs::matroska("A_MPEG/L3", None),
        Codec::Opus(_) => codecs::matroska("A_OPUS", None),
        Codec::Flac(_) => codecs::matroska("A_FLAC", None),
        Codec::Ac3(_) => codecs::matroska("A_AC3", None),
        Codec::Eac3(_) => codecs::matroska("A_EAC3", None),
        Codec::Vp08(_) => codecs::matroska("V_VP8", None),
        _ => return None,
    })
}

/// The movie box of `body`'s bytes. Text in it that is not UTF-8 is mended, and where that is not enough its user
/// data is passed over, which `notices` says.
fn movie_box(
    header: &Header,
    body: &mut [u8],
    notices: &mut Vec<String>,
) -> Result<Moov, ProviderError> {
    let decode = |mut body: &[u8]| Moov::read_atom(header, &mut body);
    match decode(body) {
        Err(mp4_atom::Error::InvalidString(_)) => {}
        read => return read.map_err(atom_error),
    }
    text::mend(body);
    match decode(body) {
        Err(mp4_atom::Error::InvalidString(_)) => {}
        read => return read.map_err(atom_error),
    }
    if text::drop_user_data(body) {
        notices.push("its user data could not be read: no chapters from it".to_string());
    }
    decode(body).map_err(atom_error)
}

/// The shortfall of a file of `length` bytes in which the box the reader stands after the header of, `size` bytes
/// long, does not stand whole.
fn short_box<R: Seek>(reader: &mut R, size: usize, length: Option<u64>) -> Option<Short> {
    let said = reader.stream_position().ok()?.saturating_add(size as u64);
    length
        .filter(|length| said > *length)
        .map(|has| Short { said, has })
}

/// The first box after the reader's place that runs past the file's end.
fn overrun<R: Read + Seek>(reader: &mut R, length: Option<u64>) -> Option<Short> {
    for _ in 0..MAX_AFTER {
        // What is not a box, or cannot be read, says nothing: the movie box is read already.
        let size = Option::<Header>::read_from(reader).ok()??.size?;
        if let Some(short) = short_box(reader, size, length) {
            return Some(short);
        }
        reader
            .seek(SeekFrom::Current(i64::try_from(size).ok()?))
            .ok()?;
    }
    None
}

/// Finds the `moov` box among an MP4 file's top-level boxes, seeking past the rest, and reads it.
fn find_moov<R: Read + Seek>(
    reader: &mut R,
    notices: &mut Vec<String>,
) -> Result<Moov, ProviderError> {
    // A source that does not say how large it is has no shortfall to speak of.
    let length = reader.seek(SeekFrom::End(0)).ok();
    reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    let mut short = None;
    for _ in 0..MAX_BOXES {
        let header = match Option::<Header>::read_from(reader).map_err(atom_error)? {
            Some(header) => header,
            None => break,
        };
        if header.kind == Moov::KIND {
            let size = header
                .size
                .ok_or_else(|| error::bad_value("a moov box with no size"))?;
            if size as u64 > MAX_MOOV {
                return Err(error::refused(&format!(
                    "a moov box of {size} bytes, over {MAX_MOOV}"
                )));
            }
            let mut body = Vec::new();
            reader
                .by_ref()
                .take(size as u64)
                .read_to_end(&mut body)
                .map_err(|e| from_io(&e))?;
            if body.len() < size {
                return Err(error::bad_value(
                    "not an MP4 file this can read: it is cut short inside its movie box",
                ));
            }
            let moov = movie_box(&header, &mut body, notices)?;
            let short = overrun(reader, length);
            notices.extend(short.map(|short| short.to_string()));
            return Ok(moov);
        }
        match header.size {
            Some(size) => {
                short = short.or_else(|| short_box(reader, size, length));
                let step = i64::try_from(size)
                    .map_err(|_| error::bad_value("a box too large to pass over"))?;
                reader
                    .seek(SeekFrom::Current(step))
                    .map_err(|e| from_io(&e))?;
            }
            // The last box runs to the end of the file.
            None => break,
        }
    }
    let cut = short.map_or_else(String::new, |short| format!("; {short}"));
    Err(error::bad_value(&format!(
        "no moov box: not an MP4 file this can read{cut}"
    )))
}

/// Reads an MP4 or QuickTime file's movie box: its tracks and length.
pub fn mp4<R: Read + Seek>(mut reader: R) -> Result<Streams, ProviderError> {
    let mut notices = Vec::new();
    let moov = find_moov(&mut reader, &mut notices)?;
    let ms = |duration: u64, scale: u32| {
        (scale > 0).then(|| duration.saturating_mul(1000) / u64::from(scale))
    };
    let mut streams = Streams {
        duration_ms: ms(moov.mvhd.duration, moov.mvhd.timescale).filter(|d| *d > 0),
        chapters: moov
            .udta
            .as_ref()
            .and_then(|u| u.chpl.as_ref())
            .map(|chpl| {
                chpl.entries
                    .iter()
                    .map(|e| Chapter {
                        // 100 ns units.
                        start_ms: e.start / 10_000,
                        end_ms: None,
                        title: e.title.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        notices,
        ..Streams::default()
    };
    let mut longest = 0;
    for trak in &moov.trak {
        let kind = match &trak.mdia.hdlr.handler.into() {
            b"vide" => shape::track::VIDEO,
            b"soun" => shape::track::AUDIO,
            b"subt" | b"text" | b"sbtl" | b"clcp" => shape::track::SUBTITLE,
            _ => continue,
        };
        let mdhd = &trak.mdia.mdhd;
        longest = longest.max(ms(mdhd.duration, mdhd.timescale).unwrap_or(0));
        let mut detail = Map::new();
        language(&mut detail, Some(&mdhd.language));
        detail.set("default", trak.tkhd.enabled);
        let entry = trak.mdia.minf.stbl.stsd.codecs.first();
        let visual = entry.and_then(|c| match c {
            Codec::Avc1(v) => Some(&v.visual),
            Codec::Avc3(v) => Some(&v.visual),
            Codec::Hev1(v) => Some(&v.visual),
            Codec::Hvc1(v) => Some(&v.visual),
            Codec::Vp08(v) => Some(&v.visual),
            Codec::Vp09(v) => Some(&v.visual),
            Codec::Av01(v) => Some(&v.visual),
            _ => None,
        });
        if let Some(v) = visual {
            let size = (u64::from(v.width), u64::from(v.height));
            detail.set("width", size.0);
            detail.set("height", size.1);
            if kind == shape::track::VIDEO {
                streams.size = streams.size.or(Some(size));
            }
        }
        if let Some(Codec::Mp4a(a)) = entry {
            detail.set("channels", u64::from(a.audio.channel_count));
        }
        if let Some(codec) = entry.and_then(mp4_detail) {
            codec.fill(&mut detail);
        }
        streams
            .tracks
            .push(track(kind, entry.and_then(mp4_codec), detail));
    }
    if streams.duration_ms.is_none() && longest > 0 {
        streams.duration_ms = Some(longest);
    }
    Ok(streams)
}

/// Frames a second to a thousandth: 23.976, not 23.976023976.
fn frame_rate(map: &mut Map, frames: u64, seconds: u64) {
    if frames > 0
        && seconds > 0
        && let Ok(rate) =
            Number::new(&((frames as f64 * 1000.0 / seconds as f64).round() / 1000.0).to_string())
    {
        map.set(detail::FRAME_RATE, rate);
    }
}

/// The stream types of a program stream map that name a codec no header of the stream is read for.
const MPEG4_TYPE: u8 = 0x10;
const AAC_TYPE: u8 = 0x0f;

/// One track of a program stream as its first bytes say, with the ticks one of its pictures lasts.
fn program_track(stream: &program::Elementary, mpeg1: bool) -> (Track, Option<u64>) {
    let mut map = Map::new();
    let mut lasts = None;
    let (kind, codec) = match stream.kind {
        program::Kind::Video => {
            let h264 = stream.stream_type == Some(program::H264_TYPE);
            let picture = match stream.stream_type {
                Some(MPEG4_TYPE) => None,
                _ if h264 => codecs::h264_picture(&stream.head),
                _ => codecs::mpeg_picture(&stream.head),
            };
            let codec = match picture {
                Some(picture) => {
                    map.set("width", u64::from(picture.width));
                    map.set("height", u64::from(picture.height));
                    if let Some((frames, seconds)) = picture.frame_rate {
                        frame_rate(&mut map, frames, seconds);
                        lasts = (seconds * 90_000).checked_div(frames);
                    }
                    if let Some(aspect) = picture.aspect {
                        map.set("aspect", aspect);
                    }
                    picture.codec
                }
                // No header in what was read: the map's word, else the version the packs are.
                None if h264 => codecs::matroska("V_MPEG4/ISO/AVC", None),
                None if stream.stream_type == Some(MPEG4_TYPE) => {
                    codecs::matroska("V_MPEG4/ISO/ASP", None)
                }
                None if mpeg1 => codecs::matroska("V_MPEG1", None),
                None => codecs::mpeg2_private(None),
            };
            (shape::track::VIDEO, codec)
        }
        program::Kind::Audio => {
            let (named, sound) = match (stream.sub, stream.stream_type) {
                (Some(0x80..=0x87), _) => (
                    codecs::matroska("A_AC3", None),
                    codecs::ac3_sound(&stream.head),
                ),
                (Some(0x88..=0x8f), _) => (
                    codecs::matroska("A_DTS", None),
                    codecs::dts_sound(&stream.head),
                ),
                (Some(_), _) => (codecs::matroska("A_PCM/INT/BIG", None), None),
                (None, Some(AAC_TYPE)) => (
                    codecs::aac_config(None, "A_AAC"),
                    codecs::adts_sound(&stream.head),
                ),
                (None, _) => (
                    codecs::matroska("A_MPEG/L2", None),
                    codecs::mpeg_sound(&stream.head),
                ),
            };
            if let Some(lpcm) = stream.lpcm {
                map.set("channels", u64::from(lpcm.channels));
                map.set("sample_rate", u64::from(lpcm.rate));
                map.set(detail::BIT_DEPTH, u64::from(lpcm.bits));
            }
            let codec = match sound {
                Some(sound) => {
                    map.set("channels", u64::from(sound.channels));
                    map.set("sample_rate", u64::from(sound.rate));
                    sound.codec
                }
                None => named,
            };
            (shape::track::AUDIO, codec)
        }
        // A DVD's subtitle pictures.
        program::Kind::Subtitle => (shape::track::SUBTITLE, codecs::matroska("S_VOBSUB", None)),
    };
    codec.fill(&mut map);
    (track(kind, Some(&codec.name), map), lasts)
}

/// Reads a program stream's tracks from its first bytes, and its length from its two ends.
pub fn program_stream<R: Read + Seek>(mut reader: R) -> Result<Streams, ProviderError> {
    let size = reader.seek(SeekFrom::End(0)).map_err(|e| from_io(&e))?;
    let head = program::head(&mut reader).map_err(|e| from_io(&e))?;
    if head.streams.is_empty() {
        return Err(error::bad_value(&format!(
            "not a program stream this can read: no track in its first {} bytes",
            program::PROBE_BYTES
        )));
    }
    let mut streams = Streams::default();
    let mut picture_ticks = None;
    for stream in &head.streams {
        let (track, lasts) = program_track(stream, head.mpeg1);
        if stream.kind == program::Kind::Video {
            picture_ticks = picture_ticks.or(lasts);
            let side = |key: &str| track.detail.get(key).and_then(|v| u64::from_value(v).ok());
            streams.size = streams.size.or(side("width").zip(side("height")));
        }
        streams.tracks.push(track);
    }
    // A picture that says no rate is taken to last as long as one of thirty a second.
    streams.duration_ms =
        program::length_ms(&mut reader, size, &head, picture_ticks.unwrap_or(3_000))
            .map_err(|e| from_io(&e))?;
    Ok(streams)
}

/// An AVI track's two-byte and four-byte words.
fn word(format: &[u8], at: usize) -> Option<u64> {
    let bytes = format.get(at..at + 2)?;
    Some(u64::from(u16::from_le_bytes([bytes[0], bytes[1]])))
}

fn long(format: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(format.get(at..at + 4)?.try_into().ok()?))
}

/// An AVI picture's codec: its format's four-character code, with the profile and level H.264's own data says.
fn avi_picture(format: &[u8]) -> codecs::Codec {
    let named = codecs::bitmap_info(Some(format));
    if named.name != "h264" {
        return named;
    }
    // What follows the 40 bytes of the header: an `avcC`, or parameter sets as the stream writes them.
    let private = format.get(40..).unwrap_or_default();
    let said = match private.first() {
        Some(1) => codecs::avc_config(private),
        _ => codecs::h264_picture(private).map(|picture| picture.codec),
    };
    match said {
        Some(said) => codecs::Codec {
            tag: named.tag,
            ..said
        },
        None => named,
    }
}

/// Reads an AVI's header list: its tracks, length and title.
pub fn avi_file<R: Read + Seek>(mut reader: R) -> Result<Streams, ProviderError> {
    let file = avi::header(&mut reader)?;
    let mut streams = Streams {
        duration_ms: file.duration_ms(),
        title: file.title.clone(),
        ..Streams::default()
    };
    for stream in &file.streams {
        let mut map = Map::new();
        if let Some(name) = &stream.name {
            map.set("name", name.as_str());
        }
        let (kind, codec) = match &stream.kind {
            b"vids" => {
                let side = |at, else_: u32| {
                    long(&stream.format, at)
                        .map(i32::unsigned_abs)
                        .filter(|side| *side > 0)
                        .unwrap_or(else_)
                };
                let size = (
                    u64::from(side(4, file.size.0)),
                    u64::from(side(8, file.size.1)),
                );
                if size.0 > 0 && size.1 > 0 {
                    map.set("width", size.0);
                    map.set("height", size.1);
                    streams.size = streams.size.or(Some(size));
                }
                frame_rate(&mut map, u64::from(stream.rate), u64::from(stream.scale));
                (shape::track::VIDEO, Some(avi_picture(&stream.format)))
            }
            b"auds" => {
                if let Some(channels) = word(&stream.format, 2).filter(|n| *n > 0) {
                    map.set("channels", channels);
                }
                if let Some(rate) = long(&stream.format, 4).filter(|n| *n > 0) {
                    map.set("sample_rate", u64::from(rate.unsigned_abs()));
                }
                (
                    shape::track::AUDIO,
                    Some(codecs::wave_format(Some(&stream.format))),
                )
            }
            b"txts" => (shape::track::SUBTITLE, None),
            _ => continue,
        };
        if let Some(codec) = &codec {
            codec.fill(&mut map);
        }
        streams
            .tracks
            .push(track(kind, codec.as_ref().map(|c| c.name.as_str()), map));
    }
    Ok(streams)
}
