//! An Emby or Jellyfin server as a source of what it already knows about the same files.
//!
//! [`Emby`] is a metadata provider at location `remote`: the record another catalog already paired with an item. It
//! matches an item by its file, never by its name: the server's path of each item it holds, read once for many items
//! (its whole list with paths, ids, pictures and facts, paged) and kept for [`EmbyConfig::index_minutes`], is turned
//! into a source and key here through the path pairs of its settings, or through a pair it discovers by comparing the
//! ends of paths. A series, a season or an album is matched through its members' files. It reads only: every request
//! is a `GET`, its key is sent as a header and never shown, and nothing of an item leaves the owner's machines but the
//! request for what that server already holds.

#![forbid(unsafe_code)]

pub mod dto;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::time::Duration;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Pace};
use areyto_api::models::{ArtRef, Image, ItemRef, Person, Record};
use areyto_api::time::TimeValue;
use areyto_api::{Metadata, SourceAccess, error, names};
use areyto_kit::dates;
use areyto_kit::web::{self, Client, Failure, Trust};

use dto::{Item as Dto, Page};

extern crate alloc;

/// This provider's id.
pub const ID: &str = "emby";

/// The content types it covers.
pub const CONTENT_TYPES: &[&str] = &["video", "audio"];

/// The item kinds of those types that are containers, and the field of a member's server item that names its
/// container's: a series and a season through an episode, an album through a track.
const CONTAINERS: &[(&str, Field)] = &[
    ("series", Field::Series),
    ("season", Field::Season),
    ("album", Field::Album),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Series,
    Season,
    Album,
}

/// The server's item types it lists: what a film, a series, a season, an episode, an album and a song are there.
pub const TYPES: &str = "Movie,Series,Season,Episode,MusicAlbum,Audio,MusicVideo,Video";

/// The fields asked of each item beyond those every answer has.
pub const FIELDS: &str = "Path,ProviderIds,Overview,Genres,People,Studios,OriginalTitle,PremiereDate,ProductionYear,Taglines,SortName";

/// The largest answer read: a page of the list, a picture.
pub const MAX_ANSWER: u64 = 64 * 1024 * 1024;

/// The facets it fills beyond areyto's common ones.
pub mod facet {
    /// The title in the original language.
    pub const ORIGINAL_TITLE: &str = "original_title";
    /// A line of promotion.
    pub const TAGLINE: &str = "tagline";
    /// The age rating, as written: `PG-13`, `TV-MA`.
    pub const AGE_RATING: &str = "age_rating";
    /// The studios.
    pub const STUDIO: &str = "studio";
    /// What its audience rated it, 0 to 10.
    pub const RATING: &str = "rating";
}

/// A folder of the server and the same folder here: the server's `there` is the root of source `source`, at key
/// `here` (empty for the source's own root).
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PathPair {
    /// The folder as the server names it: `/vault/media/movies`.
    pub there: String,
    /// The source here that holds it.
    pub source: String,
    /// Its key in that source: empty for the source's root.
    #[map(default)]
    pub here: String,
}

/// How a server is reached and how its paths are ours.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct EmbyConfig {
    /// Its address: `https://media.lan:8920`, with `/emby` after it for a server that wants it. Empty: off.
    #[map(default)]
    pub address: String,
    /// A file holding its API key (made in its dashboard, under API keys), readable by its owner alone. The key is
    /// never written here.
    #[map(default)]
    pub key_file: String,
    /// A PEM file of the authorities its certificate is checked against, in place of the system's.
    #[map(default)]
    pub ca_file: String,
    /// The SHA-256 fingerprint of the one certificate to accept, in place of any check of names or dates: for a
    /// server whose certificate is its own. 64 hexadecimal digits, `:` between pairs allowed.
    #[map(default)]
    pub fingerprint: String,
    /// A person's id on the server whose view of the library is read (`/Users/<id>/Items`); empty reads the whole
    /// library with the key (`/Items`).
    #[map(default)]
    pub user: String,
    /// Its folders and the same folders here.
    #[map(default)]
    pub paths: Vec<PathPair>,
    /// Whether a pair missing from `paths` is found by comparing the ends of the server's paths with an item's key.
    #[map(default = true)]
    pub discover: bool,
    /// How long its list is kept before it is asked again, in minutes.
    #[map(default = 30)]
    pub index_minutes: u32,
    /// Items asked per page of its list.
    #[map(default = 500)]
    pub page: u32,
    /// Calls a second, at most.
    #[map(default = 8)]
    pub per_second: u32,
    /// Calls at once, at most.
    #[map(default = 2)]
    pub at_once: u32,
}

