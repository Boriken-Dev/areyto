//! Providers' own tables, declared with the store as their providers describe them, and an item as a provider's slot
//! sees it: its type's facts and its merged record.

use areyto_api::models::{ItemRecord, Notice, Record};
use areyto_api::names;

use crate::Result;
use crate::jobs;
use crate::library::Library;
use crate::model::Item;
use crate::registry::Providers;
use crate::store::Store;

/// Declares every registered provider's own tables with `store` ([`Store::declare_records`]): each content type's as
/// layer `type:<id>`, each metadata provider's as `metadata:<id>`, each enricher's as `enricher:<id>`. What a table
/// new to the catalog, a column added or a table made again leaves without its rows is recomputed: the store clears
/// the entries of a type's or a metadata provider's items so the next scan reads them again, and an enricher's done
/// jobs on those items are queued again at idle priority. A provider declaring a lower version than the catalog's
/// table recomputes nothing. Tables of providers not registered are kept. Answers the notices.
///
/// # Errors
///
/// When the store fails.
pub fn register(store: &mut dyn Store, providers: &Providers) -> Result<Vec<Notice>> {
    let mut notices = Vec::new();
    for t in &providers.content_types {
        let layer = names::source::of(names::source::TYPE, &t.info.id);
        notices.extend(store.declare_records(&layer, &t.info.records)?.notices);
    }
    for m in &providers.metadata {
        let layer = names::source::of(names::source::METADATA, &m.info.id);
        notices.extend(store.declare_records(&layer, &m.info.records)?.notices);
    }
    for e in &providers.enrichers {
        let layer = names::source::of(names::source::ENRICHER, &e.info.id);
        let declared = store.declare_records(&layer, &e.info.records)?;
        notices.extend(declared.notices);
        jobs::requeue(store, providers, &layer, &declared.rebuilt)?;
    }
    Ok(notices)
}

/// `item` as a provider's slot sees it: its ids, kind, format and shape, its content type's facts (the fields of its
/// `type:<id>` layer's record), and its record merged from its metadata layers and a person's edits in `library`'s
/// order ([`crate::pair::merged`]): the fields, and each id from the most preferred layer that has it.
///
/// # Errors
///
/// When the store or the merge fails.
pub fn item_record(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &Item,
) -> Result<ItemRecord> {
    let mut seen = item.record();
    let facts = names::source::of(names::source::TYPE, &item.content_type);
    if let Some(record) = store.record(&item.id, &facts)? {
        seen.facts = record.fields;
    }
    let layers = crate::pair::ordered(store, providers, library, &item.id)?;
    let merged = crate::merge::merge(&layers)?;
    let mut record = Record {
        fields: merged.fields,
        ..Record::default()
    };
    for (_, layer) in &layers {
        for entry in layer.ids.iter() {
            record.ids.set(entry.key(), entry.value().clone());
        }
    }
    seen.record = record;
    Ok(seen)
}
