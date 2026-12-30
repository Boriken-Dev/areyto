//! Scanning a library: list each source, diff by `(source, key, stamp)`, recognise what is new or changed, shape and
//! group it, read its technical facts, pair its metadata and resolve its icon. Each step is idempotent, and a
//! provider's failure is a notice on the report, never the end of the scan.
//!
//! An unchanged entry is read again when a provider covering it declares a newer `reader_version` than the source's
//! entries were last read with ([`READERS`]), or when the scan is [`full`](ScanOptions::full).

use alloc::collections::{BTreeMap, BTreeSet};
use core::cmp::Reverse;

use areyto_api::facets::id as facet_id;
use areyto_api::guatiao::{Alloc, FromValue, Map, MergeMode, Schema, ToValue};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Recognition};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::kinds::metadata::MetadataInfo;
use areyto_api::kinds::source::Entry;
use areyto_api::models::{GroupKey, Notice, Record};
use areyto_api::shape::{Shape, structure, temporality};
use areyto_api::{ContentType, error, names};

use crate::access::{HEAD, read_up_to, walk_telling};
use crate::icon::{IconChain, resolve};
use crate::library::{self, Library};
use crate::model::{Item, SourceRef, Visibility};
use crate::pair::{self, link_state};
use crate::registry::{Providers, Registered, RegisteredSource};
use crate::store::{EntryRow, LayerWrite, Store, facets_given};
use crate::{Error, Result};

/// The most names a notice about many gives.
const NAMED: usize = 5;

/// What a scan did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanReport {
    /// Items made from new entries, and their parts.
    pub new: Vec<String>,
    /// Items whose entries changed, and their parts.
    pub changed: Vec<String>,
    /// Entries unchanged since the last scan, whose readers are unchanged too: not read again.
    pub unchanged: usize,
    /// The items of those entries, which a metadata provider set up since has not been asked about
    /// ([`crate::lookup::queue_unasked`]).
    pub kept: Vec<String>,
    /// Entries no longer listed: marked gone, their items kept.
    pub gone: usize,
    /// Entries no enabled type recognised.
    pub unrecognised: usize,
    /// Containers made.
    pub containers: Vec<String>,
    /// What went wrong or was decided on the way.
    pub notices: Vec<Notice>,
}

/// How a scan reads, as an operator asks for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct ScanOptions {
    /// Reads every entry again, unchanged ones included, as if each had changed, and takes a source that lists no file
    /// at its word.
    #[map(default)]
    pub full: bool,
}

/// The settings family a scan keeps, under each source's id, the reader versions its entries were last read with
/// ([`Readers`]).
pub const READERS: &str = "scan_readers";

/// The reader versions a source's entries were last read with: per layer (`type:<id>`, `metadata:<id>`), the highest
/// version a scan of the source declared. A layer not listed was read at version 0.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Readers {
    /// By layer.
    #[map(default)]
    pub layers: Vec<ReaderSeen>,
}

/// One layer's reader version in [`Readers`].
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ReaderSeen {
    /// `type:<id>` or `metadata:<id>`.
    pub layer: String,
    /// Its `reader_version`.
    pub version: u32,
}

impl Readers {
    /// The version `layer` was read at: 0 when it is not listed.
    pub fn version(&self, layer: &str) -> u32 {
        self.layers
            .iter()
            .find(|r| r.layer == layer)
            .map_or(0, |r| r.version)
    }

    /// These readers with each of `current` raised to its version where that is higher; none is lowered, so a node
    /// declaring an older reader leaves the record as a newer one wrote it.
    fn raised(&self, current: &[Reader<'_>]) -> Readers {
        let mut layers: BTreeMap<&str, u32> = self
            .layers
            .iter()
            .map(|r| (r.layer.as_str(), r.version))
            .collect();
        for reader in current {
            let kept = layers.entry(reader.layer.as_str()).or_default();
            *kept = (*kept).max(reader.version);
        }
        Readers {
            layers: layers
                .into_iter()
                .map(|(layer, version)| ReaderSeen {
                    layer: layer.to_string(),
                    version,
                })
                .collect(),
        }
    }
}

/// A provider that reads a library's entries, with the version it declares.
struct Reader<'p> {
    layer: String,
    version: u32,
    covers: Covers<'p>,
}

