//! The catalog's models kept as typed columns through coqui-db's records: each table's columns are its model's
//! fields, read from the model's Guatiao schema, a nested field one column in the wire encoding. A catalog that kept
//! these models whole, as wire blobs, has each such table copied into its columns once, when it is opened; a row
//! that does not decode refuses the upgrade, naming the table and the field, and leaves the catalog as it was.

use areyto_api::facets::FacetDef;
use areyto_api::guatiao::{
    Bytes, FromValue, FromWalk, Map, MapError, Schema, ToValue, TryAsRef, Value,
};
use coqui_db::records::{ColumnKind, RecordSchema, Step, Table};

use crate::collections::Collection;
use crate::nodes::Node;
use crate::play::AuditLine;
use crate::playlists::Playlist;
use crate::store::EntryRow;
use crate::{Result, wire};

/// The name the record tables' version is kept under, beside the SQL schema's `catalog_version`.
const NAME: &str = "areyto-catalog";

/// The record tables' version: 1 is the first layout in columns.
const VERSION: i64 = 1;

/// One setting, by family and id: a server's record, whose shape the core never reads.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct Setting {
    /// The family: libraries, a source's settings, profiles.
    pub family: String,
    /// The id within the family.
    pub id: String,
    /// The setting; null when the value written was null.
    #[map(default)]
    pub value: Value,
}

/// One of a server's records of its people, by kind and key.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct AccessRow {
    /// The kind: keys, accounts, grants.
    pub kind: String,
    /// What identifies it among its kind's records.
    pub key: String,
    /// The record; null when the value written was null.
    #[map(default)]
    pub record: Value,
}

/// How many changes a kind of people's records has seen.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub(crate) struct AccessRevision {
    /// The kind.
    pub kind: String,
    /// Its revision: 0 before its first change.
    pub revision: i64,
}

/// The tables kept as records, each declared once when the store opens.
#[derive(Debug, Clone)]
pub(crate) struct Tables {
    pub nodes: Table<Node>,
    pub playlists: Table<Playlist>,
    pub settings: Table<Setting>,
    pub facet_defs: Table<FacetDef>,
    pub access_records: Table<AccessRow>,
    pub access_revisions: Table<AccessRevision>,
    pub entries: Table<EntryRow>,
    /// Lines in the order appended: keyed by a number outside the line, the largest kept plus one.
    pub audit: Table<AuditLine>,
    pub collections: Table<Collection>,
}

/// The audit's key column.
pub(crate) const AUDIT_ID: &str = "id";

impl Tables {
    pub(crate) fn new() -> Tables {
        Tables {
            nodes: Table::new::<Node>("nodes").key(&["id"]),
            playlists: Table::new::<Playlist>("playlists").key(&["id"]),
            settings: Table::new::<Setting>("settings").key(&["family", "id"]),
            facet_defs: Table::new::<FacetDef>("facet_defs").key(&["id"]),
            access_records: Table::new::<AccessRow>("access_records").key(&["kind", "key"]),
            access_revisions: Table::new::<AccessRevision>("access_revisions").key(&["kind"]),
            entries: Table::new::<EntryRow>("entries").key(&["source", "key"]),
            audit: Table::new::<AuditLine>("audit")
                .key_column(AUDIT_ID, ColumnKind::Int)
                .index(&["item"]),
            collections: Table::new::<Collection>("collections").key(&["id"]),
        }
    }

