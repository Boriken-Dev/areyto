//! Records layered into one, with where each field came from.

use areyto_api::guatiao::{Alloc, Map, MergeMode, Source, Value};
use areyto_api::models::Record;

use crate::{Error, Result};

/// A merged record: its fields, and the layer each field came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Merged {
    /// The fields, keyed by facet id.
    pub fields: Map,
    /// Each field's layer (`metadata:<id>`, `person:<id>`), or `mixed` when a nested field drew on several.
    pub sources: Vec<(String, String)>,
}

impl Merged {
    /// The layer `field` came from.
    pub fn source_of(&self, field: &str) -> Option<&str> {
        self.sources
            .iter()
            .find(|(f, _)| f == field)
            .map(|(_, s)| s.as_str())
    }
}

/// What [`Merged::sources`] says of a field drawn from several layers.
pub const MIXED: &str = "mixed";

/// Merges `layers`, each a label and its record, later winning: nested maps merge, a list is replaced whole.
///
/// # Errors
///
/// [`Error::Value`] when the merge fails.
pub fn merge(layers: &[(String, Record)]) -> Result<Merged> {
    let values: Vec<(&str, Value)> = layers
        .iter()
        .map(|(label, record)| (label.as_str(), Value::from(record.fields.clone())))
        .collect();
    let (merged, provenance) = MergeMode::Substitute
        .merge_layers(values.iter().map(|(l, v)| (*l, v)), Alloc::rust())
        .map_err(|e| Error::Value(format!("{e:?}")))?;
    let fields = Map::try_from(merged).map_err(|e| Error::Value(format!("{e:?}")))?;
    let sources = fields
        .iter()
        .map(|entry| {
            let key = entry.key().to_string();
            let layer = match provenance.source_of([key.as_str()]) {
                Source::Layer(layer) => layer.to_string(),
                _ => MIXED.to_string(),
            };
            (key, layer)
        })
        .collect();
    Ok(Merged { fields, sources })
}
