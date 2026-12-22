//! TMDB's answers, as its API reference documents them (v3): only the fields read here; any other is ignored.

use serde::Deserialize;

/// A page of a search: `{"results": [...]}`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    /// The hits, in TMDB's order.
    pub results: Vec<Found>,
}

/// A hit of a search, a film's or a series' (each names its title and date its own way).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Found {
    /// Its id.
    pub id: u64,
    /// A film's title.
    pub title: Option<String>,
    /// A series' title.
    pub name: Option<String>,
    /// A film's original title.
    pub original_title: Option<String>,
    /// A series' original title.
    pub original_name: Option<String>,
    /// A film's release date, `YYYY-MM-DD`.
    pub release_date: Option<String>,
    /// A series' first air date.
    pub first_air_date: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// Its poster's path.
    pub poster_path: Option<String>,
}

/// What `/find/{id}` answers.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FindAnswer {
    /// Films with the id.
    pub movie_results: Vec<Found>,
    /// Series with the id.
    pub tv_results: Vec<Found>,
}

/// A name: a genre, a company, a network.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Named {
    /// The name.
    pub name: String,
}

/// One of the cast.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cast {
    /// Their name.
    pub name: String,
    /// The character.
    pub character: Option<String>,
    /// Their place in the billing.
    pub order: Option<u32>,
}

/// One of the crew.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Crew {
    /// Their name.
    pub name: String,
    /// What they did: `Director`, `Screenplay`, `Writer`.
    pub job: Option<String>,
}

/// The cast and crew.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Credits {
    /// The cast, in billing order.
    pub cast: Vec<Cast>,
    /// The crew.
    pub crew: Vec<Crew>,
}

/// Ids in other catalogs.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ExternalIds {
    /// IMDb's.
    pub imdb_id: Option<String>,
    /// TheTVDB's.
    pub tvdb_id: Option<u64>,
}

/// A country's release dates and certifications of a film.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ReleaseDates {
    /// By country.
    pub results: Vec<CountryReleases>,
}

/// One country's.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CountryReleases {
    /// The country, ISO 3166-1.
    pub iso_3166_1: String,
    /// Its releases.
    pub release_dates: Vec<Release>,
}

/// One release.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Release {
    /// Its certification there: `PG-13`.
    pub certification: String,
}

/// A series' age ratings, by country.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ContentRatings {
    /// By country.
    pub results: Vec<ContentRating>,
}

/// One country's age rating of a series.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ContentRating {
    /// The country.
    pub iso_3166_1: String,
    /// The rating: `TV-MA`.
    pub rating: String,
}

/// A film's, a series', a season's or an episode's details: each answer names its title and date its own way.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Details {
    /// Its id.
    pub id: u64,
    /// A film's title.
    pub title: Option<String>,
    /// A series', a season's or an episode's title.
    pub name: Option<String>,
    /// A film's original title.
    pub original_title: Option<String>,
    /// A series' original title.
    pub original_name: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// A line of promotion.
    pub tagline: Option<String>,
    /// A film's release date.
    pub release_date: Option<String>,
    /// A series' first air date.
    pub first_air_date: Option<String>,
    /// A season's or an episode's air date.
    pub air_date: Option<String>,
    /// Its genres.
    pub genres: Vec<Named>,
    /// A film's companies.
    pub production_companies: Vec<Named>,
    /// A series' networks.
    pub networks: Vec<Named>,
    /// What its audience rated it, 0 to 10.
    pub vote_average: Option<f64>,
    /// IMDb's id of a film.
    pub imdb_id: Option<String>,
    /// Its poster's path.
    pub poster_path: Option<String>,
    /// Its backdrop's path.
    pub backdrop_path: Option<String>,
    /// An episode's still's path.
    pub still_path: Option<String>,
    /// The cast and crew, appended.
    pub credits: Option<Credits>,
    /// An episode's guest stars.
    pub guest_stars: Vec<Cast>,
    /// An episode's crew.
    pub crew: Vec<Crew>,
    /// Ids in other catalogs, appended.
    pub external_ids: Option<ExternalIds>,
    /// A film's releases, appended.
    pub release_dates: Option<ReleaseDates>,
    /// A series' age ratings, appended.
    pub content_ratings: Option<ContentRatings>,
}
