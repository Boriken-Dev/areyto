//! Cinemeta as a source of films and series, with no account and no key.
//!
//! [`Cinemeta`] is a metadata provider at location `online`: Cinemeta is the public catalog behind Stremio, which
//! names films and series by their IMDb ids. A film or a series is found by the `imdb` id its metadata already gives,
//! else by a search of its name, scored by its title and year ([`areyto_kit::score`]); an episode by its series' match
//! and its numbers. It sends a film's or a series' name, so it says `sends_content`; it works as loaded, and
//! [`CinemetaConfig::enabled`] turns it off. Pictures are references, fetched when shown at the size asked.

#![forbid(unsafe_code)]

extern crate alloc;

pub mod dto;

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Pace};
use areyto_api::models::{ArtRef, Image, ItemRef, Notice, Person, Record};
use areyto_api::time::TimeValue;
use areyto_api::{Metadata, SourceAccess, error, names};
use areyto_kit::dates;
use areyto_kit::score::{self, Hit};
use areyto_kit::web::{self, Client, Trust};

use dto::{Answer, Episode, Meta, Search};

/// This provider's id.
pub const ID: &str = "cinemeta";

/// The content type it covers.
pub const CONTENT_TYPE: &str = "video";

/// Where what it says comes from, shown with it.
pub const NOTICE: &str = "Film and series details come from Cinemeta, Stremio's public catalog; areyto is not affiliated with it.";

/// The largest answer read: a long series with every episode, a picture.
pub const MAX_ANSWER: u64 = 32 * 1024 * 1024;

/// How many series are kept between their episodes' lookups, each of which needs the whole series.
pub const KEPT: usize = 8;

/// How long a kept series is used.
pub const KEPT_FOR: Duration = Duration::from_secs(60 * 60);

/// The item kinds it finds, as the video type names them.
pub mod kind {
    /// A film.
    pub const MOVIE: &str = "movie";
    /// A series.
    pub const SERIES: &str = "series";
    /// A season of a series.
    pub const SEASON: &str = "season";
    /// An episode.
    pub const EPISODE: &str = "episode";
}

/// The facets it fills beyond areyto's common ones.
pub mod facet {
    /// What its audience rated it, 0 to 10.
    pub const RATING: &str = "rating";
}

/// How Cinemeta is reached.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct CinemetaConfig {
    /// Whether it is asked. It needs no key; off, no name is sent to it.
    #[map(default = true)]
    pub enabled: bool,
    /// Its catalog's address.
    #[map(default = String::from("https://v3-cinemeta.strem.io"))]
    pub address: String,
    /// The address of its posters, backgrounds and logos.
    #[map(default = String::from("https://images.metahub.space"))]
    pub images: String,
    /// The address of its episodes' stills.
    #[map(default = String::from("https://episodes.metahub.space"))]
    pub stills: String,
    /// The addresses it may send a request on to; any other is refused.
    #[map(default = followed())]
    pub follow: Vec<String>,
    /// Calls a second, at most.
    #[map(default = 4)]
    pub per_second: u32,
    /// Calls at once, at most.
    #[map(default = 2)]
    pub at_once: u32,
}

/// Where it sends requests on to: titles its cache lacks, and the stills, which are TMDB's pictures.
fn followed() -> Vec<String> {
    vec![
        "https://cinemeta-live.strem.io".to_string(),
        "https://image.tmdb.org".to_string(),
    ]
}

impl Default for CinemetaConfig {
    fn default() -> CinemetaConfig {
        CinemetaConfig {
            enabled: true,
            address: "https://v3-cinemeta.strem.io".to_string(),
            images: "https://images.metahub.space".to_string(),
            stills: "https://episodes.metahub.space".to_string(),
            follow: followed(),
            per_second: 4,
            at_once: 2,
        }
    }
}

