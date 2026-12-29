//! Videos as areyto items: movies, episodes in their seasons and series, and other videos.
//!
//! [`Video`] is the content type. Its name says what a video is: hunch reads the release name
//! (`Film Title (2010)`, `Show S01E02`, `Show.1x02`), with a few rules guarding what it gets wrong,
//! and the result is a kind, a title and year, and positions in a season and series. Subtitles
//! and further discs beside a video are its parts. Its probe reads the container (Matroska and
//! WebM, MP4 and QuickTime, AVI and MPEG program streams) for its tracks, codecs (exactly, as a client compares
//! them: [`codecs`]), languages and length, and keeps the file's
//! format, size and length as a row of its own table ([`VideoFile`]).

#![forbid(unsafe_code)]

pub mod codecs;
mod container;
mod names;

mod output;
mod text;

pub use output::{CueOutput, StreamOutput};

use std::io::{Read, Seek, SeekFrom};

use areyto_api::facets::{Selector, id};
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, SelectorDef,
};
use areyto_api::models::{GroupKey, IconRef, ItemRecord, Notice, Outer, OwnRows, RecordDecl};
use areyto_api::shape::{self, Position, SetRef, Shape, StreamShape};
use areyto_api::{ByteStream, ContentType, error, formats, names as vocab};
use areyto_kit::{Reader, chapters, from_io};

pub use container::{Container, MAX_MOOV, Streams, sniff};
pub use names::{Name, SUBTITLE_EXTENSIONS, parse, parts};

/// The content type's id.
pub const ID: &str = "video";

/// The extensions a video is known by when its first bytes are not.
pub const EXTENSIONS: &[&str] = &[
    "mkv", "webm", "mp4", "m4v", "mov", "avi", "ts", "m2ts", "mts", "wmv", "mpg", "mpeg", "flv",
    "ogv", "3gp", "vob",
];

/// The name of the content type's own table, one [`VideoFile`] row per probed video.
pub const FILE_RECORD: &str = "file";

/// A probed video's row in the content type's table.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct VideoFile {
    /// The container, as [`Container::name`] gives it.
    pub format: String,
    /// The first video track's width, in pixels.
    pub width: Option<u64>,
    /// The first video track's height, in pixels.
    pub height: Option<u64>,
    /// How long it plays, in milliseconds.
    pub duration_ms: Option<u64>,
}

impl VideoFile {
    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<VideoFile>(FILE_RECORD)
            .map_err(|e| error::bad_value(&format!("the file table: {e:?}")))?;
        Ok(decl.title("Video file"))
    }
}

/// Containers of sound alone, which are not videos.
const AUDIO_EXTENSIONS: &[&str] = &["m4a", "m4b", "m4r", "mka", "weba"];

/// The item kinds of videos.
pub mod kind {
    /// A film.
    pub const MOVIE: &str = "movie";
    /// One episode of a series.
    pub const EPISODE: &str = "episode";
    /// A season of a series.
    pub const SEASON: &str = "season";
    /// A series.
    pub const SERIES: &str = "series";
    /// Any other video: a clip, a recording.
    pub const VIDEO: &str = "video";
}

/// The kinds a person may cut by time.
const CUT: [&str; 3] = [kind::MOVIE, kind::EPISODE, kind::VIDEO];

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// A series' or season's key: its title lowercased, letters and digits only, with its year.
fn group_key(title: &str, year: Option<i32>) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    match year {
        Some(year) => format!("{} ({year})", words.join(" ")),
        None => words.join(" "),
    }
}

fn group(kind: &str, key: String, title: String, index: Option<String>) -> GroupKey {
    GroupKey {
        kind: kind.to_string(),
        key,
        title,
        index,
        within: None,
    }
}

fn position(group: &GroupKey, axis: &str, index: u32) -> Position {
    Position {
        set: SetRef {
            group: Some(group.clone()),
            ..SetRef::default()
        },
        axis: axis.to_string(),
        index: index.to_string(),
        ..Position::default()
    }
}

