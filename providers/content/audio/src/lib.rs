//! areyto's audio: music, albums and audiobooks as items.
//!
//! [`Audio`] is a content type for FLAC, MP3, MP4 audio (M4A, M4B), Ogg Vorbis, Opus and WAV, told
//! by their first bytes. A file with a cue sheet (beside it, or in a FLAC as a `CUESHEET` comment
//! or block) is an `album` whose tracks are parts; an M4B is an `audiobook` whose chapters are
//! the shape's table of contents, not parts; any other file is a `track`. Its probe reads the tags
//! and stream properties through `lofty`, and the embedded sheet or chapter list itself; its
//! thumbnail is the cover its tags hold. A part is played by its time: the type checks a `time`
//! selector, and cuts no bytes.

#![forbid(unsafe_code)]

pub mod flac;
pub mod mp4;

mod output;

pub use output::StreamOutput;

use std::io::{BufReader, Read, Seek, SeekFrom};

use areyto_api::facets::{FacetDef, Selector};
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, SelectorDef,
};
use areyto_api::models::{IconRef, Image, ItemRecord, OwnRows, RecordDecl};
use areyto_api::shape::{self, Shape, StreamShape, TocEntry, Track};
use areyto_api::{ByteStream, ContentType, error, names, selector};
use areyto_kit::{Reader, chapters, cue, from_io, thumbnail};
use lofty::file::{AudioFile as _, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::Accessor;

/// The content type's id.
pub const ID: &str = "audio";

/// The file extensions it knows, without the dot.
pub const EXTENSIONS: &[&str] = &["flac", "mp3", "m4a", "m4b", "ogg", "oga", "opus", "wav"];

/// The item kinds of audio.
pub mod kind {
    /// One recording: a song, a piece.
    pub const TRACK: &str = "track";
    /// A file holding a whole album, its tracks told by a cue sheet.
    pub const ALBUM: &str = "album";
    /// A spoken book in one file, its chapters told by the file.
    pub const AUDIOBOOK: &str = "audiobook";
}

/// The facets it adds to areyto's common ones.
pub mod facet {
    /// The album a track is on.
    pub const ALBUM: &str = "album";
}

/// The name of the content type's own table, one [`AudioFile`] row per probed file.
pub const FILE_RECORD: &str = "file";

/// A probed file's row in the content type's table: what its container and tags say that the item's
/// stream shape does not (its length, sample rate and channels are the shape's). The tag's title,
/// artist, album, genre and year are facet values of the item, each kept once.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct AudioFile {
    /// The container, as a MIME type ([`format`](mod@format)).
    pub format: String,
    /// The audio bitrate, in kilobits a second.
    pub bitrate_kbps: Option<u32>,
    /// The tag's track number.
    pub track: Option<u32>,
    /// The tag's title: the `title` facet.
    #[schema(annotate("x-facet", "title"))]
    pub title: Option<String>,
    /// The tag's artist: the `people` facet.
    #[schema(annotate("x-facet", "people"))]
    pub artist: Option<String>,
    /// The tag's album: the `album` facet.
    #[schema(annotate("x-facet", "album"))]
    pub album: Option<String>,
    /// The tag's genre: the `genre` facet.
    #[schema(annotate("x-facet", "genre"))]
    pub genre: Option<String>,
    /// The year of the tag's date: the `year` facet.
    #[schema(annotate("x-facet", "year"))]
    pub year: Option<u32>,
}

impl AudioFile {
    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<AudioFile>(FILE_RECORD)
            .map_err(|e| error::bad_value(&format!("the file table: {e:?}")))?;
        Ok(decl.title("Audio file"))
    }
}

/// The formats it recognises, as MIME types.
pub mod format {
    /// FLAC.
    pub const FLAC: &str = "audio/flac";
    /// MP3 and other MPEG audio.
    pub const MPEG: &str = "audio/mpeg";
    /// MP4 audio: M4A, M4B.
    pub const MP4: &str = "audio/mp4";
    /// Ogg Vorbis.
    pub const VORBIS: &str = "audio/ogg";
    /// Ogg Opus.
    pub const OPUS: &str = "audio/opus";
    /// WAV.
    pub const WAV: &str = "audio/wav";
}

/// A container, told by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// `fLaC`.
    Flac,
    /// An ID3v2 tag or an MPEG audio frame.
    Mpeg,
    /// An MP4 file of an audio brand (`M4A `, `M4B `, `M4P `).
    Mp4 {
        /// Whether its brand is `M4B `: an audiobook.
        book: bool,
    },
    /// Ogg holding Vorbis.
    Vorbis,
    /// Ogg holding Opus.
    Opus,
    /// RIFF WAVE.
    Wav,
}

