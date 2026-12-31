//! Values several kinds share: a reference to an item, an image, an icon, a metadata record, a notice.

use guatiao::{Bytes, FromValue, Map, Schema, ToValue, Value};

use crate::facets::Selector;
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
    /// What the catalog calls it: the title its metadata gives, else the one its name gives. Set for a lookup.
    pub title: Option<String>,
    /// The year its metadata or its name gives. Set for a lookup.
    pub year: Option<i32>,
    /// Its ids in other catalogs that its metadata already gives (`imdb`, `tmdb`), keyed by catalog. Set for a
    /// lookup.
    #[map(default)]
    pub ids: Map,
    /// Its places in its sets, by axis (`season` to `"1"`, `episode` to `"2"`), each index as decimal text. Set for a
    /// lookup.
    #[map(default)]
    pub indexes: Map,
    /// The containers it is in, the nearest first: a season, then its series. Set for a lookup.
    #[map(default)]
    pub parents: Vec<Ancestor>,
    /// For a container, the entries of some of its members: what a provider that knows items by their files finds
    /// it by. Set for a lookup.
    #[map(default)]
    pub members: Vec<EntryRef>,
}

/// A container an item is in, as a lookup is told of it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Ancestor {
    /// The catalog's id for it.
    pub id: String,
    /// Its item kind's id: `season`, `series`, `album`.
    pub item_kind: String,
    /// What the catalog calls it.
    pub title: Option<String>,
    /// Its ids in other catalogs, as its metadata gives them.
    #[map(default)]
    pub ids: Map,
    /// Its own places in its sets, by axis: a season's number.
    #[map(default)]
    pub indexes: Map,
}

/// An entry of a source: where some bytes are.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct EntryRef {
    /// The source instance.
    pub source: String,
    /// The entry's key in it.
    pub key: String,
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
    /// The group this one sits in, when it has one: a season's series. Its container is made first, and this one's
    /// is its member.
    pub within: Option<Outer>,
}

/// The group a [`GroupKey`] sits in: the same fields, one level up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Outer {
    /// Its item kind: `series`.
    pub kind: String,
    /// What makes items members of it, in the content type's own terms.
    pub key: String,
    /// Its title.
    pub title: String,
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
    /// The longest edge wanted, in pixels, when the core asks for it at a size: a provider that can ask its service
    /// for a smaller picture does; `None` is the size it has.
    pub edge: Option<u32>,
    /// The slice of the item it is a picture of, as a chapter's selector says it; `None` for a picture of the item.
    pub slice: Option<Selector>,
    /// For a picture a person set: the time of the item it is drawn from, in milliseconds.
    pub from_ms: Option<u64>,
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
    /// Its parts, each an entry of the catalog: a cue sheet's tracks, a catalog's track list with times.
    #[map(default)]
    pub parts: Vec<crate::facets::Part>,
    /// Its pictures.
    #[map(default)]
    pub artwork: Vec<ArtRef>,
    /// Records of its parts: a series' episodes, an album's tracks.
    #[map(default)]
    pub children: Vec<Map>,
    /// Rows of the provider's own tables, each declared in its `MetadataInfo::records`.
    #[map(default)]
    pub own: Vec<OwnRows>,
}

/// The schema annotation that makes a field of a provider's own row a facet's value: `x-facet = "<facet id>"`.
///
/// Such a field is kept with the item's other facet values, where queries and counts find it, and not in the
/// provider's table: a field of text, a number or a bool, or a list of them, in a table of one row per item (no
/// [`RecordDecl::key`]).
pub const FACET_ANNOTATION: &str = "x-facet";