/// Where an episode sits, and the group it belongs to first: its season, or its series when it
/// is numbered across the whole series.
fn placed(name: &Name) -> (Option<GroupKey>, Vec<Position>) {
    let Some(title) = name.title.as_deref().filter(|_| name.kind == kind::EPISODE) else {
        return (None, Vec::new());
    };
    let series_key = group_key(title, name.year);
    let series = group(kind::SERIES, series_key.clone(), title.to_string(), None);
    match name.season {
        Some(season) => {
            let season_group = group(
                kind::SEASON,
                format!("{series_key}/{season}"),
                if season == 0 {
                    format!("{title}, specials")
                } else {
                    format!("{title}, season {season}")
                },
                Some(season.to_string()),
            );
            let season_group = GroupKey {
                within: Some(Outer {
                    kind: series.kind.clone(),
                    key: series.key.clone(),
                    title: series.title.clone(),
                }),
                ..season_group
            };
            let mut positions = vec![position(&series, vocab::axis::SEASON, season)];
            positions.extend(
                name.episodes
                    .iter()
                    .map(|e| position(&season_group, vocab::axis::EPISODE, *e)),
            );
            (Some(season_group), positions)
        }
        None => {
            let positions = name
                .episodes
                .iter()
                .map(|e| position(&series, vocab::axis::EPISODE, *e))
                .collect();
            (Some(series), positions)
        }
    }
}

fn hints(name: &Name) -> Map {
    let mut hints = Map::new();
    match name.kind {
        kind::EPISODE => {
            if let Some(series) = &name.title {
                hints.set(id::SERIES, series.as_str());
            }
            // A disc's label or its rip's tags name the bytes and the file; the number is what tells episodes apart.
            match (&name.episode_title, name.episodes.as_slice()) {
                (Some(title), _) => hints.set(id::TITLE, title.as_str()),
                (None, [first, .., last]) => {
                    hints.set(id::TITLE, format!("Episodes {first}-{last}"));
                }
                (None, [one]) => hints.set(id::TITLE, format!("Episode {one}")),
                (None, []) => {}
            }
        }
        _ => {
            if let Some(title) = &name.title {
                hints.set(id::TITLE, title.as_str());
            }
            if let Some(year) = name.year {
                hints.set(id::YEAR, i64::from(year));
            }
        }
    }
    hints
}

fn stream_shape(streams: Streams) -> Shape {
    Shape {
        toc: chapters::toc(&streams.chapters),
        stream: Some(StreamShape {
            tracks: streams.tracks,
            clock: shape::clock::MEDIA.to_string(),
            start_wall: None,
            duration_ms: streams.duration_ms,
        }),
        ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
    }
}

fn kind_info(
    id: &str,
    title: &str,
    card: &str,
    shape: Shape,
    parent: Option<&str>,
) -> ItemKindInfo {
    ItemKindInfo {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(IconRef::symbol(id)),
        card: Some(card.to_string()),
        shape,
        parent: parent.map(String::from),
        selectors: if CUT.contains(&id) {
            vec![SelectorDef {
                kind: vocab::selector::TIME.to_string(),
                title: "Time".to_string(),
                syntax: "START_MS-END_MS, or START_MS- to the end, in milliseconds".to_string(),
                examples: vec!["0-60000".to_string(), "60000-".to_string()],
            }]
        } else {
            Vec::new()
        },
        ..ItemKindInfo::default()
    }
}

/// Reads what a stream's container says, by its first bytes.
fn read<R: Read + Seek>(mut reader: R) -> Result<(Container, Streams), ProviderError> {
    let mut head = [0; 256];
    let mut got = 0;
    while got < head.len() {
        let n = reader.read(&mut head[got..]).map_err(|e| from_io(&e))?;
        if n == 0 {
            break;
        }
        got += n;
    }
    reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    let found =
        sniff(&head[..got]).ok_or_else(|| error::bad_value("not a video container this knows"))?;
    let streams = match found {
        Container::Matroska | Container::WebM => container::matroska(reader)?,
        Container::Mp4 | Container::QuickTime => container::mp4(reader)?,
        Container::Avi => container::avi_file(reader)?,
        Container::MpegPs => container::program_stream(reader)?,
        Container::MpegTs => Streams::default(),
    };
    Ok((found, streams))
}