impl Default for EmbyConfig {
    fn default() -> EmbyConfig {
        EmbyConfig {
            address: String::new(),
            key_file: String::new(),
            ca_file: String::new(),
            fingerprint: String::new(),
            user: String::new(),
            paths: Vec::new(),
            discover: true,
            index_minutes: 30,
            page: 500,
            per_second: 8,
            at_once: 2,
        }
    }
}

/// The server's list, as last read.
#[derive(Debug, Default)]
struct Index {
    read_at: Option<Instant>,
    by_id: BTreeMap<String, Dto>,
    by_path: BTreeMap<String, Vec<String>>,
}

/// An Emby or Jellyfin server.
#[derive(Debug, Clone, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "areyto_metadata_emby", name = "Emby or Jellyfin", config = EmbyConfig)]
pub struct Emby {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    client: Client,
    config: EmbyConfig,
    index: Mutex<Index>,
    found: Mutex<Vec<PathPair>>,
}

impl TryFrom<EmbyConfig> for Emby {
    type Error = ProviderError;

    fn try_from(config: EmbyConfig) -> Result<Emby, ProviderError> {
        if config.address.trim().is_empty() {
            return Err(error::refused("no address: set `address` and `key_file`"));
        }
        if config.key_file.trim().is_empty() {
            return Err(error::refused(
                "no key: set `key_file` to a file holding the API key",
            ));
        }
        let key = web::read_private(Path::new(config.key_file.trim()))
            .map_err(|e| error::refused(&e.to_string()))?;
        if key.is_empty() {
            return Err(error::refused(&format!(
                "{}: empty",
                config.key_file.trim()
            )));
        }
        Emby::new(config, &key)
    }
}

/// A lock that a panic elsewhere left poisoned is still the data.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A path as compared: `/` between folders, none at the end.
fn normal(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_string()
}

/// `path` below `folder`, `/` between them: `None` when it is not below it.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(path.trim_start_matches('/'));
    }
    path.strip_prefix(folder)?.strip_prefix('/')
}

fn from_failure(e: Failure) -> ProviderError {
    match e {
        Failure::Wait(seconds, text) => error::busy_for(seconds, &text),
        Failure::NotFound(text) => error::not_found(&text),
        Failure::Other(text) => error::internal(&text),
    }
}

impl Emby {
    /// A provider of the server `config` names, its key `key`.
    ///
    /// # Errors
    ///
    /// `refused` when the address, the CA file or the fingerprint is not usable.
    pub fn new(config: EmbyConfig, key: &str) -> Result<Emby, ProviderError> {
        let trust = Trust::of(&config.ca_file, &config.fingerprint)
            .map_err(|e| error::refused(&e.to_string()))?;
        // Emby reads `X-Emby-Token`; Jellyfin reads `Authorization` (and `X-Emby-Token` only when told to).
        let headers = vec![
            ("X-Emby-Token".to_string(), key.to_string()),
            (
                "Authorization".to_string(),
                format!("MediaBrowser Client=\"areyto\", Token=\"{key}\""),
            ),
            ("Accept".to_string(), "application/json".to_string()),
        ];
        let client = Client::new(&config.address, &trust, headers)
            .map_err(|e| error::refused(&e.to_string()))?;
        Ok(Emby {
            inner: Arc::new(Inner {
                client,
                config,
                index: Mutex::default(),
                found: Mutex::default(),
            }),
        })
    }

    /// The pairs it found by comparing paths, so far.
    pub fn discovered(&self) -> Vec<PathPair> {
        lock(&self.inner.found).clone()
    }

