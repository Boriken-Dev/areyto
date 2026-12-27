//! What an item's file is made of, as its page shows it (`media` in `GET /api/v1/items/{ref}`): where it is and how
//! large, and a line for each picture, sound and subtitle track, from what the catalog holds (the item's tracks,
//! shape and format, its type's own rows) and the source's `stat`. No content type is named: what a line says comes
//! from the track's kind and the detail keys every type shares ([`shape::detail`]); codec and format names from
//! [`areyto_api::codecs`]. Subtitles in files beside the item's are those its content type pairs with it from the
//! names the last scan saw in its folder ([`siblings`]).

use areyto_api::codecs;
use areyto_api::guatiao::{FromValue, Map, Timestamp, ToValue};
use areyto_api::kinds::content_type::Probe;
use areyto_api::shape::{self, Track, detail};
use areyto_core::registry::Providers;
use areyto_core::{Item, Store};

/// What an item's file is made of.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct MediaInfo {
    /// The file; none for an item with no bytes of its own (a container).
    pub file: Option<FileInfo>,
    /// A line per picture track.
    pub video: Vec<VideoLine>,
    /// A line per sound track.
    pub audio: Vec<AudioLine>,
    /// A line per subtitle track.
    pub subtitles: Vec<SubtitleLine>,
    /// How many units a sequence has (a book's or a comic's pages), when known.
    pub pages: Option<u32>,
    /// A still picture's width and height, from its type's own row, when known.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// What to show under the title: `1080p`, `H.264`, `DTS 7.1`.
    pub badges: Vec<String>,
}

/// The file an item's bytes are.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct FileInfo {
    /// The library it is in, by id.
    pub library: Option<String>,
    /// Its name.
    pub name: String,
    /// The folder it is in within its source; given only to one who may edit metadata or manage the node.
    pub folder: Option<String>,
    /// Its format, a MIME type, and the name a person reads for it.
    pub format: Option<String>,
    pub format_name: Option<String>,
    /// Its size in bytes, as its source says now.
    pub size: Option<u64>,
    /// When it last changed, as its source says now.
    pub modified: Option<Timestamp>,
    /// Bits a second over the whole file: its size over its length, for a stream.
    pub bit_rate: Option<u64>,
}

/// A picture track.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct VideoLine {
    pub codec: Option<String>,
    pub codec_name: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// `1080p`, `4K`.
    pub resolution: Option<String>,
    pub profile: Option<String>,
    pub level: Option<String>,
    pub frame_rate: Option<f64>,
    pub bit_depth: Option<u32>,
    pub interlaced: Option<bool>,
    pub hdr: Option<String>,
    pub bit_rate: Option<u64>,
    pub language: Option<String>,
    pub name: Option<String>,
    pub default: bool,
}

/// A sound track.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct AudioLine {
    pub language: Option<String>,
    pub name: Option<String>,
    pub codec: Option<String>,
    pub codec_name: Option<String>,
    pub channels: Option<u32>,
    /// The channels as people say them: `Stereo`, `5.1`.
    pub layout: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub bit_rate: Option<u64>,
    pub default: bool,
}

/// A subtitle track.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct SubtitleLine {
    pub language: Option<String>,
    pub name: Option<String>,
    pub codec: Option<String>,
    pub codec_name: Option<String>,
    pub forced: bool,
    pub default: bool,
    /// In a file beside the item's rather than inside it.
    pub external: bool,
}

fn get<T: FromValue>(detail: &Map, key: &str) -> Option<T> {
    detail.get(key).and_then(|v| T::from_value(v).ok())
}

fn whole(detail: &Map, key: &str) -> Option<u32> {
    get::<u64>(detail, key)
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| get::<f64>(detail, key).map(|n| n as u32))
}

fn text(detail: &Map, key: &str) -> Option<String> {
    get::<String>(detail, key).filter(|t| !t.trim().is_empty())
}

fn codec_of(track: &Track) -> (Option<String>, Option<String>) {
    let codec = track.codec.clone().filter(|c| !c.is_empty());
    let name = codec
        .as_deref()
        .and_then(codecs::shown)
        .map(str::to_string)
        .or_else(|| codec.as_deref().map(str::to_ascii_uppercase));
    (codec, name)
}