/// Videos, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_content_video", name = "Video")]
pub struct Video;

impl ContentType for Video {
    fn page(
        &self,
        item: areyto_api::kinds::content_type::PageItem,
    ) -> Result<areyto_api::kinds::content_type::Page, ProviderError> {
        Ok(areyto_content_streams::page(item))
    }

    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let container = || Shape::new(shape::temporality::STATIC, shape::structure::CONTAINER);
        let stream = || stream_shape(Streams::default());
        let (poster, wide) = (vocab::card::POSTER, vocab::card::WIDE);
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Video".to_string(),
            icon: Some(IconRef::symbol(kind::VIDEO)),
            item_kinds: vec![
                kind_info(kind::MOVIE, "Movie", poster, stream(), None),
                kind_info(kind::EPISODE, "Episode", wide, stream(), Some(kind::SEASON)),
                kind_info(
                    kind::SEASON,
                    "Season",
                    poster,
                    container(),
                    Some(kind::SERIES),
                ),
                kind_info(kind::SERIES, "Series", poster, container(), None),
                kind_info(kind::VIDEO, "Video", wide, stream(), None),
            ],
            formats: [formats::MKV, formats::MP4].map(String::from).to_vec(),
            name_hints: EXTENSIONS.iter().map(|e| format!("*.{e}")).collect(),
            records: vec![VideoFile::declaration()?],
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            reader_version: Some(11),
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let file = names::file_name(&probe.name);
        let ext = extension(file);
        let sniffed = probe.head.as_ref().and_then(|h| sniff(h.as_ref()));
        let known = EXTENSIONS.contains(&ext.as_str());
        if AUDIO_EXTENSIONS.contains(&ext.as_str()) || (sniffed.is_none() && !known) {
            return Ok(Recognition::not_mine());
        }
        // The key carries the folders (`Show/Season 1/…`) that name a series.
        let path = if probe.key.is_empty() {
            probe.name.as_str()
        } else {
            probe.key.as_str()
        };
        let name = parse(path);
        let (group, positions) = placed(&name);
        let confidence = match (sniffed.is_some(), name.disc) {
            // A later disc belongs to the first, which claims it as a part.
            (_, Some(n)) if n > 1 => 50,
            (true, _) => 90,
            (false, _) => 70,
        };
        Ok(Recognition {
            item_kind: name.kind.to_string(),
            confidence,
            group,
            positions,
            parts: parts(file, &probe.siblings),
            shape: None,
            format: sniffed.map(|c| c.mime().to_string()),
            hints: hints(&name),
        })
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let (found, streams) = read(Reader::new(stream))?;
        let mut facts = Map::new();
        if let Some(title) = &streams.title {
            facts.set("title", title.as_str());
        }
        let file = VideoFile {
            format: found.name().to_string(),
            width: streams.size.map(|(w, _)| w),
            height: streams.size.map(|(_, h)| h),
            duration_ms: streams.duration_ms,
        };
        let own = OwnRows::of(FILE_RECORD, &[file])
            .map_err(|e| error::bad_value(&format!("a file row: {e:?}")))?;
        let notices = streams
            .notices
            .iter()
            .map(|text| Notice {
                level: vocab::level::WARNING.to_string(),
                subject: None,
                text: text.clone(),
            })
            .collect();
        Ok(Probed {
            facts,
            notices,
            shape: Some(stream_shape(streams)),
            times: Vec::new(),
            facets: Vec::new(),
            parts: Vec::new(),
            own: vec![own],
        })
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        if !CUT.contains(&item_kind.as_str()) || selector.kind != vocab::selector::TIME {
            return Err(error::bad_value(&format!(
                "a {item_kind} is not cut by '{}'",
                selector.kind
            )));
        }
        areyto_api::selector::normalise(&selector)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
