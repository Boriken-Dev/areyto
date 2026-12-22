//! TMDB as a source of films and series, by name and year.
//!
//! [`Tmdb`] is a metadata provider at location `online`: it sends a film's or a series' name and year to TMDB, so it
//! says `sends_content`, and it is off until a key file is set. A film or a series is found by an id its metadata
//! already gives (`tmdb`, then `imdb`), else by a search scored as [`score`] says; a season and an episode by their
//! series' match and their numbers. Its pictures are references, fetched at the size asked when shown. TMDB's terms
//! ask for a notice wherever what it says is shown: [`NOTICE`], in its description's `notices`.

#![forbid(unsafe_code)]

extern crate alloc;

pub mod dto;
pub mod score;

use alloc::sync::Arc;
use std::path::Path;

use areyto_api::facets::id;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Pace};
use areyto_api::models::{ArtRef, Image, ItemRef, Notice, Person, Record};
use areyto_api::time::TimeValue;
use areyto_api::{Metadata, SourceAccess, error, names};
use areyto_kit::dates;
use areyto_kit::web::{self, Client, Failure, Trust};

use dto::{Details, FindAnswer, Found, Search};
use score::Hit;

/// This provider's id.
pub const ID: &str = "tmdb";

/// The content type it covers.
pub const CONTENT_TYPE: &str = "video";

/// What TMDB's terms ask to be shown wherever what it says is shown.
pub const NOTICE: &str = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

/// The largest answer read: a search, details, a picture.
pub const MAX_ANSWER: u64 = 32 * 1024 * 1024;

/// How many of the cast a record names.
pub const CAST: usize = 20;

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
    /// The title in the original language.
    pub const ORIGINAL_TITLE: &str = "original_title";
    /// A line of promotion.
    pub const TAGLINE: &str = "tagline";
    /// The age rating, as written.
    pub const AGE_RATING: &str = "age_rating";
    /// The studios, or a series' networks.
    pub const STUDIO: &str = "studio";
    /// What its audience rated it, 0 to 10.
    pub const RATING: &str = "rating";
}

/// The widths TMDB serves of each kind of picture, smallest first; past the last, the original.
const SIZES: &[(&str, &[u32])] = &[
    (names::art::POSTER, &[92, 154, 185, 342, 500, 780]),
    (names::art::BACKDROP, &[300, 780, 1280]),
    (names::art::STILL, &[92, 185, 300]),
];

/// How TMDB is reached.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct TmdbConfig {
    /// A file holding the API Read Access Token (themoviedb.org, account settings, API), readable by its owner alone.
    /// Empty: off.
    #[map(default)]
    pub key_file: String,
    /// Its API's address.
    #[map(default = String::from("https://api.themoviedb.org"))]
    pub address: String,
    /// Its pictures' address.
    #[map(default = String::from("https://image.tmdb.org"))]
    pub images: String,
    /// A PEM file of the authorities its certificates are checked against, in place of the system's.
    #[map(default)]
    pub ca_file: String,
    /// The SHA-256 fingerprint of the one certificate to accept: for a proxy of its own in front of it.
    #[map(default)]
    pub fingerprint: String,
    /// The language of titles and summaries: `en-US`, `es-ES`.
    #[map(default = String::from("en-US"))]
    pub language: String,
    /// The country whose age ratings are kept.
    #[map(default = String::from("US"))]
    pub country: String,
    /// Calls a second, at most; a call is up to three requests, and TMDB allows about forty a second.
    #[map(default = 8)]
    pub per_second: u32,
    /// Calls at once, at most.
    #[map(default = 2)]
    pub at_once: u32,
}

impl Default for TmdbConfig {
    fn default() -> TmdbConfig {
        TmdbConfig {
            key_file: String::new(),
            address: "https://api.themoviedb.org".to_string(),
            images: "https://image.tmdb.org".to_string(),
            ca_file: String::new(),
            fingerprint: String::new(),
            language: "en-US".to_string(),
            country: "US".to_string(),
            per_second: 8,
            at_once: 2,
        }
    }
}

/// TMDB.
#[derive(Debug, Clone, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "areyto_metadata_tmdb", name = "TMDB", config = TmdbConfig)]
pub struct Tmdb {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    api: Client,
    images: Client,
    config: TmdbConfig,
}

impl TryFrom<TmdbConfig> for Tmdb {
    type Error = ProviderError;