impl Container {
    /// Its MIME type ([`format`](mod@format)).
    pub fn format(self) -> &'static str {
        match self {
            Container::Flac => format::FLAC,
            Container::Mpeg => format::MPEG,
            Container::Mp4 { .. } => format::MP4,
            Container::Vorbis => format::VORBIS,
            Container::Opus => format::OPUS,
            Container::Wav => format::WAV,
        }
    }
}

/// The container `head` starts, if any this type reads.
pub fn sniff(head: &[u8]) -> Option<Container> {
    let at = |range: core::ops::Range<usize>| head.get(range).unwrap_or(&[]);
    match head {
        [b'f', b'L', b'a', b'C', ..] => Some(Container::Flac),
        [b'I', b'D', b'3', ..] => Some(Container::Mpeg),
        // A frame sync whose layer is not 0 (ADTS AAC has layer 0).
        [0xff, b, ..] if b & 0xe0 == 0xe0 && b & 0x06 != 0 => Some(Container::Mpeg),
        _ if at(4..8) == b"ftyp" => match at(8..12) {
            b"M4A " | b"M4P " => Some(Container::Mp4 { book: false }),
            b"M4B " => Some(Container::Mp4 { book: true }),
            _ => None,
        },
        [b'O', b'g', b'g', b'S', ..] => {
            let first = at(28..36);
            if first == b"OpusHead" {
                Some(Container::Opus)
            } else if first.starts_with(b"\x01vorbis") {
                Some(Container::Vorbis)
            } else {
                None
            }
        }
        _ if at(0..4) == b"RIFF" && at(8..12) == b"WAVE" => Some(Container::Wav),
        _ => None,
    }
}

/// The cue sheets that may sit beside the file `name`: `<stem>.cue` and `<name>.cue`.
pub fn sheet_names(name: &str) -> Vec<String> {
    let mut names = Vec::new();
    if let Some((stem, _)) = name.rsplit_once('.') {
        names.push(format!("{stem}.cue"));
    }
    names.push(format!("{name}.cue"));
    names
}

/// The last segment of a key or path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

fn source() -> String {
    names::source::of(names::source::TYPE, ID)
}

fn stream_shape(track: Option<Track>, duration_ms: Option<u64>, toc: Vec<TocEntry>) -> Shape {
    Shape {
        toc,
        stream: Some(StreamShape {
            tracks: track.into_iter().collect(),
            clock: shape::clock::MEDIA.to_string(),
            start_wall: None,
            duration_ms,
        }),
        ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
    }
}

fn time_selector() -> SelectorDef {
    SelectorDef {
        kind: names::selector::TIME.to_string(),
        title: "Time".to_string(),
        syntax: "START_MS-END_MS, or START_MS- to the end, in milliseconds".to_string(),
        examples: vec!["0-180000".to_string(), "180000-".to_string()],
    }
}

fn kind_info(id: &str, title: &str, card: &str, cut: bool) -> ItemKindInfo {
    ItemKindInfo {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(IconRef::symbol(id)),
        card: Some(card.to_string()),
        shape: stream_shape(None, None, Vec::new()),
        selectors: if cut {
            vec![time_selector()]
        } else {
            Vec::new()
        },
        ..ItemKindInfo::default()
    }
}

/// The kind of the file `name` with `head`, among `siblings`: an album when a cue sheet sits
/// beside it or in its head, an audiobook when it is an M4B, else a track.
fn kind_of(
    name: &str,
    head: Option<&[u8]>,
    siblings: &[String],
    found: Option<Container>,
) -> &'static str {
    let beside = sheet_names(name);
    let sheet_beside = siblings
        .iter()
        .any(|s| beside.iter().any(|b| b.eq_ignore_ascii_case(file_name(s))));
    let sheet_inside = found == Some(Container::Flac)
        && head
            .is_some_and(|h| flac::read(&mut std::io::Cursor::new(h)).is_ok_and(|m| m.has_cue()));
    if sheet_beside || sheet_inside {
        kind::ALBUM
    } else if found == Some(Container::Mp4 { book: true }) || extension(name) == "m4b" {
        kind::AUDIOBOOK
    } else {
        kind::TRACK
    }
}

/// Audio, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_content_audio", name = "Audio")]
pub struct Audio;

