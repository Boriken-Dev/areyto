//! A video's container read for its tracks and length: Matroska and WebM through matroska-demuxer,
//! MP4 and QuickTime through mp4-atom, reading the `moov` box and seeking past the media data.

use areyto_kit::chapters::Chapter;
use std::io::{Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::formats;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, ToValue};
use areyto_api::shape::{self, Track};
use areyto_kit::from_io;
use matroska_demuxer::{MatroskaFile, TrackType};
use mp4_atom::{Atom, Codec, Header, Moov, ReadAtom, ReadFrom};

/// The largest `moov` box read: a movie's index of samples, held in memory while it is read.
pub const MAX_MOOV: u64 = 64 * 1024 * 1024;

/// Top-level MP4 boxes passed over looking for `moov`.
const MAX_BOXES: usize = 4096;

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

/// A Matroska codec id as a short codec name; an unknown id lowercased.
fn matroska_codec(id: &str) -> String {
    let known = [
        ("V_MPEG4/ISO/AVC", "h264"),
        ("V_MPEGH/ISO/HEVC", "hevc"),
        ("V_AV1", "av1"),
        ("V_VP8", "vp8"),
        ("V_VP9", "vp9"),
        ("V_MPEG2", "mpeg2"),
        ("V_MPEG4/ISO/ASP", "mpeg4"),
        ("A_AAC", "aac"),
        ("A_OPUS", "opus"),
        ("A_VORBIS", "vorbis"),
        ("A_FLAC", "flac"),
        ("A_AC3", "ac3"),
        ("A_EAC3", "eac3"),
        ("A_DTS", "dts"),
        ("A_TRUEHD", "truehd"),
        ("A_MPEG/L3", "mp3"),
        ("S_TEXT/UTF8", "subrip"),
        ("S_TEXT/ASS", "ass"),
        ("S_TEXT/SSA", "ssa"),
        ("S_TEXT/WEBVTT", "webvtt"),
        ("S_HDMV/PGS", "pgs"),
        ("S_VOBSUB", "vobsub"),
    ];
    known
        .iter()
        .find(|(k, _)| id == *k || id.starts_with(&format!("{k}/")))
        .map_or_else(|| id.to_ascii_lowercase(), |(_, v)| (*v).to_string())
}

fn demux_error(e: matroska_demuxer::DemuxError) -> ProviderError {
    match e {
        matroska_demuxer::DemuxError::IoError(io) => from_io(&io),
        other => error::bad_value(&format!("not a Matroska file this can read: {other}")),
    }
}

/// Reads a Matroska or WebM file's segment information and tracks.
pub fn matroska<R: Read + Seek>(reader: R) -> Result<Streams, ProviderError> {
    let file = MatroskaFile::open(reader).map_err(demux_error)?;
    let info = file.info();
    let scale_ns = info.timestamp_scale().get() as f64;
    let mut streams = Streams {
        duration_ms: info
            .duration()
            .map(|d| (d * scale_ns / 1_000_000.0).round() as u64),
        title: info.title().map(String::from),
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
        if let Some(video) = entry.video() {
            let size = (video.pixel_width().get(), video.pixel_height().get());
            detail.set("width", size.0);
            detail.set("height", size.1);
            streams.size = streams.size.or(Some(size));
        }
        if let Some(audio) = entry.audio() {
            detail.set("channels", audio.channels().get());
            if let Ok(rate) = audio.sampling_frequency().to_value() {
                detail.set("sample_rate", rate);
            }
        }
        streams
            .tracks
            .push(track(kind, Some(&matroska_codec(entry.codec_id())), detail));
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

/// Finds the `moov` box among an MP4 file's top-level boxes, seeking past the rest.
fn find_moov<R: Read + Seek>(reader: &mut R) -> Result<Moov, ProviderError> {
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
            return Moov::read_atom(&header, reader).map_err(atom_error);
        }
        match header.size {
            Some(size) => {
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
    Err(error::bad_value(
        "no moov box: not an MP4 file this can read",
    ))
}

/// Reads an MP4 or QuickTime file's movie box: its tracks and length.
pub fn mp4<R: Read + Seek>(mut reader: R) -> Result<Streams, ProviderError> {
    let moov = find_moov(&mut reader)?;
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
        streams
            .tracks
            .push(track(kind, entry.and_then(mp4_codec), detail));
    }
    if streams.duration_ms.is_none() && longest > 0 {
        streams.duration_ms = Some(longest);
    }
    Ok(streams)
}
