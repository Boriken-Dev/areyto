//! Providers' own tables: each a record schema of its own, `areyto:<layer>/<record>`, whose table is keyed by the item
//! and the declared key fields, its columns the fields of the declared row schema less those marked as a facet's
//! value, which are kept as facet values of the layer.
//!
//! The registry (`record_tables`) keeps each table's declaration, so a catalog opened without the provider still
//! reads its rows and clears them with their item. A declaration is judged by the columns it makes: the same, added
//! columns that may be empty and added indexes, or anything else, which makes the table again, empty.

use alloc::collections::BTreeSet;

use areyto_api::guatiao::schema::{SchemaDoc, SchemaRef};
use areyto_api::guatiao::{FromValue, List, Map, Tag, Value};
use areyto_api::models::{FACET_ANNOTATION, OwnRows, RecordDecl};
use coqui_db::Value as DbValue;
use coqui_db::records::{ColumnKind, RecordSchema, Step, Table};
use sha2::{Digest, Sha256};

use crate::store::RecordTable;
use crate::{Error, Result};

/// The longest name coqui-db keeps whole: it refuses longer ones.
const LONGEST_NAME: usize = 63;

/// The column that keys every row by its item, outside the provider's row.
pub(crate) const ITEM: &str = "item";

/// A field of a provider's row kept as a facet's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FacetField {
    /// The field.
    pub field: String,
    /// The facet whose value it is.
    pub facet: String,
    /// Whether the field is a list, each element a value.
    pub list: bool,
}

/// A provider's table as this store uses it.
#[derive(Debug, Clone)]
pub(crate) struct OwnTable {
    /// Its registry row.
    pub row: RecordTable,
    /// The table, as attached.
    pub table: Table,
    /// The fields kept as facet values.
    pub facets: Vec<FacetField>,
    /// Every field of the row schema, in its order, facet fields included.
    pub fields: Vec<String>,
    /// Why the provider loaded here may not write it; `None` when it may.
    pub read_only: Option<String>,
}

impl OwnTable {
    /// The table of registry row `row`, as it was declared.
    pub(crate) fn of(row: RecordTable) -> Result<OwnTable> {
        let split = split(&row.schema, &row.key)?;
        let table = table(&row.table, &split.columns, &row.key, &row.indexes)?;
        Ok(OwnTable {
            row,
            table,
            facets: split.facets,
            fields: split.fields,
            read_only: None,
        })
    }

    /// The record schema of this table at its version, with `steps`.
    pub(crate) fn schema(&self, steps: Vec<(i64, Step)>) -> Result<RecordSchema> {
        let mut builder =
            RecordSchema::builder(&self.row.name, self.row.version).table(&self.table);
        for (version, step) in steps {
            builder = builder.step(version, step);
        }
        Ok(builder.build()?)
    }

    /// The key of `row` for `item`: the item, then each declared key field, as the database keeps it.
    pub(crate) fn key_of(&self, item: &str, row: &Map) -> Result<Vec<DbValue>> {
        let mut key = vec![DbValue::from(item)];
        for field in &self.row.key {
            let value = row.get(field).ok_or_else(|| {
                Error::Invalid(format!(
                    "a row of '{}' has no '{field}', which keys it",
                    self.row.name
                ))
            })?;
            key.push(key_value(value).ok_or_else(|| {
                Error::Invalid(format!(
                    "'{field}' keys the rows of '{}' and is text or a whole number, not {value}",
                    self.row.name
                ))
            })?);
        }
        Ok(key)
    }
}

/// A key field's value as the database keeps it: text or a whole number.
fn key_value(value: &Value) -> Option<DbValue> {
    if let Ok(text) = <&str>::try_from(value) {
        return Some(DbValue::from(text));
    }
    i64::from_value(value).ok().map(DbValue::from)
}

/// The record schema name of `layer`'s table `record`.
pub(crate) fn schema_name(layer: &str, record: &str) -> String {
    format!("areyto:{layer}/{record}")
}

