//! Kodi-style NFO files as areyto metadata.
//!
//! [`Nfo`] is a metadata provider for films, episodes and series. It finds the NFO beside an item
//! (`<name>.nfo`, or `movie.nfo` in a film's folder; `tvshow.nfo` in a series' folder), reads its
//! titles, plot, year, genres, tags, studios, ids, cast and crew, dates, and an episode's season and
//! number, and writes a record back into the same file. A write changes only the elements the record
//! speaks for: artwork, stream details, comments and everything else it does not know stay as they
//! were. The pictures beside the item (`poster.jpg`, `<name>-fanart.jpg`) are its artwork, with or
//! without an NFO. Everything goes through the `SourceAccess` the core lends.

#![forbid(unsafe_code)]

mod tree;

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Status, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Written};
use areyto_api::models::{ArtRef, GroupKey, Image, ItemRef, Notice, Person, Record};
use areyto_api::shape::{Position, SetRef};
use areyto_api::time::TimeValue;
use areyto_api::{Metadata, SourceAccess, error, names};
use areyto_kit::dates;
use quick_xml::events::{BytesDecl, BytesText, Event};

use tree::{Document, Element};

/// This provider's id.
pub const ID: &str = "nfo";

/// The content type it covers, by id.
pub const CONTENT_TYPE: &str = "video";

/// The largest NFO read, in bytes.
pub const MAX_SIZE: u64 = 1024 * 1024;

/// The largest picture read, in bytes.
pub const MAX_ART: u64 = 32 * 1024 * 1024;

/// How sure pictures alone, with no NFO, are to be the item's.
pub const ART_ONLY: u8 = 80;

/// The extensions of the pictures beside an item, in the order they are looked for, with their formats.
pub const ART_EXTENSIONS: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("webp", "image/webp"),
];

/// The pictures beside an item, by role: each role's names in the order they are looked for. `<stem>-<name>` beside
/// a file is its own and comes first; a bare name is the folder's, for a film or inside a series' folder.
const ART: &[(&str, &[&str], &[&str])] = &[
    (names::art::POSTER, &["poster"], &["poster", "folder"]),
    (names::art::COVER, &["cover"], &["cover"]),
    (
        names::art::BACKDROP,
        &["fanart", "backdrop"],
        &["fanart", "backdrop"],
    ),
    (names::art::THUMB, &["thumb"], &[]),
    (names::art::LOGO, &["logo"], &["logo"]),
];

/// The item kinds an NFO describes, as the video content type names them.
pub mod kind {
    /// A film.
    pub const MOVIE: &str = "movie";
    /// One episode of a series.
    pub const EPISODE: &str = "episode";
    /// A series, as a folder.
    pub const SERIES: &str = "series";
    /// A season of a series.
    pub const SEASON: &str = "season";
}

/// The facets an NFO holds beyond areyto's common ones.
pub mod facet {
    /// The title in the original language.
    pub const ORIGINAL_TITLE: &str = "original_title";
    /// The title to sort by.
    pub const SORT_TITLE: &str = "sort_title";
    /// A line of promotion.
    pub const TAGLINE: &str = "tagline";
    /// The age rating, as written: `PG-13`, `TV-MA`.
    pub const AGE_RATING: &str = "age_rating";
    /// The studios.
    pub const STUDIO: &str = "studio";
    /// The countries of production.
    pub const COUNTRY: &str = "country";
}

/// Single-text facets and the element each is written as.
const TEXTS: &[(&str, &str)] = &[
    (id::TITLE, "title"),
    (facet::ORIGINAL_TITLE, "originaltitle"),
    (facet::SORT_TITLE, "sorttitle"),
    (id::SUMMARY, "plot"),
    (facet::TAGLINE, "tagline"),
    (facet::AGE_RATING, "mpaa"),
    (id::SERIES, "showtitle"),
];

