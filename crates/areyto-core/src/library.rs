//! A library: sources scanned together, the types enabled in them, and how they are paired; what a source says of all
//! it holds, and how a library or a source it names is taken out of the catalog.

use alloc::collections::{BTreeMap, BTreeSet};

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::{FromValue, Schema, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;

use crate::model::Item;
use crate::profile::MetadataProfile;
use crate::query::{Query, Term, field, op, visibility};
use crate::registry::Providers;
use crate::store::{EntryRow, Store};
use crate::{Error, Result};

/// A library.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Library {
    /// Its id, the first part of its items' ids.
    pub id: String,
    /// What to show.
    #[map(default)]
    pub name: String,
    /// The ids of its sources in the registry.
    pub sources: Vec<String>,
    /// The content types enabled; empty enables every registered type.
    #[map(default)]
    pub content_types: Vec<String>,
    /// How its items are paired with metadata.
    #[map(default)]
    pub metadata: MetadataProfile,
    /// Its settings.
    #[map(default)]
    pub settings: LibrarySettings,
}

impl Library {
    /// A library over `sources` with every type enabled and the default profile and settings.
    pub fn new(id: &str, sources: &[&str]) -> Library {
        Library {
            id: id.to_string(),
            name: id.to_string(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            ..Library::default()
        }
    }

    /// Whether the content type `id` is enabled.
    pub fn enables(&self, id: &str) -> bool {
        self.content_types.is_empty() || self.content_types.iter().any(|t| t == id)
    }
}

/// A library's settings.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct LibrarySettings {
    /// Whether a person's edits are written back to the metadata providers that write.
    #[map(default)]
    pub write_metadata: bool,
    /// How long after a scan of it ended it is scanned again unasked, in seconds; 0 for never.
    #[map(default = LibrarySettings::SCAN_EVERY_S)]
    pub scan_every_s: u64,
}

impl LibrarySettings {
    /// The default [`scan_every_s`](LibrarySettings::scan_every_s): a day.
    pub const SCAN_EVERY_S: u64 = 24 * 3600;
    /// The least [`scan_every_s`](LibrarySettings::scan_every_s) but 0: five minutes.
    pub const LEAST_SCAN_EVERY_S: u64 = 5 * 60;
}

impl Default for LibrarySettings {
    fn default() -> LibrarySettings {
        LibrarySettings {
            write_metadata: false,
            scan_every_s: LibrarySettings::SCAN_EVERY_S,
        }
    }
}

/// A value a source says of everything it holds: each item read from it carries `value` for `facet`.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct SourceValue {
    /// The facet's id.
    pub facet: String,
    /// Its value, as text.
    pub value: String,
}

/// The layer a source's values are kept in on its items: `source:<id>`.
pub fn layer(source: &str) -> String {
    names::source::of(names::source::SOURCE, source)
}

/// How many items are read, written or removed at a time.
const BATCH: usize = 200;

/// Refuses values naming a facet no loaded provider fills and the core does not share, or empty.
///
/// # Errors
///
/// [`Error::Invalid`] naming the first such value.
pub fn check(providers: &Providers, values: &[SourceValue]) -> Result<()> {
    for v in values {
        if v.value.is_empty() {
            return Err(Error::Invalid(format!(
                "facet '{}' is given no value",
                v.facet
            )));
        }
        if !providers.knows_facet(&v.facet) {
            return Err(Error::Invalid(format!("'{}' names no facet", v.facet)));
        }
    }
    Ok(())
}

/// What [`say`] wrote: the items and containers whose source values changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Said {
    /// Items read from the source.
    pub items: usize,
    /// Containers above them.
    pub containers: usize,
}

/// Gives every item read from `source` the values `providers` holds for it ([`Providers::said`]), and the containers
/// above them those all their members' sources say. Reads no file: only the catalog. An item already carrying them
/// is not written again.
///
/// # Errors
///
/// When the store fails.
pub fn say(store: &mut dyn Store, providers: &Providers, source: &str) -> Result<Said> {
    let wanted = pairs(providers.said(source));
    let layer = layer(source);
    let ids: BTreeSet<String> = store
        .entries(source)?
        .into_iter()
        .filter_map(|e| e.item)
        .collect();
    let ids: Vec<String> = ids.into_iter().collect();
    let mut said = Said::default();
    let mut parents = BTreeSet::new();
    for batch in ids.chunks(BATCH) {
        let mut values = store.values_of(batch)?;
        for item in store.items(batch)? {
            if !read_from(&item, source) {
                continue;
            }
            let now = carried(values.remove(&item.id).unwrap_or_default(), &layer);
            if now != wanted {
                write(store, &item.id, &layer, &wanted)?;
                said.items += 1;
            }
            parents.extend(item.parent);
        }
    }
    let containers = above(&*store, parents)?;
    said.containers = fill(store, providers, &containers)?;
    Ok(said)
}

/// Whether `item` was read from `source` itself, not cut from a whole.
fn read_from(item: &Item, source: &str) -> bool {
    item.part_of.is_none() && item.source.as_ref().is_some_and(|s| s.source == source)
}