/// A table of a provider's own, declared in its `describe` (`ContentTypeInfo`, `MetadataInfo` and `EnricherInfo`
/// carry a list of them): rows it states about an item, which the catalog keeps as typed columns, keyed by the item
/// and the [`key`](RecordDecl::key) fields, beside the item.
///
/// The catalog judges a changed declaration by the columns it makes: the same columns open the table as it is;
/// columns that may be empty and indexes added are added; any other change makes the table again, and the provider's
/// rows are recomputed. Only a provider declaring a higher [`version`](RecordDecl::version) than the catalog holds
/// changes a table: one declaring a lower one writes into the table as it is, or reads it only when its columns no
/// longer fit.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct RecordDecl {
    /// Its name among the provider's records: `photo`, `container`. Letters, digits and `_`.
    pub name: String,
    /// What to show.
    #[map(default)]
    pub title: String,
    /// The schema of one row: an object of properties, as Guatiao's `Schema` writes it for a struct. A property
    /// annotated [`FACET_ANNOTATION`] is that facet's value. No property is named `item`, which keys every row.
    pub schema: Value,
    /// The fields of the row that, with the item, make its key; empty for one row per item.
    #[map(default)]
    pub key: Vec<String>,
    /// Sets of fields indexed together, each in order.
    #[map(default)]
    pub indexes: Vec<Vec<String>>,
    /// Its version, from 1: raised when the table should change in a catalog that other nodes share.
    #[map(default = 1)]
    pub version: u32,
}

impl Default for RecordDecl {
    fn default() -> RecordDecl {
        RecordDecl {
            name: String::new(),
            title: String::new(),
            schema: Value::default(),
            key: Vec::new(),
            indexes: Vec::new(),
            version: 1,
        }
    }
}

impl RecordDecl {
    /// The table `name` of rows of `T`, at version 1, one row per item.
    ///
    /// # Errors
    ///
    /// When `T`'s schema cannot be written.
    pub fn of<T: Schema>(name: &str) -> Result<RecordDecl, guatiao::ValueError> {
        Ok(RecordDecl {
            name: name.to_string(),
            schema: T::schema()?,
            ..RecordDecl::default()
        })
    }

    /// This declaration, shown as `title`.
    #[must_use]
    pub fn title(self, title: &str) -> RecordDecl {
        RecordDecl {
            title: title.to_string(),
            ..self
        }
    }

    /// This declaration, its rows keyed by the item and `fields`, in order.
    #[must_use]
    pub fn key(self, fields: &[&str]) -> RecordDecl {
        RecordDecl {
            key: fields.iter().map(|f| (*f).to_string()).collect(),
            ..self
        }
    }

    /// This declaration with `fields` indexed together, after the indexes it has.
    #[must_use]
    pub fn index(mut self, fields: &[&str]) -> RecordDecl {
        self.indexes
            .push(fields.iter().map(|f| (*f).to_string()).collect());
        self
    }

    /// This declaration at `version`.
    #[must_use]
    pub fn version(self, version: u32) -> RecordDecl {
        RecordDecl { version, ..self }
    }
}

/// Rows of one of a provider's own tables ([`RecordDecl`]) about one item: what `Probed`, a [`Record`] and an
/// `Enrichment` carry in `own`. Writing a layer replaces every row it held of the item.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct OwnRows {
    /// The table's [`RecordDecl::name`].
    pub record: String,
    /// The rows, each a map of the declared schema's fields.
    #[map(default)]
    pub rows: Vec<Value>,
}

impl OwnRows {
    /// `rows` of the table `record`.
    ///
    /// # Errors
    ///
    /// When a row cannot be written as a value.
    pub fn of<T: ToValue>(record: &str, rows: &[T]) -> Result<OwnRows, guatiao::ValueError> {
        Ok(OwnRows {
            record: record.to_string(),
            rows: rows
                .iter()
                .map(ToValue::to_value)
                .collect::<Result<_, _>>()?,
        })
    }

    /// The rows, read as `T`.
    ///
    /// # Errors
    ///
    /// When a row is not a `T`.
    pub fn read<T: FromValue>(&self) -> Result<Vec<T>, guatiao::MapError> {
        self.rows.iter().map(T::from_value).collect()
    }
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
    /// Technical facts, keyed by facet id: what its content type's probe read.
    #[map(default)]
    pub facts: Map,
    /// What metadata and people say about it, merged: each field from the most preferred layer that has it.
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
