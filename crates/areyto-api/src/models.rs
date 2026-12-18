//! Values several kinds share: a reference to an item, an image, an icon, a metadata record, a notice.

use guatiao::{Bytes, FromValue, Map, Schema, ToValue, Value};

use crate::place::PlaceValue;
use crate::shape::{Position, Shape};
use crate::time::TimeValue;

/// An item, as an extension is told about it.
///
/// `id` is the catalog's; `source` and `key` say where its bytes are, for an extension that reads them through what
/// the core lends. A container (a series, a volume) has an `id` and no `key`.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ItemRef {
    /// The catalog's id for the item.
    pub id: String,
    /// The source instance its bytes are in.
    pub source: Option<String>,
    /// Its key in that source.
    pub key: Option<String>,
    /// Its content type's id.
    pub content_type: Option<String>,
    /// Its item kind's id.
    pub item_kind: Option<String>,
}

impl ItemRef {
    /// A reference to the entry `key` of the only source, with the key as its id: what a test of an extension
    /// needs.
    pub fn for_key(key: &str) -> ItemRef {
        ItemRef {
            id: key.to_string(),
            key: Some(key.to_string()),
            ..ItemRef::default()
        }
    }
}

/// The set a group of items forms before the catalog has made a container of it: a series named in file names, a
/// capture session's ring files. The first item with a key makes the container; the rest join it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct GroupKey {
    /// The container's item kind: `comic_series`, `season`.
    pub kind: String,
    /// What makes two items members of one group, in the content type's own terms: a series' normalised name.
    pub key: String,
    /// The container's title.
    pub title: String,
    /// The group's own place in its parent, as decimal text (`"2"` for season 2).
    pub index: Option<String>,
}

/// An image: a thumbnail, a tile, a cover, a rendered page.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Image {
    /// Its format: `image/jpeg`, `image/png`, `application/vnd.mapbox-vector-tile`.
    pub mime: String,
    /// Its bytes.
    pub bytes: Bytes,
}

/// Where an item's icon comes from. Exactly one field is set; none set draws the generic icon.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct IconRef {
    /// A named symbol the app draws: `film`, `book`, `network`. An unknown name draws the generic icon.
    pub symbol: Option<String>,
    /// A picture of the item's own: a poster, a cover.
    pub art: Option<ArtRef>,
    /// An SVG drawn as it is, after sanitising.
    pub svg: Option<String>,
}

impl IconRef {
    /// The named symbol `name`.
    pub fn symbol(name: &str) -> IconRef {
        IconRef {
            symbol: Some(name.to_string()),
            ..IconRef::default()
        }
    }
}

/// A picture that belongs to an item, which the metadata provider that named it can fetch.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct ArtRef {
    /// What it is: [`names::art`](crate::names::art).
    pub kind: String,
    /// The provider's own key for it: a sidecar's name, an embedded picture's index, an online id.
    pub key: String,
    /// Where it can be fetched directly, when it has an address.
    pub url: Option<String>,
    /// The metadata provider that can fetch it, when not the one asked.
    pub provider: Option<String>,
}

/// Something worth telling a person about an item, a scan or a provider, kept as data.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Notice {
    /// [`names::level`](crate::names::level).
    pub level: String,
    /// What it is about: an item kind's id, a facet id, a key.
    pub subject: Option<String>,
    /// What to say, in plain words.
    pub text: String,
}

impl Notice {
    /// A warning about `subject`.
    pub fn warning(subject: &str, text: impl Into<String>) -> Notice {
        Notice {
            level: crate::names::level::WARNING.to_string(),
            subject: Some(subject.to_string()),
            text: text.into(),
        }
    }
}

/// A person a record names.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Person {
    /// Their name as shown.
    pub name: String,
    /// What they did: a facet id (`director`, `writer`, `penciller`, `cast`).
    #[map(default)]
    pub role: String,
    /// The character they played, for cast.
    pub character: Option<String>,
    /// Their ids in other catalogs, keyed by catalog.
    #[map(default)]
    pub ids: Map,
}

/// What metadata says about an item: what a metadata provider reads and writes, and what a remote catalog sends
/// with an item.
///
/// A field's key is a facet id, so what metadata says and what an enricher says are stored alike.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Record {
    /// Values keyed by facet id: `title`, `year`, `genre`, `series`.
    #[map(default)]
    pub fields: Map,
    /// The item's ids in other catalogs, keyed by catalog: `imdb`, `tmdb`, `isbn`, `comicvine`.
    #[map(default)]
    pub ids: Map,
    /// The people it names.
    #[map(default)]
    pub people: Vec<Person>,
    /// Where it sits in its sets.
    #[map(default)]
    pub positions: Vec<Position>,
    /// Its times.
    #[map(default)]
    pub times: Vec<TimeValue>,
    /// Its places.
    #[map(default)]
    pub places: Vec<PlaceValue>,
    /// Its parts: a cue sheet's tracks, a catalog's track list with times, chapters.
    #[map(default)]
    pub parts: Vec<crate::facets::Part>,
    /// Its pictures.
    #[map(default)]
    pub artwork: Vec<ArtRef>,
    /// Records of its parts: a series' episodes, an album's tracks.
    #[map(default)]
    pub children: Vec<Map>,
}

/// An item as `icon`, `fit` and an enricher's `record` see it: the `&Map` those slots take is this, as a value.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ItemRecord {
    /// The catalog's id for the item.
    pub id: String,
    /// Its content type's id.
    pub content_type: String,
    /// Its item kind's id.
    pub item_kind: String,
    /// Its format.
    pub format: Option<String>,
    /// Its shape.
    pub shape: Option<Shape>,
    /// Technical facts, keyed by facet id.
    #[map(default)]
    pub facts: Map,
    /// What metadata says about it, merged.
    #[map(default)]
    pub record: Record,
}

impl ItemRecord {
    /// This record as the map a slot takes.
    ///
    /// # Errors
    ///
    /// When a value cannot be written: a number outside what a value holds.
    pub fn to_map(&self) -> Result<Map, guatiao::ValueError> {
        let value = self.to_value()?;
        Map::try_from(value).map_err(|_| guatiao::ValueError::WrongKind)
    }

    /// The record a slot was handed.
    ///
    /// # Errors
    ///
    /// When the map is not an item record.
    pub fn from_map(map: &Map) -> Result<ItemRecord, guatiao::MapError> {
        ItemRecord::from_value(&Value::from(map.clone()))
    }
}