    fn try_from(config: TmdbConfig) -> Result<Tmdb, ProviderError> {
        if config.key_file.trim().is_empty() {
            return Err(error::refused(
                "off: set `key_file` to a file holding TMDB's API Read Access Token",
            ));
        }
        let key = web::read_private(Path::new(config.key_file.trim()))
            .map_err(|e| error::refused(&e.to_string()))?;
        Tmdb::new(config, &key)
    }
}

fn from_failure(e: Failure) -> ProviderError {
    match e {
        Failure::Wait(seconds, text) => error::busy_for(seconds, &text),
        Failure::NotFound(text) => error::not_found(&text),
        Failure::Other(text) => error::internal(&text),
    }
}

/// The year a date `YYYY-MM-DD` names.
fn year_of(date: Option<&str>) -> Option<i32> {
    date?.get(..4)?.parse().ok()
}

/// A picture's path as TMDB writes it: `/abc123.jpg`.
fn plain_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix('/') else {
        return false;
    };
    let (stem, ext) = name.rsplit_once('.').unwrap_or_default();
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && matches!(ext, "jpg" | "png" | "svg")
}

impl Tmdb {
    /// A provider of TMDB as `config` says, with the read access token `key`.
    ///
    /// # Errors
    ///
    /// `refused` when the key is not a read access token, or an address, the CA file or the fingerprint is not usable.
    pub fn new(config: TmdbConfig, key: &str) -> Result<Tmdb, ProviderError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(error::refused("the key file is empty"));
        }
        // The short API key would go in each address, where an error could show it; the token goes in a header.
        if key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error::refused(
                "this is TMDB's short API key: give the API Read Access Token from the same page instead",
            ));
        }
        let trust = Trust::of(&config.ca_file, &config.fingerprint)
            .map_err(|e| error::refused(&e.to_string()))?;
        let api = Client::new(
            &config.address,
            &trust,
            vec![
                ("Authorization".to_string(), format!("Bearer {key}")),
                ("Accept".to_string(), "application/json".to_string()),
            ],
        )
        .map_err(|e| error::refused(&e.to_string()))?;
        // The pictures' server is asked with no key.
        let images = Client::new(&config.images, &trust, Vec::new())
            .map_err(|e| error::refused(&e.to_string()))?;
        Ok(Tmdb {
            inner: Arc::new(Inner {
                api,
                images,
                config,
            }),
        })
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ProviderError> {
        let answer = self.inner.api.get(path, MAX_ANSWER).map_err(from_failure)?;
        let shown = path.split_once('?').map_or(path, |(p, _)| p);
        serde_json::from_slice(&answer.body).map_err(|e| error::internal(&format!("{shown}: {e}")))
    }

    fn language(&self) -> String {
        web::query_value(&self.inner.config.language)
    }

    /// Hits of a search of `kind` (`movie` or `tv`) for `name`, in `year` when given.
    fn search(
        &self,
        kind: &str,
        name: &str,
        year: Option<i32>,
    ) -> Result<Vec<Found>, ProviderError> {
        let mut path = format!(
            "/3/search/{kind}?query={}&include_adult=false&language={}&page=1",
            web::query_value(name),
            self.language()
        );
        if let Some(year) = year {
            let field = if kind == "tv" {
                "first_air_date_year"
            } else {
                "primary_release_year"
            };
            path.push_str(&format!("&{field}={year}"));
        }
        Ok(self.get::<Search>(&path)?.results)
    }

    /// The candidates of a film or a series named `name` of `year`: searched in its year and, when no hit is sure
    /// enough, in any year (a date one year apart is often filed in the next), each scored.
    fn by_name(
        &self,
        kind: &str,
        name: &str,
        year: Option<i32>,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let mut hits = self.search(kind, name, year)?;
        let sure = |hits: &[Found]| {
            score::confidences(name, year, &hits.iter().map(hit).collect::<Vec<_>>())
                .into_iter()
                .any(|c| c >= 80)
        };
        if year.is_some() && !sure(&hits) {
            for more in self.search(kind, name, None)? {
                if !hits.iter().any(|h| h.id == more.id) {
                    hits.push(more);
                }
            }
        }
        let scores = score::confidences(name, year, &hits.iter().map(hit).collect::<Vec<_>>());
        Ok(hits
            .iter()
            .zip(scores)
            .map(|(found, confidence)| candidate(kind, found, confidence))
            .collect())
    }

    /// The candidate an id its metadata gives names: TMDB's own, then IMDb's through `/find`.
    fn by_id(&self, kind: &str, item: &ItemRef) -> Result<Option<Candidate>, ProviderError> {
        if let Some(id) = item
            .ids
            .get("tmdb")
            .and_then(text)
            .and_then(|t| t.parse::<u64>().ok())
        {
            let path = format!("/3/{kind}/{id}?language={}", self.language());
            let found: Found = self.get(&path)?;
            return Ok(Some(candidate(kind, &found, 100)));
        }
        if let Some(imdb) = item
            .ids
            .get("imdb")
            .and_then(text)
            .filter(|t| t.starts_with("tt"))
        {
            let path = format!(
                "/3/find/{}?external_source=imdb_id&language={}",
                web::query_value(&imdb),
                self.language()
            );
            let answer: FindAnswer = self.get(&path)?;
            let results = if kind == "tv" {
                answer.tv_results
            } else {
                answer.movie_results
            };
            if let [only] = results.as_slice() {
                return Ok(Some(candidate(kind, only, 100)));
            }
        }
        Ok(None)
    }
}