/// Which entries a reader covers.
enum Covers<'p> {
    /// A type: entries its name hints match (every entry when it has none) and those whose item it made.
    Type(&'p ContentTypeInfo),
    /// A metadata provider: entries whose item is of a type it covers.
    Metadata(&'p MetadataInfo),
}

/// The readers of `library`'s entries that declare a version: its enabled types and the metadata providers its
/// profile ranks. One asked by lookups reads no entry: setting it up, or a newer version of it, reads no file again
/// ([`crate::lookup::queue_unasked`] asks it).
fn readers<'p>(providers: &'p Providers, library: &Library) -> Vec<Reader<'p>> {
    let types = providers
        .content_types
        .iter()
        .filter(|t| library.enables(&t.info.id))
        .filter_map(|t| {
            Some(Reader {
                layer: names::source::of(names::source::TYPE, &t.info.id),
                version: t.info.reader_version?,
                covers: Covers::Type(&t.info),
            })
        });
    let metadata = providers
        .metadata
        .iter()
        .filter(|m| {
            !pair::deferred(&m.info)
                && library
                    .metadata
                    .rank(&m.info.id, &m.info.location)
                    .is_some()
        })
        .filter_map(|m| {
            Some(Reader {
                layer: names::source::of(names::source::METADATA, &m.info.id),
                version: m.info.reader_version?,
                covers: Covers::Metadata(&m.info),
            })
        });
    types.chain(metadata).collect()
}

/// The readers `source`'s entries were last read with; an unreadable record counts as none, so every declared
/// reader reads its entries again and the record is written anew.
fn readers_seen(store: &dyn Store, source: &str) -> Result<Readers> {
    Ok(store
        .setting(READERS, source)?
        .and_then(|v| Readers::from_value(&v).ok())
        .unwrap_or_default())
}