/// List facets and the element each value is written as.
const LISTS: &[(&str, &str)] = &[
    (id::GENRE, "genre"),
    (id::LABELS, "tag"),
    (facet::STUDIO, "studio"),
    (facet::COUNTRY, "country"),
];

/// People's roles and the element each is written as.
const ROLES: &[(&str, &str)] = &[
    ("actor", "actor"),
    ("director", "director"),
    ("writer", "credits"),
];

/// The root element an NFO for an item kind has.
fn root_for(item_kind: Option<&str>) -> &'static str {
    match item_kind {
        Some(kind::EPISODE) => "episodedetails",
        Some(kind::SERIES) => "tvshow",
        _ => "movie",
    }
}

/// The element a root keeps its date in, and the time reason of that date.
fn date_of(root: &str) -> (&'static str, &'static str) {
    if root == "episodedetails" {
        ("aired", names::time_reason::AIRED)
    } else {
        ("premiered", names::time_reason::RELEASED)
    }
}

/// A time written as precisely as it is known: `2010`, `2010-07` or `2010-07-16`.
fn written_date(time: &TimeValue) -> String {
    let day = dates::day(time.start);
    let keep = match time.precision.as_str() {
        p if p == names::precision::YEAR => 4,
        p if p == names::precision::MONTH => 7,
        _ => day.len(),
    };
    day.get(..keep).unwrap_or(&day).to_string()
}

/// Metadata from NFO files.
#[derive(Debug, Clone, Default, Provider)]
#[provider(
    Metadata,
    crate = ::areyto_api::guatiao,
    id = "areyto_metadata_nfo",
    name = "NFO files"
)]
pub struct Nfo;

fn source() -> String {
    names::source::of(names::source::METADATA, ID)
}

fn is_not_found(e: &ProviderError) -> bool {
    e.status == Status::GUATIAO_ERR_NOT_FOUND
}

/// The NFO keys that may describe `item`, most specific first, with how sure each is.
fn places(item: &ItemRef, dir: bool) -> Result<Vec<(String, u8)>, ProviderError> {
    let key = item
        .key
        .as_deref()
        .ok_or_else(|| error::bad_value("the item has no key in its source"))?;
    if dir || item.item_kind.as_deref() == Some(kind::SERIES) {
        return Ok(vec![(format!("{key}/tvshow.nfo"), 95)]);
    }
    let (folder, name) = key.rsplit_once('/').map_or(("", key), |(f, n)| (f, n));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let join = |file: &str| {
        if folder.is_empty() {
            file.to_string()
        } else {
            format!("{folder}/{file}")
        }
    };
    let mut places = vec![(join(&format!("{stem}.nfo")), 95)];
    if item.item_kind.as_deref() != Some(kind::EPISODE) {
        // A folder may hold more than one film.
        places.push((join("movie.nfo"), 80));
    }
    Ok(places)
}

/// The bytes of `key`, refused with `too_large` past `max`.
fn read_whole(
    key: &str,
    at: &mut dyn SourceAccess,
    max: u64,
    too_large: &str,
) -> Result<Vec<u8>, ProviderError> {
    let mut bytes = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let offset = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if offset > max {
            return Err(error::refused(too_large));
        }
        let n = usize::try_from(at.read(key, offset, &mut buffer)?).unwrap_or(0);
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..n.min(buffer.len())]);
    }
    Ok(bytes)
}