fn text(value: &Value) -> Option<String> {
    <&str>::try_from(value)
        .ok()
        .map(str::to_string)
        .or_else(|| i64::try_from(value).ok().map(|n| n.to_string()))
}

fn hit(found: &Found) -> Hit {
    Hit {
        title: found
            .title
            .clone()
            .or_else(|| found.name.clone())
            .unwrap_or_default(),
        original: found
            .original_title
            .clone()
            .or_else(|| found.original_name.clone()),
        year: year_of(
            found
                .release_date
                .as_deref()
                .or(found.first_air_date.as_deref()),
        ),
    }
}

fn candidate(kind: &str, found: &Found, confidence: u8) -> Candidate {
    let hit = hit(found);
    let mut detail = Map::new();
    if let Some(original) = hit.original.as_ref().filter(|o| **o != hit.title) {
        detail.set("original_title", original.as_str());
    }
    if let Some(overview) = found.overview.as_deref().filter(|o| !o.is_empty()) {
        detail.set("summary", overview);
    }
    Candidate {
        key: format!("{kind}/{}", found.id),
        title: hit.title,
        year: hit.year,
        confidence,
        detail,
        artwork: art(names::art::POSTER, found.poster_path.as_deref())
            .into_iter()
            .collect(),
    }
}

fn art(role: &str, path: Option<&str>) -> Option<ArtRef> {
    let path = path.filter(|p| plain_path(p))?;
    Some(ArtRef {
        kind: role.to_string(),
        key: format!("{role}{path}"),
        ..ArtRef::default()
    })
}

/// The ids of the series `item` is in, as its series' metadata gives them, and its season and episode numbers.
fn series_of(item: &ItemRef) -> Option<u64> {
    item.parents
        .iter()
        .find(|p| p.item_kind == kind::SERIES)
        .and_then(|p| p.ids.get("tmdb"))
        .and_then(text)
        .and_then(|t| t.parse().ok())
}

fn index(map: &Map, axis: &str) -> Option<u32> {
    map.get(axis)
        .and_then(text)
        .and_then(|t| t.split('.').next().and_then(|n| n.parse().ok()))
}

/// The season an item is in: its own index, else its season's.
fn season_of(item: &ItemRef) -> Option<u32> {
    index(&item.indexes, names::axis::SEASON).or_else(|| {
        item.parents
            .iter()
            .find(|p| p.item_kind == kind::SEASON)
            .and_then(|p| index(&p.indexes, names::axis::SEASON))
    })
}