    /// The path of the list: the whole library's, or one person's view of it.
    fn items_path(&self) -> String {
        let user = self.inner.config.user.trim();
        if user.is_empty() {
            "/Items".to_string()
        } else {
            format!("/Users/{}/Items", web::query_value(user))
        }
    }

    /// Reads the server's whole list, page by page.
    fn read_list(&self) -> Result<Index, ProviderError> {
        let mut index = Index::default();
        let size = self.inner.config.page.max(1);
        let mut start = 0u64;
        loop {
            let path = format!(
                "{}?Recursive=true&IncludeItemTypes={TYPES}&Fields={FIELDS}&StartIndex={start}&Limit={size}&EnableTotalRecordCount=true",
                self.items_path()
            );
            let answer = self
                .inner
                .client
                .get(&path, MAX_ANSWER)
                .map_err(from_failure)?;
            let page: Page = serde_json::from_slice(&answer.body)
                .map_err(|e| error::internal(&format!("the list's page at {start}: {e}")))?;
            let count = page.items.len() as u64;
            for item in page.items {
                if let Some(path) = item.path.as_deref() {
                    index
                        .by_path
                        .entry(normal(path))
                        .or_default()
                        .push(item.id.clone());
                }
                index.by_id.insert(item.id.clone(), item);
            }
            start += count;
            if count == 0 || page.total.is_some_and(|t| start >= t) {
                break;
            }
        }
        index.read_at = Some(Instant::now());
        Ok(index)
    }

    /// Runs `with` on the list, read again when older than its setting allows.
    fn with_index<T>(&self, with: impl FnOnce(&Index) -> T) -> Result<T, ProviderError> {
        let keep = Duration::from_secs(u64::from(self.inner.config.index_minutes) * 60);
        let mut index = lock(&self.inner.index);
        if index.read_at.is_none_or(|at| at.elapsed() > keep) {
            *index = self.read_list()?;
        }
        Ok(with(&index))
    }

    /// The server's items for the entry `key` of `source`: by a pair of its settings, else by a pair found before,
    /// else, when discovering, by the one path of the server that ends with the key (the pair it shows is kept).
    fn by_entry(&self, index: &Index, source: &str, key: &str) -> (Vec<String>, String) {
        let key = key.trim_start_matches('/');
        let found = lock(&self.inner.found).clone();
        let pairs = self
            .inner
            .config
            .paths
            .iter()
            .map(|p| (p, "set"))
            .chain(found.iter().map(|p| (p, "found")));
        for (pair, how) in pairs {
            if pair.source != source {
                continue;
            }
            let Some(rest) = below(key, pair.here.trim_matches('/')) else {
                continue;
            };
            let there = format!("{}/{rest}", normal(&pair.there));
            if let Some(ids) = index.by_path.get(&there) {
                return (
                    ids.clone(),
                    format!("{there} ({how}: {} is {source}:{})", pair.there, pair.here),
                );
            }
        }
        if !self.inner.config.discover || key.is_empty() {
            return (Vec::new(), String::new());
        }
        let tail = format!("/{key}");
        let ends: Vec<(&String, &Vec<String>)> = index
            .by_path
            .iter()
            .filter(|(path, _)| path.ends_with(&tail))
            .collect();
        match ends.as_slice() {
            [(path, ids)] => {
                let there = path[..path.len() - tail.len()].to_string();
                let pair = PathPair {
                    there: there.clone(),
                    source: source.to_string(),
                    here: String::new(),
                };
                let mut found = lock(&self.inner.found);
                if !found.contains(&pair) {
                    found.push(pair);
                }
                (
                    (*ids).clone(),
                    format!("{path} (found: {there} is {source}'s root)"),
                )
            }
            // Several roots end the same way: which one is the item's is not known, so none is taken.
            _ => (Vec::new(), String::new()),
        }
    }

    fn container_field(item: &ItemRef) -> Option<Field> {
        let kind = item.item_kind.as_deref()?;
        CONTAINERS.iter().find(|(k, _)| *k == kind).map(|(_, f)| *f)
    }

