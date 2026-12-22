//! The server's answers, as its API documents them (`BaseItemDto` in Jellyfin's OpenAPI, the same names in Emby's):
//! only the fields read here; any other is ignored.

use alloc::collections::BTreeMap;

use serde::Deserialize;

/// A page of the list: `{"Items": [...], "TotalRecordCount": n}`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Page {
    #[serde(rename = "Items")]
    pub items: Vec<Item>,
    #[serde(rename = "TotalRecordCount")]
    pub total: Option<u64>,
}

/// One item the server holds, as its list gives it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Item {
    /// Its id there.
    pub id: String,
    /// Its title.
    pub name: Option<String>,
    /// Its title in the original language.
    pub original_title: Option<String>,
    /// Its file or folder, as the server names it.
    pub path: Option<String>,
    /// What it is there: `Movie`, `Series`, `Season`, `Episode`, `MusicAlbum`, `Audio`.
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    /// Its ids in other catalogs: `Tmdb`, `Imdb`, `Tvdb`, `MusicBrainzAlbum`.
    pub provider_ids: BTreeMap<String, String>,
    /// Its pictures' tags by type: `Primary`, `Logo`, `Thumb`.
    pub image_tags: BTreeMap<String, String>,
    /// Its backgrounds' tags, in order.
    pub backdrop_image_tags: Vec<String>,
    /// An episode's series.
    pub series_id: Option<String>,
    /// An episode's series' title.
    pub series_name: Option<String>,
    /// An episode's season.
    pub season_id: Option<String>,
    /// A song's album.
    pub album_id: Option<String>,
    /// The folder or container it is in.
    pub parent_id: Option<String>,
    /// Its number: an episode's, a season's, a track's.
    pub index_number: Option<i64>,
    /// Its container's number: an episode's season.
    pub parent_index_number: Option<i64>,
    /// Its year.
    pub production_year: Option<i32>,
    /// When it was first shown or released.
    pub premiere_date: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// Its genres.
    pub genres: Vec<String>,
    /// Its studios.
    pub studios: Vec<Named>,
    /// The people it names.
    pub people: Vec<PersonDto>,
    /// What its audience rated it, 0 to 10.
    pub community_rating: Option<f64>,
    /// Its age rating.
    pub official_rating: Option<String>,
    /// Its lines of promotion.
    pub taglines: Vec<String>,
}

/// A name with an id: a studio.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Named {
    /// The name.
    pub name: String,
}

/// A person an item names.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct PersonDto {
    /// Their name.
    pub name: String,
    /// The character they played.
    pub role: Option<String>,
    /// What they did: `Actor`, `Director`, `Writer`, `GuestStar`.
    #[serde(rename = "Type")]
    pub kind: Option<String>,
}