    /// The record tables' schema. A catalog that holds any of these tables but has never been opened with records
    /// starts at version 0, the layout of whole-model blobs: each blob table is copied into its columns, and
    /// `entries` and `access_revisions`, whose columns were already the model's, are taken as they are.
    pub(crate) fn schema(&self) -> Result<RecordSchema> {
        Ok(RecordSchema::builder(NAME, VERSION)
            .table(&self.nodes)
            .table(&self.playlists)
            .table(&self.settings)
            .table(&self.facet_defs)
            .table(&self.access_records)
            .table(&self.access_revisions)
            .table(&self.entries)
            .table(&self.audit)
            .table(&self.collections)
            .existing(
                0,
                &[
                    "nodes",
                    "playlists",
                    "settings",
                    "facet_defs",
                    "access_records",
                    "access_revisions",
                    "entries",
                    "audit",
                    "collections",
                ],
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<NodeBlob>("nodes").key(&["id"]),
                    "nodes",
                    whole::<Node>("node"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<PlaylistBlob>("playlists").key(&["id"]),
                    "playlists",
                    whole::<Playlist>("playlist"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<SettingBlob>("settings").key(&["family", "id"]),
                    "settings",
                    setting,
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<FacetDefBlob>("facet_defs").key(&["id"]),
                    "facet_defs",
                    whole::<FacetDef>("def"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<AccessBlob>("access_records").key(&["kind", "key"]),
                    "access_records",
                    access,
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<AuditBlob>("audit").key_column(AUDIT_ID, ColumnKind::Int),
                    "audit",
                    whole::<AuditLine>("line"),
                ),
            )
            .step(
                1,
                Step::copy(
                    &Table::new::<CollectionBlob>("collections").key(&["id"]),
                    "collections",
                    whole::<Collection>("collection"),
                ),
            )
            .build()?)
    }
}

// The tables of version 0, as far as a copy reads them: the key and the model's blob. Columns copied out of the model
// beside it (`facet_defs`' `type_id` and `value_kind`) are not read; `type_id`, the type that declared the facet, was
// never read back.

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct NodeBlob {
    id: String,
    node: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct PlaylistBlob {
    id: String,
    playlist: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct SettingBlob {
    family: String,
    id: String,
    value: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct FacetDefBlob {
    id: String,
    def: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct AccessBlob {
    kind: String,
    key: String,
    record: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct AuditBlob {
    item: String,
    line: Bytes,
}

#[expect(
    dead_code,
    reason = "declares the columns a copy reads; it reads each row as a map"
)]
#[derive(Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct CollectionBlob {
    id: String,
    collection: Bytes,
}

/// Field `name` of an old row, as `T`.
fn field<T: FromValue>(old: &Value, name: &str) -> core::result::Result<T, MapError> {
    let row: &Map = old.try_as_ref().ok_or_else(|| MapError::BadValue {
        key: String::new(),
        expected: "a row as a map of its columns".to_string(),
    })?;
    let value = row.get(name).ok_or_else(|| MapError::MissingKey {
        key: name.to_string(),
    })?;
    T::from_value(value)
}

/// The model `T` the blob in field `name` holds, checked by reading it as `T`.
fn decoded<T: FromWalk>(old: &Value, name: &str) -> core::result::Result<T, MapError> {
    let blob: Bytes = field(old, name)?;
    wire::decode(&blob.0).map_err(|e| MapError::BadValue {
        key: name.to_string(),
        expected: format!("the wire encoding of the model it keeps ({e})"),
    })
}

fn as_row<T: ToValue>(model: &T, name: &str) -> core::result::Result<Value, MapError> {
    model.to_value().map_err(|e| MapError::BadValue {
        key: name.to_string(),
        expected: format!("a model with a Guatiao value ({e:?})"),
    })
}

/// A copy whose new row is the model the old row's field `name` kept whole.
fn whole<T: FromWalk + ToValue>(
    name: &'static str,
) -> impl Fn(Value) -> core::result::Result<Value, MapError> + Send + Sync + 'static {
    move |old| as_row(&decoded::<T>(&old, name)?, name)
}

fn setting(old: Value) -> core::result::Result<Value, MapError> {
    let row = Setting {
        family: field(&old, "family")?,
        id: field(&old, "id")?,
        value: decoded(&old, "value")?,
    };
    as_row(&row, "value")
}

fn access(old: Value) -> core::result::Result<Value, MapError> {
    let row = AccessRow {
        kind: field(&old, "kind")?,
        key: field(&old, "key")?,
        record: decoded(&old, "record")?,
    };
    as_row(&row, "record")
}

/// The version 0 tables a copy reads, made empty where a catalog lacks one (made before nodes or people's records),
/// so every copy finds its table.
pub(crate) const SQLITE_BLOBS: &str = r"
CREATE TABLE IF NOT EXISTS entries (
    source TEXT NOT NULL, key TEXT NOT NULL, stamp TEXT NOT NULL, item TEXT, gone INTEGER, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS nodes (id TEXT PRIMARY KEY, node BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT PRIMARY KEY, playlist BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS audit (id INTEGER PRIMARY KEY, item TEXT NOT NULL, line BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS settings (family TEXT NOT NULL, id TEXT NOT NULL, value BLOB NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT NOT NULL, key TEXT NOT NULL, record BLOB NOT NULL, PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT PRIMARY KEY, revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT PRIMARY KEY, type_id TEXT NOT NULL, value_kind TEXT NOT NULL, def BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS collections (id TEXT PRIMARY KEY, collection BLOB NOT NULL);
";

/// As [`SQLITE_BLOBS`], on PostgreSQL.
pub(crate) const POSTGRES_BLOBS: &str = r#"
CREATE TABLE IF NOT EXISTS entries (
    source TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, stamp TEXT COLLATE "C" NOT NULL,
    item TEXT COLLATE "C", gone BIGINT, PRIMARY KEY (source, key));
CREATE TABLE IF NOT EXISTS nodes (id TEXT COLLATE "C" PRIMARY KEY, node BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id TEXT COLLATE "C" PRIMARY KEY, playlist BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS audit (
    id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, item TEXT COLLATE "C" NOT NULL, line BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS settings (
    family TEXT COLLATE "C" NOT NULL, id TEXT COLLATE "C" NOT NULL, value BYTEA NOT NULL, PRIMARY KEY (family, id));
CREATE TABLE IF NOT EXISTS access_records (
    kind TEXT COLLATE "C" NOT NULL, key TEXT COLLATE "C" NOT NULL, record BYTEA NOT NULL,
    PRIMARY KEY (kind, key));
CREATE TABLE IF NOT EXISTS access_revisions (kind TEXT COLLATE "C" PRIMARY KEY, revision BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS facet_defs (
    id TEXT COLLATE "C" PRIMARY KEY, type_id TEXT COLLATE "C" NOT NULL, value_kind TEXT COLLATE "C" NOT NULL,
    def BYTEA NOT NULL);
CREATE TABLE IF NOT EXISTS collections (id TEXT COLLATE "C" PRIMARY KEY, collection BYTEA NOT NULL);
"#;