fn load(key: &str, at: &mut dyn SourceAccess) -> Result<Document, ProviderError> {
    if !key.ends_with(".nfo") {
        return Err(error::bad_value("an NFO's key ends in .nfo"));
    }
    let bytes = read_whole(key, at, MAX_SIZE, "an NFO larger than 1 MiB")?;
    let text =
        String::from_utf8(bytes).map_err(|_| error::bad_value("an NFO that is not UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    tree::parse(text).map_err(|e| error::bad_value(&format!("not an NFO: {e}")))
}

fn text_value(value: &Value) -> Option<String> {
    if let Ok(text) = String::from_value(value) {
        return Some(text);
    }
    i64::from_value(value).ok().map(|n| n.to_string())
}

fn list_value(value: &Value) -> Option<Vec<String>> {
    if let Ok(list) = Vec::<String>::from_value(value) {
        return Some(list);
    }
    String::from_value(value).ok().map(|one| vec![one])
}

/// A date element's text as a time of the given reason.
fn time_of(text: &str, reason: &str) -> Option<TimeValue> {
    let span = dates::parse(text)?;
    Some(TimeValue {
        start: span.start,
        end: Some(span.end),
        reason: reason.to_string(),
        precision: span.precision.to_string(),
        tz: None,
        source: source(),
    })
}

/// An episode's place in its season and series.
fn positions(show: &str, season: &str, episode: &str) -> Vec<Position> {
    let group = |kind: &str, key: String, title: String, index: Option<String>| SetRef {
        item: None,
        group: Some(GroupKey {
            kind: kind.to_string(),
            key,
            title,
            index,
            within: None,
        }),
    };
    vec![
        Position {
            set: group(kind::SERIES, show.to_string(), show.to_string(), None),
            axis: names::axis::SEASON.to_string(),
            index: season.to_string(),
            ..Position::default()
        },
        Position {
            set: group(
                kind::SEASON,
                format!("{show}/{season}"),
                format!("Season {season}"),
                Some(season.to_string()),
            ),
            axis: names::axis::EPISODE.to_string(),
            index: episode.to_string(),
            ..Position::default()
        },
    ]
}

/// What an NFO says, as a record.
fn record_of(root: &Element) -> Record {
    let mut record = Record::default();
    for (facet, element) in TEXTS {
        // A plot, or the short outline when there is none.
        let text = root.child_text(element).or_else(|| {
            (*facet == id::SUMMARY)
                .then(|| root.child_text("outline"))
                .flatten()
        });
        if let Some(text) = text {
            record.fields.set(facet, text);
        }
    }
    if let Some(year) = root.child_text("year").and_then(|y| y.parse::<i64>().ok()) {
        record.fields.set(id::YEAR, year);
    }
    for (facet, element) in LISTS {
        let mut list = List::new();
        for value in root
            .all(element)
            .map(Element::text)
            .filter(|t| !t.is_empty())
        {
            list.push(value);
        }
        if !list.is_empty() {
            record.fields.set(facet, list);
        }
    }

    for uid in root.all("uniqueid") {
        let value = uid.text();
        if let (Some(scheme), false) = (uid.attr("type"), value.is_empty()) {
            record.ids.set(&scheme.to_lowercase(), value);
        }
    }
    for (element, scheme) in [("imdbid", "imdb"), ("tmdbid", "tmdb"), ("tvdbid", "tvdb")] {
        if let (Some(value), false) = (root.child_text(element), record.ids.contains_key(scheme)) {
            record.ids.set(scheme, value);
        }
    }
    if let Some(value) = root.child_text("id").filter(|v| v.starts_with("tt"))
        && !record.ids.contains_key("imdb")
    {
        record.ids.set("imdb", value);
    }

    for actor in root.all("actor") {
        if let Some(name) = actor.child_text("name") {
            record.people.push(Person {
                name,
                role: "actor".to_string(),
                character: actor.child_text("role"),
                ..Person::default()
            });
        }
    }
    for (role, element) in &ROLES[1..] {
        for name in root
            .all(element)
            .map(Element::text)
            .filter(|t| !t.is_empty())
        {
            record.people.push(Person {
                name,
                role: (*role).to_string(),
                ..Person::default()
            });
        }
    }

    let (date_element, reason) = date_of(&root.name);
    if let Some(time) = root
        .child_text(date_element)
        .and_then(|d| time_of(&d, reason))
    {
        record.times.push(time);
    }

    if root.name == "episodedetails" {
        let show = root.child_text("showtitle");
        let season = root
            .child_text("season")
            .filter(|s| s.parse::<u32>().is_ok());
        let episode = root
            .child_text("episode")
            .filter(|e| e.parse::<u32>().is_ok());
        if let (Some(show), Some(season), Some(episode)) = (show, season, episode) {
            record.positions = positions(&show, &season, &episode);
        }
    }
    record
}

/// Writes `record` into `root`, answering what it could not write.
fn apply(root: &mut Element, record: &Record) -> Vec<Notice> {
    let mut notices = Vec::new();
    let (date_element, reason) = date_of(&root.name);

    for entry in record.fields.iter() {
        let facet = entry.key();
        let value = entry.value();
        if let Some((_, element)) = TEXTS.iter().find(|(f, _)| *f == facet) {
            match text_value(value) {
                Some(text) => root.replace(
                    |e| e.name == *element,
                    vec![Element::with_text(element, &text)],
                ),
                None => notices.push(Notice::warning(facet, "not written: not one text")),
            }
        } else if let Some((_, element)) = LISTS.iter().find(|(f, _)| *f == facet) {
            match list_value(value) {
                Some(list) => root.replace(
                    |e| e.name == *element,
                    list.iter()
                        .map(|v| Element::with_text(element, v))
                        .collect(),
                ),
                None => notices.push(Notice::warning(facet, "not written: not a list of texts")),
            }
        } else if facet == id::YEAR {
            match text_value(value) {
                Some(year) => root.replace(
                    |e| e.name == "year",
                    vec![Element::with_text("year", &year)],
                ),
                None => notices.push(Notice::warning(facet, "not written: not a year")),
            }
        } else {
            notices.push(Notice::warning(
                facet,
                "not written: an NFO has no element for it",
            ));
        }
    }

    for entry in record.ids.iter() {
        let scheme = entry.key().to_string();
        let Some(value) = text_value(entry.value()) else {
            continue;
        };
        let old = root
            .all("uniqueid")
            .find(|e| e.attr("type") == Some(scheme.as_str()))
            .cloned();
        let mut uid = old.unwrap_or_else(|| {
            let mut e = Element::new("uniqueid");
            e.set_attr("type", &scheme);
            e
        });
        uid.set_text(&value);
        root.replace(
            |e| e.name == "uniqueid" && e.attr("type") == Some(scheme.as_str()),
            vec![uid],
        );
    }

    for (role, element) in ROLES {
        let people: Vec<&Person> = record.people.iter().filter(|p| p.role == *role).collect();
        if people.is_empty() {
            continue;
        }
        let new = if *role == "actor" {
            people
                .iter()
                .map(|person| {
                    // An actor already there keeps what areyto does not read: thumb, order.
                    let old = root
                        .all("actor")
                        .find(|a| a.child_text("name").as_deref() == Some(person.name.as_str()))
                        .cloned();
                    let mut actor = old.unwrap_or_else(|| Element::new("actor"));
                    actor.replace(
                        |e| e.name == "name",
                        vec![Element::with_text("name", &person.name)],
                    );
                    let role = person
                        .character
                        .iter()
                        .map(|c| Element::with_text("role", c))
                        .collect();
                    actor.replace(|e| e.name == "role", role);
                    actor
                })
                .collect()
        } else {
            people
                .iter()
                .map(|p| Element::with_text(element, &p.name))
                .collect()
        };
        root.replace(|e| e.name == *element, new);
    }
    for person in &record.people {
        if !ROLES.iter().any(|(role, _)| *role == person.role) {
            notices.push(Notice::warning(
                "people",
                format!("not written: no NFO element for {}", person.role),
            ));
        }
    }

    for time in &record.times {
        if time.reason == reason {
            root.replace(
                |e| e.name == date_element,
                vec![Element::with_text(date_element, &written_date(time))],
            );
        } else {
            notices.push(Notice::warning(
                "times",
                format!("not written: no NFO element for {}", time.reason),
            ));
        }
    }

    for position in &record.positions {
        let element = match position.axis.as_str() {
            a if a == names::axis::SEASON && root.name == "episodedetails" => "season",
            a if a == names::axis::EPISODE && root.name == "episodedetails" => "episode",
            _ => {
                notices.push(Notice::warning(
                    "positions",
                    format!("not written: no NFO element for {}", position.axis),
                ));
                continue;
            }
        };
        root.replace(
            |e| e.name == element,
            vec![Element::with_text(element, &position.index)],
        );
        if element == "season"
            && !record.fields.contains_key(id::SERIES)
            && let Some(show) = position.set.group.as_ref().map(|g| g.title.as_str())
        {
            root.replace(
                |e| e.name == "showtitle",
                vec![Element::with_text("showtitle", show)],
            );
        }
    }
    notices
}

/// The format of a picture beside an item, by its key's extension.
fn art_format(key: &str) -> Option<&'static str> {
    let (_, extension) = key.rsplit_once('.')?;
    ART_EXTENSIONS
        .iter()
        .find(|(e, _)| e.eq_ignore_ascii_case(extension))
        .map(|(_, format)| *format)
}

/// Whether `key` is an entry `at` has.
fn exists(key: &str, at: &mut dyn SourceAccess) -> Result<bool, ProviderError> {
    match at.stat(key) {
        Ok(_) => Ok(true),
        Err(e) if is_not_found(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// An NFO that exists: its key, how sure it is to describe the item, and its document when it parses.
type Found = (String, u8, Result<Document, ProviderError>);

impl Nfo {
    /// The key of `item` and whether it is a folder.
    fn located<'i>(
        item: &'i ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<(&'i str, bool), ProviderError> {
        let key = item
            .key
            .as_deref()
            .ok_or_else(|| error::bad_value("the item has no key in its source"))?;
        let dir = match at.stat(key) {
            Ok(entry) => entry.dir,
            Err(e) if is_not_found(&e) => false,
            Err(e) => return Err(e),
        };
        Ok((key, dir))
    }

    /// The pictures beside `item`, one for each role found: `<stem>-<name>` beside a file, then a bare name in its
    /// folder (not for an episode, whose folder is its season's); a bare name inside a series' folder.
    fn art(item: &ItemRef, at: &mut dyn SourceAccess) -> Result<Vec<ArtRef>, ProviderError> {
        let (key, dir) = Nfo::located(item, at)?;
        let item_kind = item.item_kind.as_deref();
        let folder_wide = dir || item_kind == Some(kind::SERIES);
        let (folder, stem) = if folder_wide {
            (key, None)
        } else {
            let (folder, name) = key.rsplit_once('/').map_or(("", key), |(f, n)| (f, n));
            (
                folder,
                Some(name.rsplit_once('.').map_or(name, |(stem, _)| stem)),
            )
        };
        let join = |file: &str| {
            if folder.is_empty() {
                file.to_string()
            } else {
                format!("{folder}/{file}")
            }
        };
        let mut found = Vec::new();
        for (role, own, shared) in ART {
            let mut names: Vec<String> = Vec::new();
            if let Some(stem) = stem {
                names.extend(own.iter().map(|n| format!("{stem}-{n}")));
            }
            if folder_wide || item_kind != Some(kind::EPISODE) {
                names.extend(shared.iter().map(|n| (*n).to_string()));
            }
            'role: for name in &names {
                for (extension, _) in ART_EXTENSIONS {
                    let candidate = join(&format!("{name}.{extension}"));
                    if exists(&candidate, at)? {
                        found.push(ArtRef {
                            kind: (*role).to_string(),
                            key: candidate,
                            ..ArtRef::default()
                        });
                        break 'role;
                    }
                }
            }
        }
        Ok(found)
    }

    /// The NFOs that exist for `item`, most specific first.
    fn existing(item: &ItemRef, at: &mut dyn SourceAccess) -> Result<Vec<Found>, ProviderError> {
        let (_, dir) = Nfo::located(item, at)?;
        let mut found = Vec::new();
        for (place, confidence) in places(item, dir)? {
            match at.stat(&place) {
                Ok(_) => {
                    let doc = load(&place, at);
                    found.push((place, confidence, doc));
                }
                Err(e) if is_not_found(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(found)
    }
}

impl Metadata for Nfo {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            records: Vec::new(),
            // 1: the pictures beside an item are its artwork.
            reader_version: Some(1),
            id: ID.to_string(),
            title: "NFO files".to_string(),
            content_types: vec![CONTENT_TYPE.to_string()],
            location: names::location::SIDECAR.to_string(),
            facets: TEXTS
                .iter()
                .chain(LISTS)
                .map(|(facet, _)| *facet)
                .chain([id::YEAR, id::PEOPLE])
                .map(String::from)
                .collect(),
            writes: true,
            artwork: true,
            sends_content: false,
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let mut candidates = Vec::new();
        for (key, confidence, doc) in Nfo::existing(&item, at)? {
            let mut detail = Map::new();
            let (title, year) = match &doc {
                Ok(doc) => {
                    detail.set("root", doc.root.name.as_str());
                    (
                        doc.root.child_text("title").unwrap_or_default(),
                        doc.root.child_text("year").and_then(|y| y.parse().ok()),
                    )
                }
                // Named so the core can report why reading it fails.
                Err(_) => (String::new(), None),
            };
            candidates.push(Candidate {
                key,
                title,
                year,
                confidence: if doc.is_ok() { confidence } else { 10 },
                detail,
                ..Candidate::default()
            });
        }
        // With no NFO, pictures alone are named, by the first one's key.
        if candidates.is_empty() {
            let art = Nfo::art(&item, at)?;
            if let Some(first) = art.first() {
                let mut detail = Map::new();
                let mut roles = List::new();
                for a in &art {
                    roles.push(a.kind.as_str());
                }
                detail.set("art", roles);
                candidates.push(Candidate {
                    key: first.key.clone(),
                    title: String::new(),
                    year: None,
                    confidence: ART_ONLY,
                    detail,
                    ..Candidate::default()
                });
            }
        }
        Ok(candidates)
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        if art_format(key).is_some() {
            let artwork = Nfo::art(&item, at)?;
            if artwork.is_empty() {
                return Err(error::not_found("no picture beside the item"));
            }
            return Ok(Record {
                artwork,
                ..Record::default()
            });
        }
        let mut record = record_of(&load(key, at)?.root);
        record.artwork = Nfo::art(&item, at)?;
        Ok(record)
    }

    /// The picture beside the item that `art` names, read whole.
    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = item;
        let format = art_format(&art.key)
            .ok_or_else(|| error::bad_value("not a picture this provider names"))?;
        let bytes = read_whole(&art.key, at, MAX_ART, "a picture larger than 32 MiB")?;
        Ok(Image {
            mime: format.to_string(),
            bytes: Bytes(bytes),
        })
    }

    fn write(
        &self,
        item: ItemRef,
        record: Record,
        at: &mut dyn SourceAccess,
    ) -> Result<Written, ProviderError> {
        let existing = Nfo::existing(&item, at)?;
        let (key, mut doc) = match existing.into_iter().next() {
            Some((key, _, doc)) => (key, doc?),
            None => {
                let dir = item.item_kind.as_deref() == Some(kind::SERIES);
                let (key, _) = places(&item, dir)?.swap_remove(0);
                let root = root_for(item.item_kind.as_deref());
                let decl = Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes")));
                (
                    key,
                    Document {
                        before: vec![decl, Event::Text(BytesText::from_escaped("\n"))],
                        root: Element::root(root),
                        after: Vec::new(),
                    },
                )
            }
        };
        let notices = apply(&mut doc.root, &record);
        at.write(&key, &tree::write(&doc))?;
        Ok(Written {
            keys: vec![key],
            notices,
        })
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
