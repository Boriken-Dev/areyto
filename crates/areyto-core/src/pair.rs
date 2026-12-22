//! Pairing items with metadata: candidates found and linked, records read and kept per provider (each layer written
//! whole, record, values and parts, in one transaction), merged in the profile's order with a person's edits on top,
//! and edits written back where the library allows.

use alloc::sync::Arc;

use areyto_api::guatiao::{FromValue, Schema, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::kinds::metadata::{Candidate, MetadataInfo};
use areyto_api::models::{Notice, Record};
use areyto_api::{Metadata, names};

use crate::access::Access;
use crate::library::Library;
use crate::merge::{Merged, merge};
use crate::model::Item;
use crate::registry::{Providers, Registered};
use crate::store::{LayerWrite, Store};
use crate::{Error, Result};

/// The states of a link.
pub mod link_state {
    /// Read and part of the merge.
    pub const LINKED: &str = "linked";
    /// Below the profile's `auto_accept`: waits for a person to choose.
    pub const PENDING: &str = "pending";
    /// A person said none of the candidates is the item: nothing is linked, and it is not searched again until a
    /// person asks.
    pub const DECLINED: &str = "declined";
    /// To be searched again when its lookup next runs: a person asked.
    pub const SEARCH: &str = "search";
}

/// Who chose a link no person chose.
pub const AUTO: &str = "auto";

/// An item linked, or waiting to be linked, to a metadata provider's candidate.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct MetaLink {
    /// The item.
    pub item: String,
    /// The metadata provider's id.
    pub provider: String,
    /// The candidate's key.
    pub key: String,
    /// The candidate's confidence, 0 to 100.
    pub confidence: u8,
    /// Who chose it: [`AUTO`] or a person (`person:<id>`).
    pub chosen_by: String,
    /// Whether a person locked it: a rescan keeps it.
    #[map(default)]
    pub locked: bool,
    /// One of [`link_state`].
    pub state: String,
    /// The `reader_version` of the provider when it found the link: a provider declaring a higher one searches again
    /// for a link no person chose.
    pub version: Option<u32>,
    /// What it found, best first: what a person chooses among.
    #[map(default)]
    pub candidates: Vec<Candidate>,
}

pub(crate) type MetadataEntry = Registered<dyn Metadata, MetadataInfo>;

/// Whether a metadata provider is asked about items of `content_type`.
pub(crate) fn covers(info: &MetadataInfo, content_type: &str) -> bool {
    info.content_types
        .iter()
        .any(|t| t == "*" || t == content_type)
}

/// Whether `info`'s provider is asked by lookup jobs ([`crate::lookup`]), off the scan: one that reaches a service
/// (location `online`) or another catalog (`remote`), which would make a scan wait on the network item by item.
pub fn deferred(info: &MetadataInfo) -> bool {
    info.location == names::location::ONLINE || info.location == names::location::REMOTE
}

/// The providers the profile uses for `item`'s type, most preferred first.
pub(crate) fn ranked<'p>(
    providers: &'p Providers,
    library: &Library,
    item: &Item,
) -> Vec<(usize, &'p MetadataEntry)> {
    let mut found: Vec<(usize, &MetadataEntry)> = providers
        .metadata
        .iter()
        .filter(|m| covers(&m.info, &item.content_type))
        .filter_map(|m| {
            library
                .metadata
                .rank(&m.info.id, &m.info.location)
                .map(|r| (r, m))
        })
        .collect();
    found.sort_by_key(|(rank, m)| (*rank, m.info.id.clone()));
    found
}

pub(crate) fn access(providers: &Providers, item: &Item, writable: bool) -> Result<Access> {
    let reference = item.source.as_ref().ok_or_else(|| {
        Error::Invalid(format!("'{}' has no source to read metadata from", item.id))
    })?;
    let source = providers
        .source(&reference.source)
        .ok_or_else(|| Error::NotFound(format!("source '{}'", reference.source)))?;
    Ok(Access::new(
        Arc::clone(&source.provider),
        source.info.clone(),
        writable,
    ))
}

pub(crate) fn layer_of(provider: &str) -> String {
    names::source::of(names::source::METADATA, provider)
}

/// `record` written whole as `layer`'s of `item`: its fields (the scalars as the layer's facet values), times, places
/// (named by the geocoder), own rows and, when `parts` is given, its parts, in one transaction.
pub(crate) fn write(
    store: &mut dyn Store,
    providers: &Providers,
    item: &str,
    layer: &str,
    record: Record,
    parts: bool,
) -> Result<Vec<Notice>> {
    let mut values = Enrichment {
        times: record.times.clone(),
        places: record.places.clone(),
        ..Enrichment::default()
    };
    crate::geocode::name_layer(providers, &mut values);
    let (prepared, mut notices) = if parts {
        crate::parts::prepare(store, providers, item, layer, &record.parts)?
    } else {
        (None, Vec::new())
    };
    let write = LayerWrite {
        record: Some(record),
        layer: values,
        parts: prepared,
    };
    notices.extend(store.write_record(item, layer, &write)?.1);
    Ok(notices)
}