impl ContentType for Audio {
    fn page(
        &self,
        item: areyto_api::kinds::content_type::PageItem,
    ) -> Result<areyto_api::kinds::content_type::Page, ProviderError> {
        Ok(areyto_content_streams::page(item))
    }

    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let square = names::card::SQUARE;
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Audio".to_string(),
            icon: Some(IconRef::symbol(ID)),
            item_kinds: vec![
                kind_info(kind::TRACK, "Track", square, true),
                kind_info(kind::ALBUM, "Album", square, true),
                kind_info(kind::AUDIOBOOK, "Audiobook", names::card::PORTRAIT, true),
            ],
            facets: vec![FacetDef {
                id: facet::ALBUM.to_string(),
                title: "Album".to_string(),
                value: names::value::TEXT.to_string(),
                ..FacetDef::default()
            }],
            formats: [
                format::FLAC,
                format::MPEG,
                format::MP4,
                format::VORBIS,
                format::OPUS,
                format::WAV,
            ]
            .map(String::from)
            .to_vec(),
            name_hints: EXTENSIONS.iter().map(|e| format!("*.{e}")).collect(),
            records: vec![AudioFile::declaration()?],
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            reader_version: Some(4),
            thumbnails: true,
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let name = file_name(&probe.name);
        let head = probe.head.as_ref().map(|h| h.as_ref());
        let found = head.and_then(sniff);
        let known = EXTENSIONS.contains(&extension(name).as_str());
        if found.is_none() && (!known || head.is_some()) {
            return Ok(Recognition::not_mine());
        }
        Ok(Recognition {
            item_kind: kind_of(name, head, &probe.siblings, found).to_string(),
            confidence: if found.is_some() { 90 } else { 60 },
            format: found.map(|c| c.format().to_string()),
            ..Recognition::default()
        })
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let mut reader = Reader::new(stream);
        let found = container_of(&mut reader)?;
        let parts = match found {
            Container::Flac => {
                let tracks = flac::read(&mut reader)?.tracks();
                cue::parts(&tracks, kind::TRACK, &source())
            }
            _ => Vec::new(),
        };
        let toc = match found {
            Container::Mp4 { .. } => chapters::toc(&mp4::chapters(&mut reader)?),
            _ => Vec::new(),
        };
        reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
        let mut head = [0; 64];
        let got = read_head(&mut reader, &mut head)?;
        reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
        let codec = codec_of(found, &head[..got], &mut reader)?;
        reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
        let tagged = tagged_of(reader, found, false)?;
        let properties = tagged.properties();
        let duration_ms = u64::try_from(properties.duration().as_millis())
            .ok()
            .filter(|ms| *ms > 0);
        let mut detail = Map::new();
        if let Some(rate) = properties.sample_rate() {
            detail.set("sample_rate", u64::from(rate));
        }
        if let Some(channels) = properties.channels() {
            detail.set("channels", u64::from(channels));
        }
        let mut file = AudioFile {
            format: found.format().to_string(),
            bitrate_kbps: properties.audio_bitrate(),
            ..AudioFile::default()
        };
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            file.title = tag.title().map(|v| v.into_owned());
            file.artist = tag.artist().map(|v| v.into_owned());
            file.album = tag.album().map(|v| v.into_owned());
            file.genre = tag.genre().map(|v| v.into_owned());
            file.year = tag.date().map(|d| u32::from(d.year));
            file.track = tag.track();
        }
        let own = OwnRows::of(FILE_RECORD, &[file])
            .map_err(|e| error::bad_value(&format!("a file row: {e:?}")))?;
        if let Some(depth) = properties.bit_depth() {
            detail.set(shape::detail::BIT_DEPTH, u64::from(depth));
        }
        if let Some((_, Some(codecs))) = &codec {
            detail.set(shape::detail::CODECS, *codecs);
        }
        let track = Track {
            kind: shape::track::AUDIO.to_string(),
            format: None,
            codec: codec.map(|(name, _)| name.to_string()),
            detail,
        };
        Ok(Probed {
            shape: Some(stream_shape(Some(track), duration_ms, toc)),
            parts,
            own: vec![own],
            ..Probed::default()
        })
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        let cut = [kind::TRACK, kind::ALBUM, kind::AUDIOBOOK].contains(&item_kind.as_str());
        if !cut || selector.kind != names::selector::TIME {
            return Err(error::bad_value(&format!(
                "a {item_kind} is not cut by '{}'",
                selector.kind
            )));
        }
        selector::normalise(&selector)
    }

    /// The picture its tags hold, fitted to `edge`: the front cover, else the first picture. `not_found` when its tags
    /// hold none.
    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
        let mut reader = Reader::new(stream);
        let found = container_of(&mut reader)?;
        let tagged = tagged_of(reader, found, true)?;
        let pictures = || tagged.tags().iter().flat_map(|tag| tag.pictures());
        let cover = pictures()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| pictures().next())
            .ok_or_else(|| error::not_found("no picture in its tags"))?;
        thumbnail::fit(cover.data(), edge)
    }
}