/// The table `layer`'s record `record` is kept in: `r_<layer>_<record>`, every character but a letter, a digit and
/// `_` written `_`, in lower case; a name that would be too long, or is taken by another, keeps its start and ends in a
/// digest of the whole.
pub(crate) fn table_name(layer: &str, record: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let slug: String = format!("r_{layer}_{record}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if slug.len() <= LONGEST_NAME && !taken(&slug) {
        return slug;
    }
    let digest = hex(&Sha256::digest(schema_name(layer, record).as_bytes())[..8]);
    let keep = LONGEST_NAME - digest.len() - 1;
    format!("{}_{digest}", &slug[..slug.len().min(keep)])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A row schema split into the table's columns and the fields kept as facet values.
pub(crate) struct Split {
    /// The schema of the columns: the row's, less its facet fields.
    pub columns: Value,
    /// The facet fields.
    pub facets: Vec<FacetField>,
    /// Every field, in order.
    pub fields: Vec<String>,
}

fn is_list(doc: &SchemaDoc) -> bool {
    doc.items().is_some()
        || doc
            .any_of()
            .is_some_and(|arms| arms.iter().any(|arm| arm.items().is_some()))
}

/// The facets `rows` give a value, through the fields their declarations mark; a declaration that cannot be read gives
/// none.
pub(crate) fn facets_given(declared: &[RecordDecl], rows: &[OwnRows]) -> BTreeSet<String> {
    let mut given = BTreeSet::new();
    for own in rows {
        let Some(split) = declared
            .iter()
            .find(|d| d.name == own.record)
            .and_then(|d| split(&d.schema, &d.key).ok())
        else {
            continue;
        };
        for row in own.rows.iter().filter_map(|r| <&Map>::try_from(r).ok()) {
            for field in &split.facets {
                if row.get(&field.field).is_some_and(|v| {
 matches!(v.tag(), Ok(tag) if tag != Tag::GUATIAO_NULL && tag != Tag::GUATIAO_ABSENT)
 }) {
                    given.insert(field.facet.clone());
                }
            }
        }
    }
    given
}

/// `schema` split: a facet field is refused in a table keyed by more than the item, as a facet value has no place but
/// the item's.
pub(crate) fn split(schema: &Value, key: &[String]) -> Result<Split> {
    let mut doc = SchemaDoc::from_value(schema)
        .map_err(|e| Error::Invalid(format!("not a row schema: {e:?}")))?;
    if !doc.declares_properties() {
        return Err(Error::Invalid(
            "a row schema is an object of properties".to_string(),
        ));
    }
    let mut facets = Vec::new();
    let mut fields = Vec::new();
    for (field, property) in doc.properties() {
        fields.push(field.to_string());
        if field == ITEM {
            return Err(Error::Invalid(format!(
                "a row has no field '{ITEM}': it keys every row by its item"
            )));
        }
        let Some(facet) = property.extra(FACET_ANNOTATION) else {
            continue;
        };
        let facet = <&str>::try_from(facet).map_err(|_| {
            Error::Invalid(format!("'{field}': {FACET_ANNOTATION} names a facet id"))
        })?;
        if !key.is_empty() {
            return Err(Error::Invalid(format!(
                "'{field}' is a facet's value in a table of several rows per item: a facet value belongs to the \
                 item, so only a table of one row per item marks one"
            )));
        }
        if key.iter().any(|k| k == field) {
            return Err(Error::Invalid(format!(
                "'{field}' keys a row and cannot be a facet's value"
            )));
        }
        facets.push(FacetField {
            field: field.to_string(),
            facet: facet.to_string(),
            list: is_list(property),
        });
    }
    for facet in &facets {
        doc.remove_property(&facet.field);
    }
    let columns = doc
        .to_value()
        .map_err(|e| Error::Invalid(format!("a row schema cannot be written: {e:?}")))?;
    Ok(Split {
        columns,
        facets,
        fields,
    })
}

/// The table `name` of rows of `columns`, keyed by the item and `key`, with `indexes`.
pub(crate) fn table(
    name: &str,
    columns: &Value,
    key: &[String],
    indexes: &[Vec<String>],
) -> Result<Table> {
    let schema = SchemaRef::new(columns)
        .ok_or_else(|| Error::Invalid("a row schema is an object".to_string()))?;
    let key: Vec<&str> = key.iter().map(String::as_str).collect();
    let mut table = Table::from_schema(name, schema)
        .key_column(ITEM, ColumnKind::Text)
        .key(&key);
    for index in indexes {
        let index: Vec<&str> = index.iter().map(String::as_str).collect();
        table = table.index(&index);
    }
    for field in &key {
        let kind = table
            .columns()
            .iter()
            .find(|c| c.name() == *field)
            .map(coqui_db::records::Column::kind);
        if !matches!(kind, Some(ColumnKind::Text | ColumnKind::Int)) {
            return Err(Error::Invalid(format!(
                "'{field}' keys the rows of {name} and is text or a whole number"
            )));
        }
    }
    Ok(table)
}

/// A column as a declaration is compared by: name, kind, whether it may be empty, its default.
type Shape = (String, String, bool, Option<String>);

/// The columns of `table` as they are compared.
pub(crate) fn columns(table: &Table) -> Vec<Shape> {
    table
        .columns()
        .iter()
        .map(|c| {
            (
                c.name().to_string(),
                format!("{:?}", c.kind()),
                c.is_nullable(),
                c.default().map(ToString::to_string),
            )
        })
        .collect()
}

/// The digest of a table's columns, key, indexes and facet fields: what tells one declaration's table from another's.
pub(crate) fn shape(
    table: &Table,
    key: &[String],
    indexes: &[Vec<String>],
    facets: &[FacetField],
) -> String {
    let mut text = String::new();
    for (name, kind, nullable, default) in columns(table) {
        text.push_str(&format!(
            "{name}\u{1f}{kind}\u{1f}{nullable}\u{1f}{default:?}\u{1e}"
        ));
    }
    text.push_str(&format!("key\u{1f}{}\u{1e}", key.join("\u{1f}")));
    for index in indexes {
        text.push_str(&format!("index\u{1f}{}\u{1e}", index.join("\u{1f}")));
    }
    for facet in facets {
        text.push_str(&format!(
            "facet\u{1f}{}\u{1f}{}\u{1f}{}\u{1e}",
            facet.field, facet.facet, facet.list
        ));
    }
    format!("sha256:{}", hex(&Sha256::digest(text.as_bytes())))
}

/// How a declaration stands to the table the catalog keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// The same table.
    Same,
    /// Only these columns and these indexes added.
    Added {
        columns: Vec<String>,
        indexes: Vec<Vec<String>>,
    },
    /// Anything else.
    Other,
}