/// Cinemeta.
#[derive(Debug, Clone, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "areyto_metadata_cinemeta", name = "Cinemeta", config = CinemetaConfig)]
pub struct Cinemeta {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    api: Client,
    images: Client,
    stills: Client,
    config: CinemetaConfig,
    series: Mutex<VecDeque<(Instant, Arc<Meta>)>>,
}

impl TryFrom<CinemetaConfig> for Cinemeta {
    type Error = ProviderError;

    fn try_from(config: CinemetaConfig) -> Result<Cinemeta, ProviderError> {
        if !config.enabled {
            return Err(error::refused("off: set `enabled` to ask it"));
        }
        let client = |address: &str| {
            Client::new(address, &Trust::System, Vec::new())
                .map(|c| c.following(&config.follow))
                .map_err(|e| error::refused(&e.to_string()))
        };
        Ok(Cinemeta {
            inner: Arc::new(Inner {
                api: client(&config.address)?,
                images: client(&config.images)?,
                stills: client(&config.stills)?,
                series: Mutex::new(VecDeque::new()),
                config,
            }),
        })
    }
}

/// Whether `text` is an IMDb title id: `tt` and digits.
fn is_title(text: &str) -> bool {
    text.strip_prefix("tt")
        .is_some_and(|n| (1..=12).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The IMDb id among an item's or a container's ids.
fn imdb(ids: &Map) -> Option<String> {
    let id = <&str>::try_from(ids.get("imdb")?).ok()?;
    is_title(id).then(|| id.to_string())
}

/// The first year of `1999`, `2005-2022` or `2005-03-26T…`.
fn year_of(text: Option<&str>) -> Option<i32> {
    text?.get(..4)?.parse().ok()
}

/// What a key names, checked: `movie/<id>`, `series/<id>`, `series/<id>/<season>/<episode>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key<'a> {
    Film(&'a str),
    Series(&'a str),
    Episode(&'a str, u32, u32),
}

impl<'a> Key<'a> {
    fn of(key: &'a str) -> Option<Key<'a>> {
        let parts: Vec<&str> = key.split('/').collect();
        let key = match parts.as_slice() {
            ["movie", id] => Key::Film(id),
            ["series", id] => Key::Series(id),
            ["series", id, season, episode] => {
                Key::Episode(id, season.parse().ok()?, episode.parse().ok()?)
            }
            _ => return None,
        };
        let (Key::Film(id) | Key::Series(id) | Key::Episode(id, ..)) = key;
        is_title(id).then_some(key)
    }
}

/// A picture's key: its role, its title and, for a still, the episode: `poster/tt0133093`, `still/tt0436992/1/2`.
fn art(role: &str, of: &str, address: Option<&String>) -> Option<ArtRef> {
    address.filter(|a| !a.is_empty())?;
    Some(ArtRef {
        kind: role.to_string(),
        key: format!("{role}/{of}"),
        ..ArtRef::default()
    })
}

fn hit(meta: &Meta) -> Hit {
    Hit {
        title: meta.name.clone(),
        original: None,
        year: year_of(meta.release_info.as_deref()),
    }
}

fn candidate(kind: &str, meta: &Meta, confidence: u8) -> Candidate {
    let mut detail = Map::new();
    if let Some(about) = meta.description.as_deref().filter(|d| !d.is_empty()) {
        detail.set("summary", about);
    }
    Candidate {
        key: format!("{kind}/{}", meta.id),
        title: meta.name.clone(),
        year: year_of(meta.release_info.as_deref()),
        confidence,
        detail,
        artwork: art(names::art::POSTER, &meta.id, meta.poster.as_ref())
            .into_iter()
            .collect(),
    }
}

/// An item's place on an axis, or its nearest container's: an episode's season may be its season's.
fn index(item: &ItemRef, axis: &str) -> Option<u32> {
    let of = |map: &Map| {
        let value = map.get(axis)?;
        <&str>::try_from(value)
            .ok()
            .and_then(|t| t.split('.').next()?.parse().ok())
            .or_else(|| i64::try_from(value).ok().and_then(|n| n.try_into().ok()))
    };
    of(&item.indexes).or_else(|| item.parents.iter().find_map(|p| of(&p.indexes)))
}

fn time(date: Option<&str>, reason: &str) -> Option<TimeValue> {
    // The hour is the catalog's filler: the day is what it knows.
    let span = dates::parse(date?.get(..10)?)?;
    Some(TimeValue {
        start: span.start,
        end: Some(span.end),
        reason: reason.to_string(),
        precision: span.precision.to_string(),
        tz: None,
        source: names::source::of(names::source::METADATA, ID),
    })
}

/// What it says of a film or a series, as a record.
fn title_record(meta: &Meta, reason: &str) -> Record {
    let mut record = Record::default();
    let fields = &mut record.fields;
    if !meta.name.is_empty() {
        fields.set(id::TITLE, meta.name.as_str());
    }
    if let Some(about) = meta.description.as_deref().filter(|d| !d.is_empty()) {
        fields.set(id::SUMMARY, about);
    }
    if let Some(year) = hit(meta).year {
        fields.set(id::YEAR, i64::from(year));
    }
    // A float converts into a value fallibly (NaN has no spelling).
    if let Some(rating) = meta
        .imdb_rating
        .as_deref()
        .and_then(|r| r.parse::<f64>().ok())
        .filter(|r| (0.1..=10.0).contains(r))
        .and_then(|r| Value::try_from(r).ok())
    {
        fields.set(facet::RATING, rating);
    }
    let mut genres = List::new();
    for genre in &meta.genres {
        genres.push(genre.as_str());
    }
    if !genres.is_empty() {
        fields.set(id::GENRE, genres);
    }
    record.ids.set("imdb", meta.id.as_str());
    if let Some(tmdb) = meta.moviedb_id.filter(|n| *n > 0) {
        record.ids.set("tmdb", tmdb.to_string());
    }
    for (role, people) in [
        ("actor", &meta.cast),
        ("director", &meta.director),
        ("writer", &meta.writer),
    ] {
        record.people.extend(people.iter().map(|name| Person {
            name: name.clone(),
            role: role.to_string(),
            character: None,
            ids: Map::new(),
        }));
    }
    record.times.extend(time(meta.released.as_deref(), reason));
    record.artwork.extend(
        [
            art(names::art::POSTER, &meta.id, meta.poster.as_ref()),
            art(names::art::BACKDROP, &meta.id, meta.background.as_ref()),
            art(names::art::LOGO, &meta.id, meta.logo.as_ref()),
        ]
        .into_iter()
        .flatten(),
    );
    record
}

/// What it says of an episode of the series `series`, as a record. The series' ids are not the episode's.
fn episode_record(series: &str, season: u32, number: u32, episode: &Episode) -> Record {
    let mut record = Record::default();
    if !episode.name.is_empty() {
        record.fields.set(id::TITLE, episode.name.as_str());
    }
    if let Some(about) = episode.overview.as_deref().filter(|d| !d.is_empty()) {
        record.fields.set(id::SUMMARY, about);
    }
    if let Some(year) = year_of(episode.released.as_deref()) {
        record.fields.set(id::YEAR, i64::from(year));
    }
    record
        .times
        .extend(time(episode.released.as_deref(), names::time_reason::AIRED));
    record.artwork.extend(art(
        names::art::STILL,
        &format!("{series}/{season}/{number}"),
        episode.thumbnail.as_ref(),
    ));
    record
}

/// The episode of `series` with these numbers.
fn episode_of(series: &Meta, season: u32, number: u32) -> Option<&Episode> {
    series
        .videos
        .iter()
        .find(|e| e.season == Some(season) && e.episode == Some(number))
}

impl Cinemeta {
    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ProviderError> {
        let answer = self.inner.api.get(path, MAX_ANSWER)?;
        serde_json::from_slice(&answer.body).map_err(|e| error::internal(&format!("{path}: {e}")))
    }

    fn meta(&self, kind: &str, title: &str) -> Result<Meta, ProviderError> {
        let meta = self
            .get::<Answer>(&format!("/meta/{kind}/{title}.json"))?
            .meta;
        if meta.id != title {
            return Err(error::not_found(&format!("{kind} {title}")));
        }
        Ok(meta)
    }

    /// The series `title` with its episodes, asked once for many of them.
    fn series(&self, title: &str) -> Result<Arc<Meta>, ProviderError> {
        let kept = || {
            self.inner
                .series
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        {
            let mut kept = kept();
            kept.retain(|(at, _)| at.elapsed() < KEPT_FOR);
            if let Some((_, meta)) = kept.iter().find(|(_, m)| m.id == title) {
                return Ok(Arc::clone(meta));
            }
        }
        let meta = Arc::new(self.meta(kind::SERIES, title)?);
        let mut kept = kept();
        if kept.len() >= KEPT {
            kept.pop_front();
        }
        kept.push_back((Instant::now(), Arc::clone(&meta)));
        Ok(meta)
    }
}

impl Metadata for Cinemeta {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: ID.to_string(),
            title: "Cinemeta".to_string(),
            content_types: vec![CONTENT_TYPE.to_string()],
            location: names::location::ONLINE.to_string(),
            facets: [id::TITLE, id::YEAR, id::GENRE, id::SUMMARY, facet::RATING]
                .map(str::to_string)
                .to_vec(),
            writes: false,
            artwork: true,
            // A film's or a series' name goes to it.
            sends_content: true,
            reader_version: Some(3),
            pace: Some(Pace {
                per_second: self.inner.config.per_second.max(1),
                at_once: self.inner.config.at_once.max(1),
            }),
            notices: vec![Notice {
                level: names::level::INFO.to_string(),
                subject: Some(ID.to_string()),
                text: NOTICE.to_string(),
            }],
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = at;
        match item.item_kind.as_deref() {
            Some(kind @ (kind::MOVIE | kind::SERIES)) => {
                if let Some(title) = imdb(&item.ids) {
                    match self.meta(kind, &title) {
                        Ok(meta) => return Ok(vec![candidate(kind, &meta, 100)]),
                        // An id it does not know may still be a name it does.
                        Err(e) if error::is_not_found(&e) => {}
                        Err(e) => return Err(e),
                    }
                }
                let Some(name) = item.title.as_deref().filter(|t| !t.trim().is_empty()) else {
                    return Ok(Vec::new());
                };
                let found: Search = self.get(&format!(
                    "/catalog/{kind}/top/search={}.json",
                    web::query_value(name.trim())
                ))?;
                let mut metas = found.metas;
                metas.retain(|m| is_title(&m.id));
                let hits: Vec<Hit> = metas.iter().map(hit).collect();
                let mut sure = score::confidences(name, item.year, &hits);
                // It lists the best known first.
                score::first_of_equals(name, item.year, &hits, &mut sure);
                // It finds a film by names it does not answer.
                score::known_otherwise(name, item.year, &hits, &mut sure);
                Ok(metas
                    .iter()
                    .zip(sure)
                    .filter(|(_, confidence)| *confidence > 0)
                    .map(|(meta, confidence)| candidate(kind, meta, confidence))
                    .collect())
            }
            // An episode follows its series' match: none yet, nothing to say.
            Some(kind::EPISODE) => {
                let series = item
                    .parents
                    .iter()
                    .find(|p| p.item_kind == kind::SERIES)
                    .and_then(|p| imdb(&p.ids));
                let (Some(series), Some(season), Some(number)) = (
                    series,
                    index(&item, names::axis::SEASON),
                    index(&item, names::axis::EPISODE),
                ) else {
                    return Ok(Vec::new());
                };
                let meta = match self.series(&series) {
                    Ok(meta) => meta,
                    Err(e) if error::is_not_found(&e) => return Ok(Vec::new()),
                    Err(e) => return Err(e),
                };
                Ok(episode_of(&meta, season, number)
                    .map(|episode| Candidate {
                        key: format!("{}/{series}/{season}/{number}", kind::SERIES),
                        title: episode.name.clone(),
                        year: year_of(episode.released.as_deref()),
                        confidence: 100,
                        ..Candidate::default()
                    })
                    .into_iter()
                    .collect())
            }
            // It says nothing of a season on its own.
            _ => Ok(Vec::new()),
        }
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, at);
        match Key::of(key).ok_or_else(|| error::bad_value("not a Cinemeta key"))? {
            Key::Film(title) => Ok(title_record(
                &self.meta(kind::MOVIE, title)?,
                names::time_reason::RELEASED,
            )),
            Key::Series(title) => Ok(title_record(
                &*self.series(title)?,
                names::time_reason::AIRED,
            )),
            Key::Episode(title, season, number) => {
                let series = self.series(title)?;
                let episode = episode_of(&series, season, number)
                    .ok_or_else(|| error::not_found(&format!("{title} {season}/{number}")))?;
                Ok(episode_record(title, season, number, episode))
            }
        }
    }

    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = (item, at);
        // Only a picture of its own, by a key it wrote: never an address another provider named.
        let refused = || error::bad_value("not a picture of Cinemeta");
        let (role, of) = art.key.split_once('/').ok_or_else(refused)?;
        let edge = art.edge.filter(|e| *e > 0).unwrap_or(u32::MAX);
        let (client, path) = if role == names::art::STILL {
            let key = format!("series/{of}");
            let Some(Key::Episode(title, season, number)) = Key::of(&key) else {
                return Err(refused());
            };
            let width = if edge <= 300 { "w300" } else { "w780" };
            (
                &self.inner.stills,
                format!("/{title}/{season}/{number}/{width}.jpg"),
            )
        } else {
            if !is_title(of) {
                return Err(refused());
            }
            let sized = |folder: &str, sizes: &[(u32, &str)], largest: &str| {
                let size = sizes
                    .iter()
                    .find(|(longest, _)| *longest >= edge)
                    .map_or(largest, |(_, size)| *size);
                format!("/{folder}/{size}/{of}/img")
            };
            let path = match role {
                names::art::POSTER => sized(
                    "poster",
                    &[(450, "small"), (POSTER_MEDIUM, "medium")],
                    "big",
                ),
                names::art::BACKDROP => sized("background", &[(480, "small")], "medium"),
                names::art::LOGO => sized("logo", &[], "medium"),
                _ => return Err(refused()),
            };
            (&self.inner.images, path)
        };
        let answer = client.get(&path, MAX_ANSWER)?;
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

/// The longer edge of its medium poster.
const POSTER_MEDIUM: u32 = 750;

#[cfg(test)]
mod tests {
    use super::{Key, is_title, year_of};

    #[test]
    fn only_its_own_keys() {
        assert_eq!(Key::of("movie/tt0133093"), Some(Key::Film("tt0133093")));
        assert_eq!(
            Key::of("series/tt0436992/1/2"),
            Some(Key::Episode("tt0436992", 1, 2))
        );
        for key in [
            "movie/603",
            "movie/tt",
            "movie/tt1/../x",
            "series/tt1/x/2",
            "series/tt1/1",
            "tt0133093",
            "",
        ] {
            assert_eq!(Key::of(key), None, "{key}");
        }
        assert!(!is_title("tt12345678901234"));
    }

    #[test]
    fn a_series_year_is_its_first() {
        assert_eq!(year_of(Some("2005-2022")), Some(2005));
        assert_eq!(year_of(Some("2005\u{2013}")), Some(2005));
        assert_eq!(year_of(Some("n/a")), None);
        assert_eq!(year_of(None), None);
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