fn video(track: &Track) -> VideoLine {
    let d = &track.detail;
    let (codec, codec_name) = codec_of(track);
    let (width, height) = (whole(d, detail::WIDTH), whole(d, detail::HEIGHT));
    VideoLine {
        codec,
        codec_name,
        resolution: width
            .zip(height)
            .and_then(|(w, h)| codecs::resolution(w, h))
            .map(str::to_string),
        width,
        height,
        profile: text(d, detail::PROFILE),
        level: text(d, detail::LEVEL),
        frame_rate: get(d, detail::FRAME_RATE),
        bit_depth: whole(d, detail::BIT_DEPTH),
        interlaced: get(d, detail::INTERLACED),
        hdr: text(d, detail::HDR),
        bit_rate: get(d, detail::BIT_RATE),
        language: text(d, detail::LANGUAGE),
        name: text(d, detail::NAME),
        default: get(d, detail::DEFAULT).unwrap_or(false),
    }
}

fn audio(track: &Track) -> AudioLine {
    let d = &track.detail;
    let (codec, codec_name) = codec_of(track);
    let channels = whole(d, detail::CHANNELS);
    AudioLine {
        language: text(d, detail::LANGUAGE),
        name: text(d, detail::NAME),
        codec,
        codec_name,
        layout: channels.map(codecs::channels),
        channels,
        sample_rate: whole(d, detail::SAMPLE_RATE),
        bit_depth: whole(d, detail::BIT_DEPTH),
        bit_rate: get(d, detail::BIT_RATE),
        default: get(d, detail::DEFAULT).unwrap_or(false),
    }
}

fn subtitle(track: &Track) -> SubtitleLine {
    let d = &track.detail;
    let (codec, codec_name) = codec_of(track);
    SubtitleLine {
        language: text(d, detail::LANGUAGE),
        name: text(d, detail::NAME),
        codec,
        codec_name,
        forced: get(d, detail::FORCED).unwrap_or(false),
        default: get(d, detail::DEFAULT).unwrap_or(false),
        external: false,
    }
}

/// A subtitle line for `file`, a name beside the video `name` in a subtitle format. What lies between the video's
/// stem and the extension (`Film.en.forced.srt`) says the rest: `forced`, `default`, else the first two or three
/// letters are the language.
fn subtitle_file(name: &str, file: &str) -> Option<SubtitleLine> {
    let (rest, extension) = file.rsplit_once('.')?;
    let codec = codecs::subtitle_file(extension)?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let mut line = SubtitleLine {
        codec: Some(codec.to_string()),
        codec_name: codecs::shown(codec).map(str::to_string),
        external: true,
        ..SubtitleLine::default()
    };
    for tag in rest.strip_prefix(stem).unwrap_or_default().split('.') {
        match tag.to_ascii_lowercase().as_str() {
            "forced" => line.forced = true,
            "default" => line.default = true,
            "sdh" | "cc" => {}
            word if line.language.is_none()
                && (2..=3).contains(&word.len())
                && word.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                line.language = Some(word.to_string());
            }
            _ => {}
        }
    }
    Some(line)
}

/// The names of the other files in `item`'s folder of its source, as the last scan saw them; none for an item with no
/// file of its own.
///
/// # Errors
///
/// When the store fails.
pub fn siblings(store: &dyn Store, item: &Item) -> areyto_core::Result<Vec<String>> {
    let Some(source) = item.source.as_ref().filter(|_| item.part_of.is_none()) else {
        return Ok(Vec::new());
    };
    let (folder, name) = source.key.rsplit_once('/').unwrap_or(("", &source.key));
    Ok(store
        .entries_in(&source.source, folder)?
        .into_iter()
        .filter_map(|e| e.key.rsplit('/').next().map(str::to_string))
        .filter(|n| n != name)
        .collect())
}

/// The subtitles in files beside `item`'s file `name`: of `siblings`, the names its content type pairs with it
/// ([`Recognition::parts`](areyto_api::kinds::content_type::Recognition::parts)) that are in a subtitle format, a
/// pair of VobSub files once.
pub(super) fn belonging(item: &Item, providers: &Providers, siblings: &[String]) -> Vec<String> {
    let (Some(source), Some(kind)) = (&item.source, providers.content_type(&item.content_type))
    else {
        return Vec::new();
    };
    if siblings.is_empty() {
        return Vec::new();
    }
    let probe = Probe {
        name: source
            .key
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string(),
        key: source.key.clone(),
        siblings: siblings.to_vec(),
        ..Probe::default()
    };
    let Ok(recognised) = kind.provider.recognise(probe) else {
        return Vec::new();
    };
    recognised
        .parts
        .into_iter()
        .filter(|part| siblings.contains(part))
        .collect()
}