/// How `new` stands to `old`.
pub(crate) fn change(old: &OwnTable, new: &OwnTable) -> Change {
    if old.row.shape == new.row.shape {
        return Change::Same;
    }
    if old.row.key != new.row.key || old.facets != new.facets {
        return Change::Other;
    }
    let before = columns(&old.table);
    let after = columns(&new.table);
    if !before.iter().all(|c| after.contains(c)) {
        return Change::Other;
    }
    if !old.row.indexes.iter().all(|i| new.row.indexes.contains(i)) {
        return Change::Other;
    }
    let mut added = Vec::new();
    for (name, _, nullable, default) in after.iter().filter(|c| !before.contains(c)) {
        if !nullable && default.is_none() {
            return Change::Other;
        }
        added.push(name.clone());
    }
    Change::Added {
        columns: added,
        indexes: new
            .row
            .indexes
            .iter()
            .filter(|i| !old.row.indexes.contains(i))
            .cloned()
            .collect(),
    }
}

/// Why a provider declaring `new` at a lower version than the catalog's table `old` cannot write its rows into it;
/// `None` when it can: each of its columns is one of the table's, of the same kind, each column it lacks may be
/// empty, and its facet fields are the table's.
pub(crate) fn unfit(old: &OwnTable, new: &OwnTable) -> Option<String> {
    if old.row.key != new.row.key {
        return Some("its rows are keyed otherwise".to_string());
    }
    let before = columns(&old.table);
    let after = columns(&new.table);
    for (name, kind, _, _) in &after {
        match before.iter().find(|c| c.0 == *name) {
            Some(c) if c.1 == *kind => {}
            Some(_) => return Some(format!("its field '{name}' is kept otherwise")),
            None => return Some(format!("the table has no column '{name}'")),
        }
    }
    for (name, _, nullable, default) in &before {
        if !after.iter().any(|c| c.0 == *name) && !nullable && default.is_none() {
            return Some(format!("it leaves out '{name}', which may not be empty"));
        }
    }
    let theirs: BTreeSet<&FacetField> = new.facets.iter().collect();
    let ours: BTreeSet<&FacetField> = old
        .facets
        .iter()
        .filter(|f| new.fields.contains(&f.field))
        .collect();
    if theirs != ours {
        return Some("its facet fields are not the table's".to_string());
    }
    None
}

