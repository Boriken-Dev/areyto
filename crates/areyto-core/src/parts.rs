//! Parts: entries inside an item (a CD's track, a video's chapter, a capture's flow), reported by a provider's
//! layer or made by a person.
//!
//! A part is an item whose parent is the whole and whose bytes are the whole's, sliced by its selector. Its id is
//! derived from the whole's, its layer's and its key, so a rerun that reports it again finds the same item, and a
//! rerun that no longer reports it removes it. A person's parts are their own layer: no provider's rerun touches
//! them.

use areyto_api::facets::{Part, Selector};
use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::enricher::Enrichment;

use crate::model::{Item, PartOf};
use crate::registry::Providers;
use crate::store::Store;
use crate::{Error, Result};

/// The id of the part `key` that `layer` reports of `parent`.
pub fn id(parent: &str, layer: &str, key: &str) -> String {
    format!("{parent}#{layer}#{key}")
}

/// The item `part` of `parent`, reported by `layer`, becomes, with the values it carries. Its shape is its item
/// kind's, or the whole's when its type does not describe that kind.
pub fn item(providers: &Providers, parent: &Item, layer: &str, part: &Part) -> (Item, Enrichment) {
    let shape = providers
        .content_type(&parent.content_type)
        .and_then(|t| t.info.item_kinds.iter().find(|k| k.id == part.item_kind))
        .map_or_else(|| parent.shape.clone(), |k| k.shape.clone());
    let item = Item {
        id: id(&parent.id, layer, &part.key),
        content_type: parent.content_type.clone(),
        item_kind: part.item_kind.clone(),
        shape,
        title: Some(part.title.clone()).filter(|t| !t.is_empty()),
        library: parent.library.clone(),
        parent: Some(parent.id.clone()),
        part_of: Some(PartOf {
            layer: layer.to_string(),
            key: part.key.clone(),
            selector: part.selector.clone(),
        }),
        source: parent.source.clone(),
        format: parent.format.clone(),
        hash: None,
        icon: None,
        positions: part.positions.clone(),
    };
    let values = Enrichment {
        facets: part.facets.clone(),
        times: part.times.clone(),
        ..Enrichment::default()
    };
    (item, values)
}

/// Writes the parts `layer` reports of `parent`, replacing those it reported before. Answers the ids of the parts
/// new to the store, for the scheduler to enrich.
///
/// # Errors
///
/// When `parent` is not in the store, or the store fails.
pub fn write(
    store: &mut dyn Store,
    providers: &Providers,
    parent: &str,
    layer: &str,
    parts: &[Part],
) -> Result<Vec<String>> {
    let whole = store
        .item(parent)?
        .ok_or_else(|| Error::NotFound(format!("item '{parent}'")))?;
    let items: Vec<(Item, Enrichment)> = parts
        .iter()
        .map(|p| item(providers, &whole, layer, p))
        .collect();
    store.put_parts(parent, layer, &items)
}

/// What a content type's refusal becomes: a selector it does not accept is the caller's mistake.
fn refused(e: &ProviderError) -> Error {
    if e.status == Status::GUATIAO_ERR_BAD_VALUE || e.status == Status::GUATIAO_ERR_UNSUPPORTED {
        Error::Invalid(e.to_string())
    } else {
        Error::Provider(e.to_string())
    }
}

/// `selector` checked as a slice of `whole`: a kind its item kind declares, then checked and normalised by its type.
///
/// # Errors
///
/// `Invalid` for a kind the item kind does not declare or a value its type refuses; `NotFound` when the type is not
/// registered.
pub fn check(providers: &Providers, whole: &Item, selector: Selector) -> Result<Selector> {
    let t = providers
        .content_type(&whole.content_type)
        .ok_or_else(|| Error::NotFound(format!("content type '{}'", whole.content_type)))?;
    let declared: Vec<&str> = t
        .info
        .item_kinds
        .iter()
        .find(|k| k.id == whole.item_kind)
        .map(|k| k.selectors.iter().map(|d| d.kind.as_str()).collect())
        .unwrap_or_default();
    if !declared.contains(&selector.kind.as_str()) {
        return Err(Error::Invalid(format!(
            "a {} is not cut by '{}' selectors{}",
            whole.item_kind,
            selector.kind,
            if declared.is_empty() {
                String::new()
            } else {
                format!("; it is cut by {}", declared.join(", "))
            }
        )));
    }
    t.provider
        .check_selector(whole.item_kind.clone(), selector)
        .map_err(|e| refused(&e))
}

/// A part `person` (`person:<id>`) makes of `parent`: `title`, the slice `selector`, and the whole's item kind.
///
/// # Errors
///
/// `NotFound` for an unknown item; `Invalid` for a part of a part or a selector [`check`] refuses.
pub fn create(
    store: &mut dyn Store,
    providers: &Providers,
    person: &str,
    parent: &str,
    title: &str,
    selector: Selector,
) -> Result<Item> {
    let whole = store
        .item(parent)?
        .ok_or_else(|| Error::NotFound(format!("item '{parent}'")))?;
    if whole.part_of.is_some() {
        return Err(Error::Invalid(format!(
            "'{parent}' is itself a part: cut its whole instead"
        )));
    }
    let selector = check(providers, &whole, selector)?;
    let next = store
        .parts(parent)?
        .iter()
        .filter_map(|p| p.part_of.as_ref())
        .filter(|o| o.layer == person)
        .filter_map(|o| o.key.parse::<u64>().ok())
        .max()
        .map_or(1, |n| n + 1);
    let part = Part {
        key: next.to_string(),
        title: title.to_string(),
        item_kind: whole.item_kind.clone(),
        selector,
        ..Part::default()
    };
    let (item, _) = item(providers, &whole, person, &part);
    store.put_item(&item)?;
    Ok(item)
}

/// The part `id`, as `person` made it.
fn own(store: &dyn Store, person: &str, id: &str) -> Result<Item> {
    let part = store
        .item(id)?
        .ok_or_else(|| Error::NotFound(format!("part '{id}'")))?;
    match &part.part_of {
        Some(o) if o.layer == person => Ok(part),
        Some(o) => Err(Error::Invalid(format!(
            "'{id}' was made by '{}': only its maker changes it, a provider's part by running again",
            o.layer
        ))),
        None => Err(Error::Invalid(format!("'{id}' is not a part"))),
    }
}

/// Changes the title or the slice of a part `person` made.
///
/// # Errors
///
/// `NotFound` for an unknown part; `Invalid` for a part `person` did not make or a selector [`check`] refuses.
pub fn edit(
    store: &mut dyn Store,
    providers: &Providers,
    person: &str,
    id: &str,
    title: Option<&str>,
    selector: Option<Selector>,
) -> Result<Item> {
    let mut part = own(store, person, id)?;
    if let Some(title) = title {
        part.title = Some(title.to_string()).filter(|t| !t.is_empty());
    }
    if let Some(selector) = selector {
        let parent = part.parent.clone().unwrap_or_default();
        let whole = store
            .item(&parent)?
            .ok_or_else(|| Error::NotFound(format!("item '{parent}'")))?;
        let checked = check(providers, &whole, selector)?;
        if let Some(o) = part.part_of.as_mut() {
            o.selector = checked;
        }
    }
    store.put_item(&part)?;
    Ok(part)
}

/// Removes a part `person` made, with all that was said about it.
///
/// # Errors
///
/// `NotFound` for an unknown part; `Invalid` for a part `person` did not make.
pub fn delete(store: &mut dyn Store, person: &str, id: &str) -> Result<()> {
    own(store, person, id)?;
    store.remove_item(id)
}