/// The container of the file `reader` reads, by its first bytes; the reader is left at its start.
fn container_of(reader: &mut Reader<'_>) -> Result<Container, ProviderError> {
    let mut head = [0; 64];
    let got = read_head(reader, &mut head)?;
    let found = sniff(&head[..got]).ok_or_else(|| error::bad_value("not audio this type reads"))?;
    reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    Ok(found)
}

/// The tags and properties of the file `reader` reads from its start, a `found` container, with its pictures when
/// `pictures`.
fn tagged_of(
    reader: Reader<'_>,
    found: Container,
    pictures: bool,
) -> Result<TaggedFile, ProviderError> {
    let mut reader = BufReader::new(reader);
    match read_tagged(&mut reader, None, pictures) {
        // lofty's guess looks for a frame only 1 KiB past an ID3 tag, and takes a stray sync in
        // padding there for AAC; read as MPEG, it searches on and checks each frame by the next.
        Err(_) if found == Container::Mpeg => {
            reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
            read_tagged(&mut reader, Some(FileType::Mpeg), pictures)
        }
        read => read,
    }
}

/// A track's codec as a short name and as a `codecs` parameter names it (RFC 6381), by its container: an MP4's by
/// its sample entry, a WAVE's by its format tag (in `head`), the rest by what the container holds.
fn codec_of(
    found: Container,
    head: &[u8],
    reader: &mut (impl Read + Seek),
) -> Result<Option<(&'static str, Option<&'static str>)>, ProviderError> {
    Ok(Some(match found {
        Container::Flac => ("flac", Some("flac")),
        Container::Mpeg => ("mp3", Some("mp3")),
        Container::Vorbis => ("vorbis", Some("vorbis")),
        Container::Opus => ("opus", Some("opus")),
        Container::Wav => {
            let word = |at: usize| {
                head.get(at..at + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
            };
            // `fmt ` is the first chunk a writer puts after `WAVE`; an extensible format names its own.
            let tag = match (head.get(12..16), word(20)) {
                (Some(b"fmt "), Some(0xfffe)) => word(44),
                (Some(b"fmt "), tag) => tag,
                _ => None,
            };
            match tag {
                Some(1) => ("pcm", Some("1")),
                Some(3) => ("pcm_float", Some("3")),
                Some(0x55) => ("mp3", Some("mp3")),
                _ => return Ok(None),
            }
        }
        Container::Mp4 { .. } => {
            use lofty::mp4::{AudioObjectType, Mp4Codec, Mp4File};
            let options = lofty::config::ParseOptions::new().read_cover_art(false);
            let Ok(file) = Mp4File::read_from(reader, options) else {
                return Ok(None);
            };
            let properties = file.properties();
            match (properties.codec(), properties.audio_object_type()) {
                (Some(Mp4Codec::AAC), Some(AudioObjectType::AacMain)) => ("aac", Some("mp4a.40.1")),
                (Some(Mp4Codec::AAC), Some(AudioObjectType::SpectralBandReplication)) => {
                    ("aac", Some("mp4a.40.5"))
                }
                (Some(Mp4Codec::AAC), Some(AudioObjectType::ParametricStereo)) => {
                    ("aac", Some("mp4a.40.29"))
                }
                (Some(Mp4Codec::AAC), _) => ("aac", Some("mp4a.40.2")),
                (Some(Mp4Codec::ALAC), _) => ("alac", Some("alac")),
                (Some(Mp4Codec::MP3), _) => ("mp3", Some("mp3")),
                (Some(Mp4Codec::FLAC), _) => ("flac", Some("flac")),
                _ => return Ok(None),
            }
        }
    }))
}

/// The tags and properties lofty reads from `reader`, as `file_type` or as it guesses, the pictures only when
/// `pictures`.
fn read_tagged(
    reader: impl Read + Seek,
    file_type: Option<FileType>,
    pictures: bool,
) -> Result<TaggedFile, ProviderError> {
    let options = lofty::config::ParseOptions::new().read_cover_art(pictures);
    let probe = match file_type {
        Some(t) => lofty::probe::Probe::with_file_type(reader, t).options(options),
        None => lofty::probe::Probe::new(reader)
            .options(options)
            .guess_file_type()
            .map_err(|e| from_io(&e))?,
    };
    probe
        .read()
        .map_err(|e| error::bad_value(&format!("unreadable audio: {e}")))
}

fn read_head(reader: &mut impl Read, head: &mut [u8]) -> Result<usize, ProviderError> {
    let mut got = 0;
    while got < head.len() {
        match reader.read(&mut head[got..]).map_err(|e| from_io(&e))? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