/// Whether `item` is a container: no bytes of its own, not a part.
fn is_container(item: &Item) -> bool {
    item.source.is_none() && item.part_of.is_none()
}

fn pairs(values: &[SourceValue]) -> BTreeSet<(String, String)> {
    values
        .iter()
        .map(|v| (v.facet.clone(), v.value.clone()))
        .collect()
}

/// The pairs of `values` written by `layer`.
fn carried(values: Vec<FacetValue>, layer: &str) -> BTreeSet<(String, String)> {
    values
        .into_iter()
        .filter(|v| v.source == layer)
        .filter_map(|v| {
            let text = <&str>::try_from(&v.value).ok()?.to_string();
            Some((v.facet, text))
        })
        .collect()
}

/// Replaces what `layer` says of `item` with `values`.
fn write(
    store: &mut dyn Store,
    item: &str,
    layer: &str,
    values: &BTreeSet<(String, String)>,
) -> Result<()> {
    let enrichment = Enrichment {
        facets: values
            .iter()
            .map(|(facet, value)| FacetValue {
                facet: facet.clone(),
                value: Value::from(value.as_str()),
                ..FacetValue::default()
            })
            .collect(),
        ..Enrichment::default()
    };
    store.write_layer(item, layer, &enrichment)
}

/// Gives `item`, just read from `source`, what `providers` says of the source; nothing when it says nothing.
pub(crate) fn mark(
    store: &mut dyn Store,
    providers: &Providers,
    source: &str,
    item: &str,
) -> Result<()> {
    let wanted = pairs(providers.said(source));
    if wanted.is_empty() {
        return Ok(());
    }
    write(store, item, &layer(source), &wanted)
}

/// The containers `parents` names and every container above them.
pub(crate) fn above(store: &dyn Store, parents: BTreeSet<String>) -> Result<BTreeSet<String>> {
    let mut all = BTreeSet::new();
    let mut next: Vec<String> = parents.into_iter().collect();
    while !next.is_empty() {
        let mut up = BTreeSet::new();
        for batch in next.chunks(BATCH) {
            for item in store.items(batch)? {
                if is_container(&item) && all.insert(item.id.clone()) {
                    up.extend(item.parent);
                }
            }
        }
        next = up.into_iter().filter(|p| !all.contains(p)).collect();
    }
    Ok(all)
}

/// Gives each of `containers` the values every item below it carries from its source, in the layer of the first of
/// those sources by id, and takes them from it when its items disagree. Answers how many were written.
pub(crate) fn fill(
    store: &mut dyn Store,
    providers: &Providers,
    containers: &BTreeSet<String>,
) -> Result<usize> {
    let mut written = 0;
    for id in containers {
        let Some(container) = store.item(id)? else {
            continue;
        };
        if !is_container(&container) {
            continue;
        }
        let mut sources = BTreeSet::new();
        let mut common: Option<BTreeSet<(String, String)>> = None;
        let mut below = vec![id.clone()];
        while let Some(at) = below.pop() {
            for member in store.members(&at)? {
                if member.part_of.is_some() {
                    continue;
                }
                match &member.source {
                    Some(from) => {
                        let said = pairs(providers.said(&from.source));
                        common = Some(match common {
                            Some(so_far) => so_far.intersection(&said).cloned().collect(),
                            None => said,
                        });
                        sources.insert(from.source.clone());
                    }
                    None => below.push(member.id),
                }
            }
        }
        let wanted = common.unwrap_or_default();
        let target = sources
            .first()
            .filter(|_| !wanted.is_empty())
            .map(|s| layer(s));
        let prefix = format!("{}:", names::source::SOURCE);
        let mut standing: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
        for v in store.values(id)? {
            if v.source.starts_with(&prefix)
                && let Ok(text) = <&str>::try_from(&v.value)
            {
                standing
                    .entry(v.source.clone())
                    .or_default()
                    .insert((v.facet.clone(), text.to_string()));
            }
        }
        for old in standing.keys() {
            if Some(old) != target.as_ref() {
                write(store, id, old, &BTreeSet::new())?;
                written += 1;
            }
        }
        if let Some(target) = target
            && standing.get(&target) != Some(&wanted)
        {
            write(store, id, &target, &wanted)?;
            written += 1;
        }
    }
    Ok(written)
}

/// What [`forget`] takes out of a library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone<'a> {
    /// All of it: every item, whichever made it.
    Library,
    /// What these sources' entries made, and the containers left empty.
    Sources(&'a [String]),
    /// The items whose file a scan found gone ([`missing`]), and the containers left empty.
    Missing,
}

/// An item whose file a scan found gone, or that no type reads any more.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Missing {
    /// The item's id.
    pub id: String,
    /// Its title, when known.
    pub title: Option<String>,
    /// The source its file was in.
    pub source: String,
    /// The file's key there.
    pub key: String,
    /// When a scan found it gone (Unix seconds).
    pub gone: i64,
}