/// Whether an unchanged entry, of item `item`, is covered by one of the readers that `moved`.
fn read_again(
    store: &dyn Store,
    moved: &[&Reader<'_>],
    entry: &Entry,
    item: Option<&str>,
) -> Result<bool> {
    // The item's content type, read once and only when a reader needs it.
    let mut found: Option<Option<String>> = None;
    let mut content_type = |store: &dyn Store| -> Result<Option<String>> {
        if found.is_none() {
            let of = match item {
                Some(id) => store.item(id)?.map(|i| i.content_type),
                None => None,
            };
            found = Some(of);
        }
        Ok(found.clone().flatten())
    };
    for reader in moved {
        let covered = match reader.covers {
            Covers::Type(t) => {
                t.name_hints.is_empty()
                    || t.name_hints.iter().any(|h| glob(h, &entry.name))
                    || content_type(store)?.is_some_and(|c| c == t.id)
            }
            Covers::Metadata(m) => content_type(store)?.is_some_and(|c| pair::covers(m, &c)),
        };
        if covered {
            return Ok(true);
        }
    }
    Ok(false)
}

fn info(subject: &str, text: String) -> Notice {
    Notice {
        level: names::level::INFO.to_string(),
        subject: Some(subject.to_string()),
        text,
    }
}

type TypeEntry = Registered<dyn ContentType, ContentTypeInfo>;

/// Scans `library`'s sources into `store`: [`scan_with`] and the default options.
///
/// # Errors
///
/// When the store fails, or the library names a source not registered.
pub fn scan(store: &mut dyn Store, providers: &Providers, library: &Library) -> Result<ScanReport> {
    scan_with(store, providers, library, &ScanOptions::default())
}

/// Scans `library`'s sources into `store`. A new, changed or returning entry is read; so is an unchanged one when the
/// scan is `full`, or when a type or metadata provider covering it declares a `reader_version` above the one the
/// source's entries were last read with. A source listed whole has the versions of its readers recorded
/// ([`READERS`]), each raised and never lowered: a node declaring an older reader reads nothing again.
///
/// # Errors
///
/// When the store fails, or the library names a source not registered.
pub fn scan_with(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    options: &ScanOptions,
) -> Result<ScanReport> {
    let mut report = ScanReport::default();
    let current = readers(providers, library);
    // Containers are filled only where a source says something: a library whose sources say nothing scans as before.
    let says = library
        .sources
        .iter()
        .any(|s| !providers.said(s).is_empty());
    let mut touched = BTreeSet::new();
    for source_id in &library.sources {
        let source = providers
            .source(source_id)
            .ok_or_else(|| Error::NotFound(format!("source '{source_id}'")))?;
        let mut skipped = BTreeSet::new();
        let listed = match walk_telling(&*source.provider, &mut skipped) {
            Ok(listed) => listed,
            Err(e) => {
                report
                    .notices
                    .push(Notice::warning(source_id, format!("listing failed: {e}")));
                continue;
            }
        };
        if !skipped.is_empty() {
            let some: Vec<&str> = skipped.iter().take(NAMED).map(String::as_str).collect();
            report.notices.push(Notice::warning(
                source_id,
                format!(
                    "{} names are not UTF-8 text and were passed over: {}{}",
                    skipped.len(),
                    some.join(", "),
                    if skipped.len() > NAMED { ", …" } else { "" }
                ),
            ));
        }
        let known: BTreeMap<String, EntryRow> = store
            .entries(source_id)?
            .into_iter()
            .map(|e| (e.key.clone(), e))
            .collect();
        // A disk not mounted lists as an empty folder: taken at its word, every file would be read again once it is back.
        let standing = known.values().filter(|e| e.gone.is_none()).count();
        if standing > 0 && !options.full && listed.iter().all(|e| e.dir) {
            report.notices.push(Notice::warning(
                source_id,
                format!("lists no files now: its {standing} are kept as they are unless the scan is full"),
            ));
            continue;
        }
        let seen_readers = readers_seen(store, source_id)?;
        let moved: Vec<&Reader<'_>> = current
            .iter()
            .filter(|r| r.version > seen_readers.version(&r.layer))
            .collect();
        // A source scanned for the first time has nothing to read again.
        let told = if known.is_empty() {
            &[][..]
        } else {
            &moved[..]
        };
        for reader in told {
            report.notices.push(info(
                source_id,
                format!(
                    "'{}' reads at version {}, this source's entries at {}: those it covers are read again",
                    reader.layer,
                    reader.version,
                    seen_readers.version(&reader.layer)
                ),
            ));
        }
        let mut folders: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for entry in listed.iter().filter(|e| !e.dir) {
            folders
                .entry(folder_of(&entry.key))
                .or_default()
                .push(entry.name.clone());
        }
        let mut seen = BTreeSet::new();
        for entry in listed.iter().filter(|e| !e.dir) {
            let siblings: Vec<String> = folders
                .get(folder_of(&entry.key))
                .into_iter()
                .flatten()
                .filter(|name| **name != entry.name)
                .cloned()
                .collect();
            seen.insert(entry.key.clone());
            let previous = known.get(&entry.key);
            if let Some(p) = previous
                && p.stamp == entry.stamp
                && p.gone.is_none()
                && !options.full
                && !read_again(&*store, &moved, entry, p.item.as_deref())?
            {
                report.unchanged += 1;
                report.kept.extend(p.item.clone());
                continue;
            }
            let earlier = previous.and_then(|p| p.item.clone());
            if says
                && let Some(before) = earlier.as_deref()
                && let Some(was) = store.item(before)?
            {
                touched.extend(was.parent);
            }
            let item = index(
                store,
                providers,
                library,
                source_id,
                source,
                entry,
                &siblings,
                earlier.as_deref(),
                &mut report,
            )?;
            if let Some(id) = &item {
                library::mark(store, providers, source_id, id)?;
                if says && let Some(now) = store.item(id)? {
                    touched.extend(now.parent);
                }
            }
            store.put_entry(&EntryRow {
                source: source_id.clone(),
                key: entry.key.clone(),
                stamp: entry.stamp.clone(),
                item: item.clone(),
                gone: None,
            })?;
            match (item, earlier) {
                (None, _) => report.unrecognised += 1,
                (Some(id), Some(_)) => report.changed.push(id),
                (Some(id), None) => report.new.push(id),
            }
        }
        let now = crate::nodes::now_ms() / 1000;
        for (key, mut row) in known {
            if !seen.contains(&key) && row.gone.is_none() {
                row.gone = Some(now);
                store.put_entry(&row)?;
                report.gone += 1;
            }
        }
        let raised = seen_readers.raised(&current);
        if raised != seen_readers {
            store.put_setting(READERS, source_id, &raised.to_value()?)?;
        }
    }
    // A set whose last item was read as something else goes, then the set it was in.
    loop {
        let empty = store.empty_groups(&library.id)?;
        if empty.is_empty() {
            break;
        }
        for id in &empty {
            store.remove_item(id)?;
        }
        report.containers.retain(|id| !empty.contains(id));
    }
    if says {
        let above = library::above(&*store, touched)?;
        library::fill(store, providers, &above)?;
    }
    Ok(report)
}

/// The folder part of a source key: everything before its last `/`.
fn folder_of(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Whether `name` matches `pattern`: `*` is any run of characters, `?` any one; case is ignored.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// `base` with what `over` says laid on top: nested detail merges, a list is replaced.
///
/// # Errors
///
/// When either shape cannot be converted.
pub fn refine(base: &Shape, over: Option<&Shape>) -> Result<Shape> {
    let Some(over) = over else {
        return Ok(base.clone());
    };
    let merged = MergeMode::Substitute
        .merge(&base.to_value()?, &over.to_value()?, Alloc::rust())
        .map_err(|e| Error::Value(format!("{e:?}")))?;
    Ok(Shape::from_value(&merged)?)
}

/// The type that recognises `entry` best, asking every enabled type whose name hints match it (a type with none is
/// always asked). The highest confidence wins, then the higher priority, then the type's id; a tie in confidence is a
/// notice naming both.
fn recognise<'p>(
    providers: &'p Providers,
    library: &Library,
    source: &RegisteredSource,
    entry: &Entry,
    siblings: &[String],
    notices: &mut Vec<Notice>,
) -> Option<(&'p TypeEntry, Recognition)> {
    let asked: Vec<(&TypeEntry, bool)> = providers
        .content_types
        .iter()
        .filter(|t| library.enables(&t.info.id))
        .filter_map(|t| {
            let hints = &t.info.name_hints;
            if hints.is_empty() {
                Some((t, false))
            } else {
                hints
                    .iter()
                    .any(|h| glob(h, &entry.name))
                    .then_some((t, true))
            }
        })
        .collect();
    if asked.is_empty() {
        return None;
    }
    let head = if asked.iter().any(|(_, hinted)| *hinted) {
        match source.provider.open(&entry.key, 0) {
            Ok(mut stream) => read_up_to(&mut *stream, HEAD).ok(),
            Err(e) => {
                notices.push(Notice::warning(
                    &entry.key,
                    format!("could not read its head: {e}"),
                ));
                None
            }
        }
    } else {
        None
    };
    let probe = Probe {
        name: entry.name.clone(),
        key: entry.key.clone(),
        size: entry.size,
        mime: entry.mime.clone(),
        head: head.map(Into::into),
        siblings: siblings.to_vec(),
    };
    let mut answers: Vec<(&TypeEntry, Recognition)> = Vec::new();
    for (t, _) in asked {
        match t.provider.recognise(probe.clone()) {
            Ok(r) if r.confidence > 0 => answers.push((t, r)),
            Ok(_) => {}
            Err(e) => notices.push(Notice::warning(
                &entry.key,
                format!("type '{}' failed: {e}", t.info.id),
            )),
        }
    }
    answers.sort_by_key(|(t, r)| {
        (
            Reverse(r.confidence),
            Reverse(t.priority),
            t.info.id.clone(),
        )
    });
    if let [(first, a), (second, b), ..] = answers.as_slice()
        && a.confidence == b.confidence
    {
        notices.push(Notice::warning(
            &entry.key,
            format!(
                "types '{}' and '{}' both recognise it at {}; '{}' is used",
                first.info.id, second.info.id, a.confidence, first.info.id
            ),
        ));
    }
    answers.into_iter().next()
}

/// A file name without its extension, or whole when there is nothing else.
pub(crate) fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// Indexes one new or changed entry, answering its item's id, or `None` when nothing recognises it.
#[allow(clippy::too_many_arguments)]
fn index(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    source_id: &str,
    source: &RegisteredSource,
    entry: &Entry,
    siblings: &[String],
    earlier: Option<&str>,
    report: &mut ScanReport,
) -> Result<Option<String>> {
    let Some((t, recognition)) = recognise(
        providers,
        library,
        source,
        entry,
        siblings,
        &mut report.notices,
    ) else {
        return Ok(None);
    };
    let Some(kind) = t
        .info
        .item_kinds
        .iter()
        .find(|k| k.id == recognition.item_kind)
    else {
        report.notices.push(Notice::warning(
            &entry.key,
            format!(
                "type '{}' answered item kind '{}', which it does not describe",
                t.info.id, recognition.item_kind
            ),
        ));
        return Ok(None);
    };
    let mut shape = refine(&kind.shape, recognition.shape.as_ref())?;
    let id = earlier.map_or_else(
        || format!("{}:{source_id}:{}", library.id, entry.key),
        str::to_string,
    );
    let mut probed = Enrichment::default();
    // The probe's facts and own rows: the type layer's record.
    let mut facts = Record::default();
    // A probe that failed says nothing: the type's layer and parts from before stay, or its name alone speaks.
    let mut probe_failed = false;
    match source
        .provider
        .open(&entry.key, 0)
        .and_then(|mut stream| t.provider.probe(&mut *stream))
    {
        Ok(p) => {
            shape = refine(&shape, p.shape.as_ref())?;
            probed.facets = p.facets;
            probed.times = p.times;
            probed.parts = p.parts;
            facts.fields = p.facts;
            facts.own = p.own;
            report
                .notices
                .extend(p.notices.into_iter().map(|notice| Notice {
                    subject: Some(entry.key.clone()),
                    ..notice
                }));
        }
        Err(e) if error::is_unsupported(&e) => {}
        Err(e) => {
            probe_failed = true;
            report
                .notices
                .push(Notice::warning(&entry.key, format!("probing failed: {e}")));
        }
    }
    // What the name says: its title is a person's word for the file, so it stands over one in the bytes.
    let named = recognition.hints.get(facet_id::TITLE).cloned();
    let given = facets_given(&t.info.records, &facts.own);
    for hint in recognition.hints.iter() {
        let facet = hint.key();
        let read = facts.fields.get(facet).is_some() || given.contains(facet);
        if !read || (facet == facet_id::TITLE && !given.contains(facet)) {
            facts.fields.set(facet, hint.value().clone());
        }
    }
    let parent = match &recognition.group {
        Some(group) => Some(container(store, library, t, group, report)?),
        None => None,
    };
    let mut item = Item {
        id: id.clone(),
        content_type: t.info.id.clone(),
        item_kind: kind.id.clone(),
        shape,
        title: named
            .as_ref()
            .and_then(|v| <&str>::try_from(v).ok())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .or_else(|| Some(stem(&entry.name).to_string())),
        library: Some(library.id.clone()),
        parent,
        part_of: None,
        source: Some(SourceRef {
            source: source_id.to_string(),
            key: entry.key.clone(),
            stamp: entry.stamp.clone(),
        }),
        format: recognition
            .format
            .or_else(|| entry.mime.clone())
            .or_else(|| match t.info.formats.as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            }),
        hash: None,
        icon: None,
        positions: recognition.positions,
        art: Vec::new(),
        visibility: Visibility::default(),
        out_of_view: None,
    };
    store.put_item(&item)?;
    let layer = names::source::of(names::source::TYPE, &t.info.id);
    let kept = probe_failed && (facts.fields.is_empty() || store.record(&id, &layer)?.is_some());
    if !kept {
        let (parts, notices) = crate::parts::prepare(store, providers, &id, &layer, &probed.parts)?;
        report.notices.extend(notices);
        let write = LayerWrite {
            record: Some(facts),
            layer: probed,
            parts,
        };
        report
            .notices
            .extend(store.write_record(&id, &layer, &write)?.1);
    }
    if named.is_none()
        && let Some(read) = store
            .values(&id)?
            .into_iter()
            .find(|v| v.facet == facet_id::TITLE && v.source == layer)
        && let Ok(title) = <&str>::try_from(&read.value)
        && !title.is_empty()
    {
        item.title = Some(title.to_string());
        store.put_item(&item)?;
    }
    report
        .notices
        .extend(pair::pair(store, providers, library, &item)?);
    // Its parts, from the probe or a paired record, are new or changed with it: their enrichers run again.
    let parts = store.parts(&id)?.into_iter().map(|p| p.id);
    match earlier {
        Some(_) => report.changed.extend(parts),
        None => report.new.extend(parts),
    }
    let mut item = store.item(&id)?.unwrap_or(item);
    item.icon = Some(icon(
        store,
        providers,
        library,
        t,
        &item,
        kind.icon.clone(),
    )?);
    store.put_item(&item)?;
    Ok(Some(id))
}

