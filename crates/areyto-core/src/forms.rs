//! An item in another format, for a job: what the core knows of the item, and the trait whoever makes it fills.

use areyto_api::ByteStream;
use areyto_api::facets::FacetValue;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::{error, names};

use crate::Result;
use crate::model::Item;
use crate::store::Store;

/// What is known of an item whose form is asked, read before its job runs: whoever makes the form reads no catalog.
#[derive(Debug, Clone, Default)]
pub struct Subject {
    /// The item. A node with no catalog knows its id alone.
    pub item: Item,
    /// The whole a part is cut from.
    pub whole: Option<Item>,
    /// The names of the other files in its folder, as the last scan saw them; none for a part.
    pub siblings: Vec<String>,
    /// Its standing values.
    pub values: Vec<FacetValue>,
    /// The fields its type's probe found.
    pub facts: Map,
}

impl Subject {
    /// What `store` holds of `item`.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn read(store: &dyn Store, item: &Item) -> Result<Subject> {
        let whole = match (&item.part_of, &item.parent) {
            (Some(_), Some(parent)) => store.item(parent)?,
            _ => None,
        };
        let layer = names::source::of(names::source::TYPE, &item.content_type);
        Ok(Subject {
            item: item.clone(),
            whole,
            siblings: siblings(store, item)?,
            values: store.values(&item.id)?,
            facts: store
                .record(&item.id, &layer)?
                .map_or_else(Map::new, |record| record.fields),
        })
    }
}

/// The names of the other files in `item`'s folder of its source, as the last scan saw them; none for an item with no
/// file of its own.
///
/// # Errors
///
/// When the store fails.
pub fn siblings(store: &dyn Store, item: &Item) -> Result<Vec<String>> {
    let Some(source) = item.source.as_ref().filter(|_| item.part_of.is_none()) else {
        return Ok(Vec::new());
    };
    let (folder, name) = source.key.rsplit_once('/').unwrap_or(("", &source.key));
    Ok(store
        .entries_in(&source.source, folder)?
        .into_iter()
        .filter_map(|e| e.key.rsplit('/').next().map(str::to_string))
        .filter(|n| n != name)
        .collect())
}

/// Makes an item in another format.
pub trait Forms: Send + Sync + core::fmt::Debug {
    /// `of` as `format` under `options`, named as an output's ask names them (`limit.max_edge`), read as it is made.
    ///
    /// # Errors
    ///
    /// `not_found` when nothing gives that form of the item, `busy` when it cannot be made now; else why it failed.
    fn form(
        &self,
        of: &Subject,
        format: &str,
        options: &Map,
    ) -> core::result::Result<Object<dyn ByteStream>, ProviderError>;
}

/// Makes nothing: what a scheduler has until it is given another.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoForms;

impl Forms for NoForms {
    fn form(
        &self,
        _of: &Subject,
        format: &str,
        _options: &Map,
    ) -> core::result::Result<Object<dyn ByteStream>, ProviderError> {
        Err(error::not_found(&format!(
            "nothing makes `{format}` of this item"
        )))
    }
}