impl PartialOrd for FacetField {
    fn partial_cmp(&self, other: &FacetField) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FacetField {
    fn cmp(&self, other: &FacetField) -> core::cmp::Ordering {
        (&self.field, &self.facet, self.list).cmp(&(&other.field, &other.facet, other.list))
    }
}

/// The registry row of `decl`, declared by `layer`, as it would be kept in table `table` at `version` and
/// `generation`.
pub(crate) fn declared(
    layer: &str,
    decl: &RecordDecl,
    table: &str,
    version: i64,
    generation: i64,
) -> Result<OwnTable> {
    if decl.name.is_empty()
        || !decl
            .name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(Error::Invalid(format!(
            "'{}' is not a record name: letters, digits and '_'",
            decl.name
        )));
    }
    let mut own = OwnTable::of(RecordTable {
        name: schema_name(layer, &decl.name),
        layer: layer.to_string(),
        record: decl.name.clone(),
        table: table.to_string(),
        title: decl.title.clone(),
        schema: decl.schema.clone(),
        key: decl.key.clone(),
        indexes: decl.indexes.clone(),
        declared: i64::from(decl.version),
        version,
        generation,
        shape: String::new(),
        dropped: false,
    })?;
    for index in &decl.indexes {
        if let Some(field) = index.iter().find(|f| own.facet_field(f)) {
            return Err(Error::Invalid(format!(
                "'{field}' is a facet's value, kept with the item's facet values, and is not indexed in the table"
            )));
        }
    }
    own.row.shape = shape(&own.table, &own.row.key, &own.row.indexes, &own.facets);
    Ok(own)
}

impl OwnTable {
    fn facet_field(&self, field: &str) -> bool {
        self.facets.iter().any(|f| f.field == field)
    }

    /// `row` less its facet fields, and each facet field's values with their places: one value at 0, a list's
    /// elements at theirs.
    pub(crate) fn take_facets(&self, row: &Map) -> (Map, Vec<(String, Value, i64)>) {
        let mut kept = Map::new();
        let mut values = Vec::new();
        for entry in row.iter() {
            let field = entry.key();
            match self.facets.iter().find(|f| f.field == field) {
                Some(facet) => match (facet.list, <&List>::try_from(entry.value())) {
                    (true, Ok(list)) => {
                        for (i, value) in list.iter().enumerate() {
                            values.push((facet.facet.clone(), value.clone(), place(i)));
                        }
                    }
                    _ if is_null(entry.value()) => {}
                    _ => values.push((facet.facet.clone(), entry.value().clone(), 0)),
                },
                None => kept.set(field, entry.value().clone()),
            }
        }
        (kept, values)
    }

    /// `row` with its facet fields put back from `values` (facet, value, place), every field in the schema's order.
    pub(crate) fn put_facets(&self, row: &Map, values: &[(String, Value, i64)]) -> Map {
        let mut whole = Map::new();
        for field in &self.fields {
            if let Some(facet) = self.facets.iter().find(|f| f.field == *field) {
                let mut mine: Vec<&(String, Value, i64)> = values
                    .iter()
                    .filter(|(f, _, _)| *f == facet.facet)
                    .collect();
                mine.sort_by_key(|(_, _, at)| *at);
                if facet.list {
                    let list: List = mine.iter().map(|(_, v, _)| v.clone()).collect();
                    whole.set(field, Value::from(list));
                } else if let Some((_, value, _)) = mine.first() {
                    whole.set(field, value.clone());
                }
            } else if let Some(value) = row.get(field) {
                whole.set(field, value.clone());
            }
        }
        whole
    }
}

/// `i` as a place.
pub(crate) fn place(i: usize) -> i64 {
    i64::try_from(i).unwrap_or(i64::MAX)
}

/// Whether `value` is null or absent: a field left empty.
pub(crate) fn is_null(value: &Value) -> bool {
    matches!(value.tag(), Ok(Tag::GUATIAO_NULL | Tag::GUATIAO_ABSENT))
}
