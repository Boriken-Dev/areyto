//! Scanning a library: list each source, diff by `(source, key, stamp)`, recognise what is new or changed, shape and
//! group it, read its technical facts, pair its metadata and resolve its icon. Each step is idempotent, and a
//! provider's failure is a notice on the report, never the end of the scan.

use alloc::collections::{BTreeMap, BTreeSet};
use core::cmp::Reverse;

use areyto_api::guatiao::{Alloc, FromValue, Map, MergeMode, ToValue};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Recognition};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::kinds::source::Entry;
use areyto_api::models::{GroupKey, Notice, Record};
use areyto_api::shape::{Shape, structure, temporality};
use areyto_api::{ContentType, error, names};

use crate::access::{HEAD, read_up_to, walk};
use crate::icon::{IconChain, resolve};
use crate::library::Library;
use crate::model::{Item, SourceRef};
use crate::pair::{self, link_state};
use crate::registry::{Providers, Registered, RegisteredSource};
use crate::store::{EntryRow, LayerWrite, Store};
use crate::{Error, Result};

/// What a scan did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanReport {
    /// Items made from new entries, and the parts of new or changed ones.
    pub new: Vec<String>,
    /// Items whose entries changed.
    pub changed: Vec<String>,
    /// Entries unchanged since the last scan: not recognised again.
    pub unchanged: usize,
    /// Entries no longer listed: marked gone, their items kept.
    pub gone: usize,
    /// Entries no enabled type recognised.
    pub unrecognised: usize,
    /// Containers made.
    pub containers: Vec<String>,
    /// What went wrong or was decided on the way.
    pub notices: Vec<Notice>,
}

type TypeEntry = Registered<dyn ContentType, ContentTypeInfo>;

/// Scans `library`'s sources into `store`.
///
/// # Errors
///
/// When the store fails, or the library names a source not registered.
pub fn scan(store: &mut dyn Store, providers: &Providers, library: &Library) -> Result<ScanReport> {
    let mut report = ScanReport::default();
    for source_id in &library.sources {
        let source = providers
            .source(source_id)
            .ok_or_else(|| Error::NotFound(format!("source '{source_id}'")))?;
        let listed = match walk(&*source.provider) {
            Ok(listed) => listed,
            Err(e) => {
                report
                    .notices
                    .push(Notice::warning(source_id, format!("listing failed: {e}")));
                continue;
            }
        };
        let known: BTreeMap<String, EntryRow> = store
            .entries(source_id)?
            .into_iter()
            .map(|e| (e.key.clone(), e))
            .collect();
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
            if previous.is_some_and(|p| p.stamp == entry.stamp && p.gone.is_none()) {
                report.unchanged += 1;
                continue;
            }
            let earlier = previous.and_then(|p| p.item.clone());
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
        let now = now();
        for (key, mut row) in known {
            if !seen.contains(&key) && row.gone.is_none() {
                row.gone = Some(now);
                store.put_entry(&row)?;
                report.gone += 1;
            }
        }
    }
    Ok(report)
}

/// The folder part of a source key: everything before its last `/`.
fn folder_of(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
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
    // A probe that failed says nothing: the type's layer and parts from before stay.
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
        }
        Err(e) if error::is_unsupported(&e) => {}
        Err(e) => {
            probe_failed = true;
            report
                .notices
                .push(Notice::warning(&entry.key, format!("probing failed: {e}")));
        }
    }
    let parent = match &recognition.group {
        Some(group) => Some(container(store, library, t, group, report)?),
        None => None,
    };
    let previous = store.item(&id)?;
    let item = Item {
        id: id.clone(),
        content_type: t.info.id.clone(),
        item_kind: kind.id.clone(),
        shape,
        title: previous.and_then(|p| p.title),
        library: Some(library.id.clone()),
        parent,
        part_of: None,
        source: Some(SourceRef {
            source: source_id.to_string(),
            key: entry.key.clone(),
            stamp: entry.stamp.clone(),
        }),
        format: entry
            .mime
            .clone()
            .or_else(|| t.info.formats.first().cloned()),
        hash: None,
        icon: None,
        positions: recognition.positions,
    };
    store.put_item(&item)?;
    let layer = names::source::of(names::source::TYPE, &t.info.id);
    if !probe_failed {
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
    report
        .notices
        .extend(pair::pair(store, providers, library, &item)?);
    // Its parts, from the probe or a paired record, are new or changed with it: their enrichers run again.
    report
        .new
        .extend(store.parts(&id)?.into_iter().map(|p| p.id));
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
    if store.item(&id)?.is_some() {
        return Ok(id);
    }
    let kind = t.info.item_kinds.iter().find(|k| k.id == group.kind);
    let mut item = Item {
        title: Some(group.title.clone()),
        library: Some(library.id.clone()),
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