/// The badges a page shows under the title: the picture's size, codec and HDR, then the main sound's codec and
/// channels; for a file with no tracks, its format, its pages or its size.
fn badges(info: &MediaInfo) -> Vec<String> {
    let mut badges = Vec::new();
    if let Some(v) = info.video.iter().find(|v| v.default).or(info.video.first()) {
        badges.extend(v.resolution.clone());
        badges.extend(v.codec_name.clone());
        badges.extend(v.hdr.clone());
    }
    if let Some(a) = info.audio.iter().find(|a| a.default).or(info.audio.first()) {
        let sound = [a.codec_name.clone(), a.layout.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        if !sound.is_empty() {
            badges.push(sound);
        }
        if info.video.is_empty()
            && let (Some(depth), Some(rate)) = (a.bit_depth, a.sample_rate)
        {
            badges.push(format!("{depth}-bit {} kHz", f64::from(rate) / 1000.0));
        }
    }
    if badges.is_empty() {
        badges.extend(info.file.as_ref().and_then(|f| f.format_name.clone()));
        if let Some(pages) = info.pages {
            badges.push(format!("{pages} pages"));
        }
        if let (Some(w), Some(h)) = (info.width, info.height) {
            badges.push(format!("{w} × {h}"));
        }
    }
    badges
}

/// The width and height a row of the item's type's own tables gives (by the shared detail keys), when one does.
fn picture_size(own: &areyto_api::models::Record) -> (Option<u32>, Option<u32>) {
    for table in &own.own {
        for row in &table.rows {
            let Ok(row) = Map::from_value(row) else {
                continue;
            };
            let (w, h) = (whole(&row, detail::WIDTH), whole(&row, detail::HEIGHT));
            if w.is_some() && h.is_some() {
                return (w, h);
            }
        }
    }
    (None, None)
}

/// What `item`'s file is made of. `own` is its content type's own record (a still picture's size is there);
/// `beside` are the other names that belong to it; `places` says whether the one asking may see the
/// folder it lies in.
pub fn of(
    item: &Item,
    providers: &Providers,
    own: Option<&areyto_api::models::Record>,
    beside: Vec<String>,
    places: bool,
) -> MediaInfo {
    let tracks = item
        .shape
        .stream
        .as_ref()
        .map(|s| s.tracks.as_slice())
        .unwrap_or_default();
    let mut info = MediaInfo {
        video: tracks
            .iter()
            .filter(|t| t.kind == shape::track::VIDEO)
            .map(video)
            .collect(),
        audio: tracks
            .iter()
            .filter(|t| t.kind == shape::track::AUDIO)
            .map(audio)
            .collect(),
        subtitles: tracks
            .iter()
            .filter(|t| t.kind == shape::track::SUBTITLE)
            .map(subtitle)
            .collect(),
        pages: item.shape.sequence.as_ref().and_then(|s| s.count),
        ..MediaInfo::default()
    };
    if item.part_of.is_none()
        && let Some(source) = &item.source
    {
        let (name, folder) = match source.key.rsplit_once('/') {
            Some((folder, name)) => (name.to_string(), Some(folder.to_string())),
            None => (source.key.clone(), None),
        };
        let entry = providers
            .source(&source.source)
            .and_then(|s| s.provider.stat(&source.key).ok());
        let size = entry.as_ref().and_then(|e| e.size);
        let duration = item.shape.stream.as_ref().and_then(|s| s.duration_ms);
        for line in beside.iter().filter_map(|part| subtitle_file(&name, part)) {
            if !info.subtitles.contains(&line) {
                info.subtitles.push(line);
            }
        }
        info.file = Some(FileInfo {
            library: item.library.clone(),
            name,
            folder: folder.filter(|_| places),
            format_name: item
                .format
                .as_deref()
                .and_then(codecs::format)
                .map(str::to_string),
            format: item.format.clone(),
            size,
            modified: entry.and_then(|e| e.modified),
            bit_rate: size
                .zip(duration)
                .filter(|(_, ms)| *ms > 0)
                .map(|(bytes, ms)| bytes.saturating_mul(8000) / ms),
        });
    }
    if item.shape.structure == shape::structure::SINGLE
        && info.video.is_empty()
        && let Some(own) = own
    {
        (info.width, info.height) = picture_size(own);
    }
    info.badges = badges(&info);
    info
}