impl Tmdb {
    fn record(&self, key: &str, details: Details) -> Record {
        let mut record = Record::default();
        let fields = &mut record.fields;
        let title = details
            .title
            .clone()
            .or(details.name.clone())
            .filter(|t| !t.is_empty());
        if let Some(title) = &title {
            fields.set(id::TITLE, title.as_str());
        }
        if let Some(original) = details
            .original_title
            .as_deref()
            .or(details.original_name.as_deref())
            .filter(|o| !o.is_empty() && Some(*o) != title.as_deref())
        {
            fields.set(facet::ORIGINAL_TITLE, original);
        }
        if let Some(overview) = details.overview.as_deref().filter(|o| !o.is_empty()) {
            fields.set(id::SUMMARY, overview);
        }
        if let Some(tagline) = details.tagline.as_deref().filter(|o| !o.is_empty()) {
            fields.set(facet::TAGLINE, tagline);
        }
        let date = details
            .release_date
            .as_deref()
            .or(details.first_air_date.as_deref())
            .or(details.air_date.as_deref())
            .filter(|d| !d.is_empty());
        if let Some(year) = year_of(date) {
            fields.set(id::YEAR, i64::from(year));
        }
        // A float converts into a value fallibly (NaN has no spelling).
        if let Some(rating) = details
            .vote_average
            .filter(|r| *r > 0.0)
            .and_then(|r| Value::try_from((r * 10.0).round() / 10.0).ok())
        {
            fields.set(facet::RATING, rating);
        }
        let list = |names: &[dto::Named]| {
            let mut list = List::new();
            for n in names.iter().filter(|n| !n.name.is_empty()) {
                list.push(n.name.as_str());
            }
            list
        };
        let genres = list(&details.genres);
        if !genres.is_empty() {
            fields.set(id::GENRE, genres);
        }
        let studios = list(if details.networks.is_empty() {
            &details.production_companies
        } else {
            &details.networks
        });
        if !studios.is_empty() {
            fields.set(facet::STUDIO, studios);
        }
        let country = &self.inner.config.country;
        let certification = details
            .release_dates
            .as_ref()
            .and_then(|r| r.results.iter().find(|c| c.iso_3166_1 == *country))
            .and_then(|c| c.release_dates.iter().find(|r| !r.certification.is_empty()))
            .map(|r| r.certification.clone())
            .or_else(|| {
                details
                    .content_ratings
                    .as_ref()
                    .and_then(|r| r.results.iter().find(|c| c.iso_3166_1 == *country))
                    .map(|c| c.rating.clone())
            })
            .filter(|c| !c.is_empty());
        if let Some(certification) = certification {
            fields.set(facet::AGE_RATING, certification);
        }
        // A film's and a series' own id is `tmdb`; a season's or an episode's lives in the key, so it is never taken for
        // its series'.
        if !key.contains("/season/") {
            record.ids.set("tmdb", details.id.to_string());
        }
        let imdb = details
            .imdb_id
            .clone()
            .or_else(|| {
                details
                    .external_ids
                    .as_ref()
                    .and_then(|e| e.imdb_id.clone())
            })
            .filter(|i| !i.is_empty());
        if let Some(imdb) = imdb {
            record.ids.set("imdb", imdb);
        }
        if let Some(tvdb) = details.external_ids.as_ref().and_then(|e| e.tvdb_id) {
            record.ids.set("tvdb", tvdb.to_string());
        }
        let credits = details.credits.clone().unwrap_or_default();
        let mut cast: Vec<&dto::Cast> = credits
            .cast
            .iter()
            .chain(details.guest_stars.iter())
            .collect();
        cast.sort_by_key(|c| c.order.unwrap_or(u32::MAX));
        for c in cast.into_iter().take(CAST) {
            record.people.push(Person {
                name: c.name.clone(),
                role: "actor".to_string(),
                character: c.character.clone().filter(|ch| !ch.is_empty()),
                ids: Map::new(),
            });
        }
        for c in credits.crew.iter().chain(details.crew.iter()) {
            let role = match c.job.as_deref() {
                Some("Director") => "director",
                Some("Screenplay" | "Writer" | "Teleplay") => "writer",
                _ => continue,
            };
            if !record
                .people
                .iter()
                .any(|p| p.name == c.name && p.role == role)
            {
                record.people.push(Person {
                    name: c.name.clone(),
                    role: role.to_string(),
                    character: None,
                    ids: Map::new(),
                });
            }
        }
        if let Some(span) = date.and_then(dates::parse) {
            let reason = if key.contains("/episode/") || key.starts_with("tv/") {
                names::time_reason::AIRED
            } else {
                names::time_reason::RELEASED
            };
            record.times.push(TimeValue {
                start: span.start,
                end: Some(span.end),
                reason: reason.to_string(),
                precision: span.precision.to_string(),
                tz: None,
                source: names::source::of(names::source::METADATA, ID),
            });
        }
        let still = key.contains("/episode/");
        record.artwork.extend(art(
            if still {
                names::art::STILL
            } else {
                names::art::POSTER
            },
            if still {
                details.still_path.as_deref()
            } else {
                details.poster_path.as_deref()
            },
        ));
        record
            .artwork
            .extend(art(names::art::BACKDROP, details.backdrop_path.as_deref()));
        record
    }
}