/// The icon of `item`, from the most preferred metadata provider linked to it, then its type and kind.
fn icon(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    t: &TypeEntry,
    item: &Item,
    kind: Option<areyto_api::models::IconRef>,
) -> Result<areyto_api::models::IconRef> {
    let links = store.links(&item.id)?;
    let supplier = links
        .iter()
        .filter(|l| l.state == link_state::LINKED)
        .filter_map(|l| {
            let m = providers.metadata_provider(&l.provider)?;
            Some((library.metadata.rank(&m.info.id, &m.info.location)?, m))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, m)| {
            let layer = names::source::of(names::source::METADATA, &m.info.id);
            let map = store
                .record(&item.id, &layer)?
                .and_then(|record| record.to_value().ok())
                .and_then(|v| Map::try_from(v).ok());
            Ok::<_, Error>(map.map(|map| (&*m.provider, item.reference(), map)))
        })
        .transpose()?
        .flatten();
    let seen = crate::records::item_record(store, providers, library, item)?;
    let chain = IconChain {
        metadata: supplier,
        content_type: seen.to_map().ok().map(|m| (&*t.provider, m)),
        kind,
        ..IconChain::default()
    };
    Ok(resolve(&chain))
}

/// The container a group names, made the first time an item names it.
fn container(
    store: &mut dyn Store,
    library: &Library,
    t: &TypeEntry,
    group: &GroupKey,
    report: &mut ScanReport,
) -> Result<String> {
    let id = format!(
        "{}:group:{}:{}:{}",
        library.id, t.info.id, group.kind, group.key
    );
    let parent = match &group.within {
        Some(outer) => {
            let outer = GroupKey {
                kind: outer.kind.clone(),
                key: outer.key.clone(),
                title: outer.title.clone(),
                ..GroupKey::default()
            };
            Some(container(store, library, t, &outer, report)?)
        }
        None => None,
    };
    if let Some(mut made) = store.item(&id)? {
        // One an older scan made on its own is put in its outer group now.
        if parent.is_some() && made.parent != parent {
            made.parent = parent;
            store.put_item(&made)?;
        }
        return Ok(id);
    }
    let kind = t.info.item_kinds.iter().find(|k| k.id == group.kind);
    let mut item = Item {
        title: Some(group.title.clone()),
        library: Some(library.id.clone()),
        parent,
        ..Item::new(
            &id,
            &t.info.id,
            &group.kind,
            kind.map_or_else(
                || Shape::new(temporality::STATIC, structure::CONTAINER),
                |k| k.shape.clone(),
            ),
        )
    };
    let chain = IconChain {
        content_type: item.record().to_map().ok().map(|m| (&*t.provider, m)),
        kind: kind.and_then(|k| k.icon.clone()),
        ..IconChain::default()
    };
    item.icon = Some(resolve(&chain));
    store.put_item(&item)?;
    report.containers.push(id.clone());
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn globs() {
        assert!(glob("*.mock", "a.mock"));
        assert!(glob("*.MOCK", "Show.Mock"));
        assert!(!glob("*.mock", "a.mock.meta"));
        assert!(glob("s??e*.mkv", "s01e02.mkv"));
        assert!(glob("*", ""));
        assert!(!glob("a*b", "ac"));
    }
}