    /// Candidates for `item`, from the list.
    fn candidates(&self, index: &Index, item: &ItemRef) -> Vec<Candidate> {
        let candidate = |dto: &Dto, confidence: u8, how: String| {
            let mut detail = Map::new();
            detail.set("path", dto.path.clone().unwrap_or_default());
            detail.set("matched", how);
            if let Some(kind) = &dto.kind {
                detail.set("type", kind.as_str());
            }
            Candidate {
                key: dto.id.clone(),
                title: dto.name.clone().unwrap_or_default(),
                year: dto.production_year,
                confidence,
                detail,
                artwork: artwork(dto).into_iter().take(1).collect(),
            }
        };
        if let (Some(source), Some(key)) = (&item.source, &item.key) {
            let (ids, how) = self.by_entry(index, source, key);
            let confidence = if ids.len() == 1 { 100 } else { 50 };
            return ids
                .iter()
                .filter_map(|id| index.by_id.get(id))
                .map(|dto| candidate(dto, confidence, how.clone()))
                .collect();
        }
        let Some(field) = Emby::container_field(item) else {
            return Vec::new();
        };
        // A container is its members' container there: the one most of them name.
        let mut named: BTreeMap<String, usize> = BTreeMap::new();
        let mut matched = 0;
        for member in &item.members {
            let (ids, _) = self.by_entry(index, &member.source, &member.key);
            let [id] = ids.as_slice() else { continue };
            let Some(dto) = index.by_id.get(id) else {
                continue;
            };
            let parent = match field {
                Field::Series => dto.series_id.clone(),
                Field::Season => dto.season_id.clone(),
                Field::Album => dto.album_id.clone().or_else(|| dto.parent_id.clone()),
            };
            if let Some(parent) = parent {
                matched += 1;
                *named.entry(parent).or_default() += 1;
            }
        }
        let mut found: Vec<(String, usize)> = named.into_iter().collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        found
            .iter()
            .filter_map(|(id, n)| {
                let dto = index.by_id.get(id)?;
                // Every member that matched names it: as sure as a file. Members that disagree: a person decides.
                let confidence = if *n == matched {
                    100
                } else {
                    u8::try_from(n * 60 / matched.max(1)).unwrap_or(60)
                };
                Some(candidate(
                    dto,
                    confidence,
                    format!("{n} of {} members' files", item.members.len()),
                ))
            })
            .collect()
    }
}

/// The time reason of a server item's premiere: an episode airs, anything else is released.
fn reason(dto: &Dto) -> &'static str {
    if dto.kind.as_deref() == Some("Episode") {
        names::time_reason::AIRED
    } else {
        names::time_reason::RELEASED
    }
}

/// The catalog an id of the server is: `Tmdb` is `tmdb`, `MusicBrainzAlbum` is `musicbrainz_album`.
pub fn catalog(scheme: &str) -> String {
    let mut out = String::new();
    let mut after_lower = false;
    for c in scheme.chars() {
        if c.is_uppercase() && after_lower {
            out.push('_');
        }
        after_lower = c.is_lowercase() || c.is_ascii_digit();
        out.extend(c.to_lowercase());
    }
    let out = out.replace("music_brainz", "musicbrainz");
    if out == "ani_db" {
        "anidb".to_string()
    } else {
        out
    }
}

/// A person's role there as a facet id.
fn role(kind: &str) -> String {
    match kind {
        "Actor" | "GuestStar" => "actor".to_string(),
        "Director" => "director".to_string(),
        "Writer" => "writer".to_string(),
        other => catalog(other),
    }
}

/// The role of a picture there, as areyto names it, for an item of `kind`.
fn art_role(image: &str, kind: Option<&str>) -> Option<&'static str> {
    Some(match (image, kind) {
        ("Primary", Some("Episode" | "Video" | "MusicVideo")) => names::art::STILL,
        ("Primary", Some("MusicAlbum" | "Audio")) => names::art::COVER,
        ("Primary", _) => names::art::POSTER,
        ("Backdrop", _) => names::art::BACKDROP,
        ("Logo", _) => names::art::LOGO,
        ("Thumb", _) => names::art::THUMB,
        _ => return None,
    })
}

/// The picture types it asks for, as the server names them.
const IMAGE_TYPES: &[&str] = &["Primary", "Backdrop", "Logo", "Thumb"];