/// A candidate key, checked: `movie/<id>`, `tv/<id>`, `tv/<id>/season/<n>`, `tv/<id>/season/<n>/episode/<e>`.
fn checked_key(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('/').collect();
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ok = match parts.as_slice() {
        ["movie" | "tv", id] => number(id),
        ["tv", id, "season", n] => number(id) && number(n),
        ["tv", id, "season", n, "episode", e] => number(id) && number(n) && number(e),
        _ => false,
    };
    ok.then(|| key.to_string())
}

impl Metadata for Tmdb {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: ID.to_string(),
            title: "TMDB".to_string(),
            content_types: vec![CONTENT_TYPE.to_string()],
            location: names::location::ONLINE.to_string(),
            facets: [
                id::TITLE,
                id::YEAR,
                id::GENRE,
                id::SUMMARY,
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
            // A film's or a series' name and year go to TMDB.
            sends_content: true,
            reader_version: Some(1),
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
        let one = |key: String, title: String| {
            Ok(vec![Candidate {
                key,
                title,
                confidence: 100,
                ..Candidate::default()
            }])
        };
        match item.item_kind.as_deref() {
            Some(kind @ (kind::MOVIE | kind::SERIES)) => {
                let kind = if kind == kind::MOVIE { "movie" } else { "tv" };
                if let Some(found) = self.by_id(kind, &item)? {
                    return Ok(vec![found]);
                }
                let Some(name) = item.title.as_deref().filter(|t| !t.trim().is_empty()) else {
                    return Ok(Vec::new());
                };
                self.by_name(kind, name, item.year)
            }
            // A season and an episode follow their series' match: none yet, nothing to say.
            Some(kind::SEASON) => {
                match (series_of(&item), index(&item.indexes, names::axis::SEASON)) {
                    (Some(series), Some(n)) => one(
                        format!("tv/{series}/season/{n}"),
                        item.title.clone().unwrap_or_default(),
                    ),
                    _ => Ok(Vec::new()),
                }
            }
            Some(kind::EPISODE) => match (
                series_of(&item),
                season_of(&item),
                index(&item.indexes, names::axis::EPISODE),
            ) {
                (Some(series), Some(s), Some(e)) => one(
                    format!("tv/{series}/season/{s}/episode/{e}"),
                    item.title.clone().unwrap_or_default(),
                ),
                _ => Ok(Vec::new()),
            },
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
        let key = checked_key(key).ok_or_else(|| error::bad_value("not a TMDB key"))?;
        let appended = if key.starts_with("movie/") {
            "&append_to_response=credits,external_ids,release_dates"
        } else if key.contains("/season/") {
            if key.contains("/episode/") {
                "&append_to_response=credits"
            } else {
                ""
            }
        } else {
            "&append_to_response=credits,external_ids,content_ratings"
        };
        let details: Details =
            self.get(&format!("/3/{key}?language={}{appended}", self.language()))?;
        Ok(self.record(&key, details))
    }

    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = (item, at);
        // Only a picture of TMDB's, by a key it wrote: never an address another provider named.
        let (role, path) = SIZES
            .iter()
            .find_map(|(role, _)| art.key.strip_prefix(role).map(|p| (*role, p)))
            .filter(|(_, p)| plain_path(p))
            .ok_or_else(|| error::bad_value("not a picture of TMDB"))?;
        let widths = SIZES
            .iter()
            .find(|(r, _)| *r == role)
            .map_or(&[][..], |(_, w)| *w);
        let size = art
            .edge
            .and_then(|edge| widths.iter().find(|w| **w >= edge))
            .map_or_else(|| "original".to_string(), |w| format!("w{w}"));
        let answer = self
            .inner
            .images
            .get(&format!("/t/p/{size}{path}"), MAX_ANSWER)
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
    use super::{checked_key, plain_path};

    #[test]
    fn only_its_own_keys_and_paths() {
        assert!(checked_key("movie/603").is_some());
        assert!(checked_key("tv/1399/season/1/episode/2").is_some());
        assert!(checked_key("tv/1399/season/x").is_none());
        assert!(checked_key("../movie/603").is_none());
        assert!(plain_path("/abc_D-1.jpg"));
        assert!(!plain_path("/../etc.jpg"));
        assert!(!plain_path("https://elsewhere/a.jpg"));
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
