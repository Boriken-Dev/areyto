//! Cinemeta's answers, as it gives them: only the fields read here; any other is ignored.

use serde::{Deserialize, Deserializer};

/// A search's answer: `{"metas": [...]}`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    /// The hits, in its order.
    #[serde(deserialize_with = "or_default")]
    pub metas: Vec<Meta>,
}

/// One title's answer: `{"meta": {...}}`, empty for one it does not know.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// The title.
    #[serde(deserialize_with = "or_default")]
    pub meta: Meta,
}

/// A film or a series. A hit of a search has its id, name, years and pictures only.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// Its IMDb id: `tt0133093`.
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    /// Its title.
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    /// Its year, or a series' years: `1999`, `2005-2022`.
    #[serde(rename = "releaseInfo")]
    pub release_info: Option<String>,
    /// What it is about.
    pub description: Option<String>,
    /// When it was released or first shown.
    pub released: Option<String>,
    /// Its audience's rating, 0 to 10, as text.
    #[serde(rename = "imdbRating")]
    pub imdb_rating: Option<String>,
    /// Its genres.
    #[serde(deserialize_with = "names")]
    pub genres: Vec<String>,
    /// Who plays in it.
    #[serde(deserialize_with = "names")]
    pub cast: Vec<String>,
    /// Who directed it.
    #[serde(deserialize_with = "names")]
    pub director: Vec<String>,
    /// Who wrote it.
    #[serde(deserialize_with = "names")]
    pub writer: Vec<String>,
    /// Its id in TMDB.
    pub moviedb_id: Option<u64>,
    /// Its poster's address: only whether there is one is read.
    pub poster: Option<String>,
    /// Its background's address: only whether there is one is read.
    pub background: Option<String>,
    /// Its logo's address: only whether there is one is read.
    pub logo: Option<String>,
    /// A series' episodes.
    #[serde(deserialize_with = "or_default")]
    pub videos: Vec<Episode>,
}

/// An episode of a series.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Episode {
    /// Its title.
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    /// Its season; 0 for the specials.
    pub season: Option<u32>,
    /// Its number in its season.
    pub episode: Option<u32>,
    /// When it was first shown.
    pub released: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// Its still's address: only whether there is one is read.
    pub thumbnail: Option<String>,
}

/// A field that may be `null`.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    from: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

/// Names given as a list, as one text, or as `null`.
fn names<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        Many(Vec<Option<String>>),
        One(String),
    }
    let names = match Option::<Names>::deserialize(from)? {
        None => Vec::new(),
        Some(Names::One(name)) => vec![name],
        Some(Names::Many(names)) => names.into_iter().flatten().collect(),
    };
    Ok(names.into_iter().filter(|n| !n.trim().is_empty()).collect())
}