/// Finds, links and reads `item`'s metadata, then merges it and names its pictures' roles. A provider that fails is a
/// notice; the rest go on.
///
/// # Errors
///
/// When the store fails, or the item has no source.
pub fn pair(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    item: &Item,
) -> Result<Vec<Notice>> {
    let mut notices = Vec::new();
    let reference = item.reference();
    let mut at = access(providers, item, false)?;
    let links = store.links(&item.id)?;
    for (_, metadata) in ranked(providers, library, item) {
        if deferred(&metadata.info) {
            continue;
        }
        let id = &metadata.info.id;
        let locked = links.iter().find(|l| l.provider == *id && l.locked);
        let chosen = match locked {
            Some(link) => Some(link.clone()),
            None => match metadata.provider.find(reference.clone(), &mut at) {
                Ok(candidates) => candidates
                    .into_iter()
                    .max_by_key(|c| c.confidence)
                    .map(|best| {
                        let accepted = best.confidence >= library.metadata.auto_accept;
                        MetaLink {
                            item: item.id.clone(),
                            provider: id.clone(),
                            key: best.key,
                            confidence: best.confidence,
                            chosen_by: AUTO.to_string(),
                            locked: false,
                            state: if accepted {
                                link_state::LINKED
                            } else {
                                link_state::PENDING
                            }
                            .to_string(),
                            ..MetaLink::default()
                        }
                    }),
                Err(e) => {
                    notices.push(Notice::warning(
                        &item.id,
                        format!("metadata '{id}' could not search: {e}"),
                    ));
                    continue;
                }
            },
        };
        let Some(link) = chosen else { continue };
        store.put_link(&link)?;
        if link.state != link_state::LINKED {
            continue;
        }
        match metadata
            .provider
            .read(reference.clone(), &link.key, &mut at)
        {
            Ok(record) => {
                notices.extend(write(
                    store,
                    providers,
                    &item.id,
                    &layer_of(id),
                    record,
                    true,
                )?);
            }
            Err(e) => notices.push(Notice::warning(
                &item.id,
                format!("metadata '{id}' could not read: {e}"),
            )),
        }
    }
    retitle(store, providers, library, &item.id)?;
    crate::art::refresh(store, providers, library, &item.id)?;
    Ok(notices)
}

/// `item`'s records merged: the profile's least preferred first, a person's edits last, so they win.
///
/// # Errors
///
/// When the store or the merge fails.
pub fn merged(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
) -> Result<Merged> {
    merge(&ordered(store, providers, library, item)?)
}

/// `item`'s metadata and person records, as [`merged`] layers them: the profile's least preferred first, a person's
/// last; a layer of a provider not registered or not in the profile is left out.
///
/// # Errors
///
/// When the store fails.
pub fn ordered(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
) -> Result<Vec<(String, Record)>> {
    let mut layers: Vec<(usize, String, Record)> = Vec::new();
    for (source, record) in store.records(item)? {
        let order = match source.split_once(':') {
            Some((names::source::METADATA, id)) => providers
                .metadata_provider(id)
                .and_then(|m| library.metadata.rank(id, &m.info.location))
                .map(|rank| usize::MAX / 2 - rank),
            Some((names::source::PERSON, _)) => Some(usize::MAX),
            _ => None,
        };
        if let Some(order) = order {
            layers.push((order, source, record));
        }
    }
    layers.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(layers.into_iter().map(|(_, s, r)| (s, r)).collect())
}

/// Sets `item`'s title from its merged record; when no layer of it names one (a match a person refused), the one its
/// content type's layer holds, its name's.
pub(crate) fn retitle(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
) -> Result<()> {
    let text = |fields: &areyto_api::guatiao::Map| {
        fields
            .get(areyto_api::facets::id::TITLE)
            .and_then(|v| <&str>::try_from(v).ok())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let mut title = text(&merged(store, providers, library, item)?.fields);
    let Some(mut stored) = store.item(item)? else {
        return Ok(());
    };
    if title.is_none() {
        let layer = names::source::of(names::source::TYPE, &stored.content_type);
        title = store.record(item, &layer)?.and_then(|r| text(&r.fields));
    }
    // Nothing names it: the file's name less its extension, as the scan called it.
    if title.is_none()
        && let Some(source) = &stored.source
    {
        let name = source.key.rsplit('/').next().unwrap_or(&source.key);
        title = Some(crate::scan::stem(name).to_string());
    }
    if title.is_some() && stored.title != title {
        stored.title = title;
        store.put_item(&stored)?;
    }
    Ok(())
}

/// A person (`person:<id>`) sets `item`'s `field`. The edit is the top layer of the merge and survives rescans; when
/// the library writes metadata it is written back through every provider in the profile that writes, and a refusal
/// is a notice.
///
/// # Errors
///
/// When the item is unknown or the store fails.
pub fn edit(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
    field: &str,
    value: Value,
    person: &str,
) -> Result<Vec<Notice>> {
    let stored = store
        .item(item)?
        .ok_or_else(|| Error::NotFound(format!("item '{item}'")))?;
    let mut record = store.record(item, person)?.unwrap_or_default();
    record.fields.set(field, value);
    // A person's parts are their own items, made and changed one by one ([`crate::parts::create`]).
    record.parts.clear();
    write(store, providers, item, person, record, false)?;
    retitle(store, providers, library, item)?;
    let mut notices = Vec::new();
    if !library.settings.write_metadata {
        return Ok(notices);
    }
    let whole = Record {
        fields: merged(store, providers, library, item)?.fields,
        ..Record::default()
    };
    let mut at = access(providers, &stored, true)?;
    for (_, metadata) in ranked(providers, library, &stored)
        .into_iter()
        .filter(|(_, m)| m.info.writes)
    {
        if let Err(e) = metadata
            .provider
            .write(stored.reference(), whole.clone(), &mut at)
        {
            notices.push(Notice::warning(
                item,
                format!("metadata '{}' did not write: {e}", metadata.info.id),
            ));
        }
    }
    Ok(notices)
}