/// A server item's pictures: each a key `<item>/<type>/<index>/<tag>` it fetches itself.
fn artwork(dto: &Dto) -> Vec<ArtRef> {
    let mut art = Vec::new();
    let kind = dto.kind.as_deref();
    for image in IMAGE_TYPES {
        let tags: Vec<&String> = if *image == "Backdrop" {
            dto.backdrop_image_tags.iter().take(1).collect()
        } else {
            dto.image_tags.get(*image).into_iter().collect()
        };
        for (i, tag) in tags.into_iter().enumerate() {
            if let Some(role) = art_role(image, kind) {
                art.push(ArtRef {
                    kind: role.to_string(),
                    key: format!("{}/{image}/{i}/{tag}", dto.id),
                    ..ArtRef::default()
                });
            }
        }
    }
    art
}

/// A key of a picture it named, checked: only ids, types and tags it could have written.
fn art_key(key: &str) -> Option<(&str, &str, u32, &str)> {
    let mut parts = key.split('/');
    let (id, image, index, tag) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let plain =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (parts.next().is_none() && plain(id) && plain(tag) && IMAGE_TYPES.contains(&image))
        .then_some(())?;
    Some((id, image, index.parse().ok()?, tag))
}

/// What the server says of an item, as a record.
pub fn record(dto: &Dto) -> Record {
    let mut record = Record::default();
    let fields = &mut record.fields;
    if let Some(name) = dto.name.as_deref().filter(|n| !n.is_empty()) {
        fields.set(id::TITLE, name);
    }
    if let Some(original) = dto
        .original_title
        .as_deref()
        .filter(|n| !n.is_empty() && Some(*n) != dto.name.as_deref())
    {
        fields.set(facet::ORIGINAL_TITLE, original);
    }
    if let Some(overview) = dto.overview.as_deref().filter(|n| !n.is_empty()) {
        fields.set(id::SUMMARY, overview);
    }
    if let Some(year) = dto.production_year {
        fields.set(id::YEAR, i64::from(year));
    }
    if let Some(series) = dto.series_name.as_deref().filter(|n| !n.is_empty()) {
        fields.set(id::SERIES, series);
    }
    if let Some(tagline) = dto.taglines.first().filter(|t| !t.is_empty()) {
        fields.set(facet::TAGLINE, tagline.as_str());
    }
    if let Some(rating) = dto.official_rating.as_deref().filter(|r| !r.is_empty()) {
        fields.set(facet::AGE_RATING, rating);
    }
    // A float converts fallibly (NaN has no spelling): one that does not is left out.
    if let Some(rating) = dto.community_rating
        && let Ok(rating) = Value::try_from((rating * 10.0).round() / 10.0)
    {
        fields.set(facet::RATING, rating);
    }
    let list = |values: Vec<String>| {
        let mut list = List::new();
        for v in values.into_iter().filter(|v| !v.is_empty()) {
            list.push(v);
        }
        list
    };
    let genres = list(dto.genres.clone());
    if !genres.is_empty() {
        fields.set(id::GENRE, genres);
    }
    let studios = list(dto.studios.iter().map(|s| s.name.clone()).collect());
    if !studios.is_empty() {
        fields.set(facet::STUDIO, studios);
    }
    for (scheme, value) in &dto.provider_ids {
        if !value.is_empty() {
            record.ids.set(&catalog(scheme), value.as_str());
        }
    }
    record.ids.set(ID, dto.id.as_str());
    for person in &dto.people {
        if person.name.is_empty() {
            continue;
        }
        let kind = person.kind.as_deref().unwrap_or("Actor");
        record.people.push(Person {
            name: person.name.clone(),
            role: role(kind),
            character: (role(kind) == "actor")
                .then(|| person.role.clone())
                .flatten()
                .filter(|r| !r.is_empty()),
            ids: Map::new(),
        });
    }
    if let Some(span) = dto.premiere_date.as_deref().and_then(dates::parse) {
        // A premiere the server keeps as midnight is a day.
        let precision = if span.precision == names::precision::SECOND {
            names::precision::DAY
        } else {
            span.precision
        };
        let day = dates::parse(&dates::day(span.start)).unwrap_or(span);
        record.times.push(TimeValue {
            start: day.start,
            end: Some(day.end),
            reason: reason(dto).to_string(),
            precision: precision.to_string(),
            tz: None,
            source: names::source::of(names::source::METADATA, ID),
        });
    }
    record.artwork = artwork(dto);
    record
}