/// The items of `library` whose own file a scan found gone or no type reads any more, by source and key; the parts cut
/// from one are not named, since they stand and go with it. A scan that is not full takes a source listing no file for
/// a disk that is not there, and finds nothing gone in it.
///
/// # Errors
///
/// When the store fails.
pub fn missing(store: &dyn Store, library: &Library) -> Result<Vec<Missing>> {
    let mut missing = Vec::new();
    for source in &library.sources {
        let gone: Vec<(String, String, i64)> = store
            .entries(source)?
            .into_iter()
            .filter_map(|e| Some((e.item?, e.key, e.gone?)))
            .collect();
        for batch in gone.chunks(BATCH) {
            let ids: Vec<String> = batch.iter().map(|(id, _, _)| id.clone()).collect();
            let items: BTreeMap<String, Item> = store
                .items(&ids)?
                .into_iter()
                .map(|i| (i.id.clone(), i))
                .collect();
            missing.extend(batch.iter().filter_map(|(id, key, gone)| {
                let item = items.get(id)?;
                let own = item
                    .source
                    .as_ref()
                    .is_some_and(|s| s.source == *source && s.key == *key);
                (own && item.part_of.is_none() && item.library.as_deref() == Some(&library.id))
                    .then(|| Missing {
                        id: id.clone(),
                        title: item.title.clone(),
                        source: source.clone(),
                        key: key.clone(),
                        gone: *gone,
                    })
            }));
        }
    }
    Ok(missing)
}

/// What [`forget`] removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Forgotten {
    /// Items, parts not counted (they go with their wholes).
    pub items: usize,
    /// Entries removed.
    pub entries: usize,
    /// Entries kept (another library's, or a missing file's), cleared so the next scan to see them reads them again.
    pub cleared: usize,
}

/// Takes `gone` out of `library`: its items, with all [`Store::remove_item`] takes with each, a batch at a time,
/// then the entries of the sources gone, removed when `shared` does not name the source (another library does) and
/// otherwise cleared where they lead to an item gone. With [`Gone::Sources`] and [`Gone::Missing`], the containers left
/// empty go and those above what went are filled again ([`say`]'s rule); with [`Gone::Missing`] every source's entries
/// are kept, those of the items gone cleared, so a file that comes back is a new item. The library's setting is the
/// caller's, written last, so a call cut off half-way is finished by making it again. Files are never touched.
///
/// # Errors
///
/// When the store fails.
pub fn forget(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    gone: Gone<'_>,
    shared: &[String],
) -> Result<Forgotten> {
    let everything = Query {
        all: vec![
            Term::new(field::LIBRARY, op::EQ, &library.id),
            Term::new(field::VISIBILITY, op::EQ, visibility::ANY),
        ],
        ..Query::default()
    };
    let sources: Vec<String> = match gone {
        Gone::Library | Gone::Missing => library.sources.clone(),
        Gone::Sources(sources) => sources.to_vec(),
    };
    let mut forgotten = Forgotten::default();
    let mut parents = BTreeSet::new();
    let ids = match gone {
        Gone::Library | Gone::Sources(_) => store.query(&everything)?.ids,
        Gone::Missing => missing(&*store, library)?
            .into_iter()
            .map(|m| m.id)
            .collect(),
    };
    for batch in ids.chunks(BATCH) {
        let going: Vec<Item> = store
            .items(batch)?
            .into_iter()
            .filter(|i| {
                i.part_of.is_none()
                    && i.source.as_ref().is_some_and(|s| match gone {
                        Gone::Library | Gone::Missing => true,
                        Gone::Sources(sources) => sources.contains(&s.source),
                    })
            })
            .collect();
        let going_ids: Vec<String> = going.iter().map(|i| i.id.clone()).collect();
        store.remove_items(&going_ids)?;
        forgotten.items += going_ids.len();
        parents.extend(going.into_iter().filter_map(|i| i.parent));
    }
    match gone {
        Gone::Library => {
            // What is left holds no file: containers, and what a person made in them.
            let rest = store.query(&everything)?.ids;
            for batch in rest.chunks(BATCH) {
                store.remove_items(batch)?;
                forgotten.items += batch.len();
            }
        }
        Gone::Sources(_) | Gone::Missing => {
            loop {
                let empty = store.empty_groups(&library.id)?;
                if empty.is_empty() {
                    break;
                }
                store.remove_items(&empty)?;
                forgotten.items += empty.len();
            }
            let containers = above(&*store, parents)?;
            fill(store, providers, &containers)?;
        }
    }
    for source in &sources {
        if gone == Gone::Missing || shared.contains(source) {
            // By what the catalog holds, not by what went now: a call cut off before this left entries leading to
            // items gone, which a scan would pass over as unchanged.
            for batch in store.entries(source)?.chunks(BATCH) {
                let led: Vec<String> = batch.iter().filter_map(|e| e.item.clone()).collect();
                let there: BTreeSet<String> =
                    store.items(&led)?.into_iter().map(|i| i.id).collect();
                for entry in batch {
                    if entry.item.as_ref().is_some_and(|i| !there.contains(i)) {
                        store.put_entry(&EntryRow {
                            stamp: String::new(),
                            item: None,
                            ..entry.clone()
                        })?;
                        forgotten.cleared += 1;
                    }
                }
            }
        } else {
            forgotten.entries += store.remove_entries(source)?;
        }
    }
    Ok(forgotten)
}