impl Metadata for Emby {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: ID.to_string(),
            title: "Emby or Jellyfin".to_string(),
            content_types: CONTENT_TYPES.iter().map(|t| (*t).to_string()).collect(),
            location: names::location::REMOTE.to_string(),
            facets: [
                id::TITLE,
                id::YEAR,
                id::GENRE,
                id::SUMMARY,
                id::SERIES,
                facet::ORIGINAL_TITLE,
                facet::TAGLINE,
                facet::AGE_RATING,
                facet::STUDIO,
                facet::RATING,
            ]
            .map(str::to_string)
            .to_vec(),
            writes: false,
            artwork: true,
            // It asks the owner's own server for what that server holds: nothing of an item leaves for anyone else.
            sends_content: false,
            reader_version: Some(1),
            pace: Some(Pace {
                per_second: self.inner.config.per_second.max(1),
                at_once: self.inner.config.at_once.max(1),
            }),
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = at;
        self.with_index(|index| self.candidates(index, &item))
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, at);
        if let Some(dto) = self.with_index(|index| index.by_id.get(key).cloned())? {
            return Ok(record(&dto));
        }
        // Added there since the list was read: asked alone.
        if !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || key.is_empty() {
            return Err(error::bad_value("not an item id of this server"));
        }
        let path = format!("{}?Ids={key}&Fields={FIELDS}", self.items_path());
        let answer = self
            .inner
            .client
            .get(&path, MAX_ANSWER)
            .map_err(from_failure)?;
        let page: Page =
            serde_json::from_slice(&answer.body).map_err(|e| error::internal(&e.to_string()))?;
        page.items
            .into_iter()
            .find(|d| d.id == key)
            .map(|d| record(&d))
            .ok_or_else(|| error::not_found(&format!("item {key}")))
    }

    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = (item, at);
        // Only a picture of this server, by a key it wrote: never an address another provider named.
        let (id, image, index, tag) =
            art_key(&art.key).ok_or_else(|| error::bad_value("not a picture of this server"))?;
        let mut path = format!("/Items/{id}/Images/{image}/{index}?tag={tag}&quality=90");
        if let Some(edge) = art.edge.filter(|e| *e > 0) {
            path.push_str(&format!("&maxWidth={edge}&maxHeight={edge}"));
        }
        let answer = self
            .inner
            .client
            .get(&path, MAX_ANSWER)
            .map_err(from_failure)?;
        let mime = answer
            .mime
            .filter(|m| m.starts_with("image/"))
            .unwrap_or_else(|| "image/jpeg".to_string());
        Ok(Image {
            mime,
            bytes: Bytes::from(answer.body),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{art_key, catalog};

    #[test]
    fn catalogs_are_lowercase_with_words_apart() {
        assert_eq!(catalog("Tmdb"), "tmdb");
        assert_eq!(catalog("Imdb"), "imdb");
        assert_eq!(catalog("Tvdb"), "tvdb");
        assert_eq!(catalog("AniDB"), "anidb");
        assert_eq!(catalog("MusicBrainzAlbum"), "musicbrainz_album");
        assert_eq!(
            catalog("MusicBrainzReleaseGroup"),
            "musicbrainz_release_group"
        );
        assert_eq!(catalog("TmdbCollection"), "tmdb_collection");
    }

    #[test]
    fn only_keys_it_writes_are_pictures() {
        assert_eq!(
            art_key("abc123/Primary/0/ff00"),
            Some(("abc123", "Primary", 0, "ff00"))
        );
        assert_eq!(art_key("abc/Primary/0/ff00/x"), None);
        assert_eq!(art_key("../Primary/0/ff00"), None);
        assert_eq!(art_key("abc/Chapter/0/ff00"), None);
        assert_eq!(art_key("abc/Primary/x/ff00"), None);
        assert_eq!(art_key("abc/Primary/0/a?b=c"), None);
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
