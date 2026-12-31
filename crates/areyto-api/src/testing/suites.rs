//! One contract suite per kind. A suite calls every slot a provider offers and reports each rule it breaks; it never
//! panics on a provider's answer, so a test can assert which check failed.

use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use std::sync::Mutex;

use guatiao::library::ProviderError;
use guatiao::{FromValue, Map, ToValue};

mod output;
pub use output::{OutputProbe, output};

use super::mocks::MockStream;
use super::read_all;
use crate::kinds::content_type::PageItem;
use crate::kinds::play_target::{Command, Input, PlayRequest, SessionState};
use crate::kinds::source::Entry;
use crate::models::{ItemRecord, ItemRef};
use crate::place::Point;
use crate::shape::Shape;
use crate::{
    ByteStream, ContentType, Converter, EnrichInput, Enricher, Geocoder, Metadata, PlayEvents,
    PlayTarget, Source, SourceAccess, Tiles, Vocabulary, error, formats, names, needs,
};

/// One rule a provider broke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The rule, in words: what a test matches on.
    pub check: String,
    /// What the provider did instead.
    pub detail: String,
}

/// What a suite found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    failures: Vec<Failure>,
}

impl Report {
    /// Whether the provider kept every rule.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// The rules it broke, in the order they were checked.
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }

    /// Panics, listing every broken rule, unless the provider kept them all.
    #[track_caller]
    pub fn assert_ok(&self) {
        if !self.is_ok() {
            let lines: Vec<String> = self
                .failures
                .iter()
                .map(|f| format!("  {}: {}", f.check, f.detail))
                .collect();
            panic!("the provider breaks its contract:\n{}", lines.join("\n"));
        }
    }

    fn fail(&mut self, check: &str, detail: impl Into<String>) {
        self.failures.push(Failure {
            check: check.to_string(),
            detail: detail.into(),
        });
    }

    fn check(&mut self, ok: bool, check: &str, detail: impl FnOnce() -> String) {
        if !ok {
            self.fail(check, detail());
        }
    }

    /// The answer, or a failure naming the slot.
    fn answer<T>(&mut self, slot: &str, result: Result<T, ProviderError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) => {
                self.fail(&format!("{slot} answers"), format!("{e:?}"));
                None
            }
        }
    }

    /// The answer of an optional slot: `None` when it is not offered, a failure for any other error.
    fn optional<T>(&mut self, slot: &str, result: Result<T, ProviderError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) if error::is_unsupported(&e) => None,
            Err(e) => {
                self.fail(
                    &format!("{slot} answers or is not offered"),
                    format!("{e:?}"),
                );
                None
            }
        }
    }

    /// A model crosses as a Guatiao value and back unchanged.
    fn crosses<T: ToValue + FromValue + PartialEq + core::fmt::Debug>(
        &mut self,
        what: &str,
        model: &T,
    ) {
        let check = format!("{what} crosses as a value");
        match model.to_value() {
            Err(e) => self.fail(&check, format!("not written: {e:?}")),
            Ok(value) => match T::from_value(&value) {
                Err(e) => self.fail(&check, format!("not read back: {e:?}")),
                Ok(back) => self.check(back == *model, &check, || format!("read back as {back:?}")),
            },
        }
    }

    fn shape(&mut self, check: &str, of: &str, shape: &Shape) {
        let notices = shape.check();
        self.check(notices.is_empty(), check, || format!("{of}: {notices:?}"));
    }
}

/// Whether `id` is a lowercase word, as every id that crosses is.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-/".contains(c))
}

/// Names that repeat.
fn repeats<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = BTreeSet::new();
    ids.into_iter().filter(|id| !seen.insert(*id)).collect()
}

/// Walks a paged listing until its cursor is absent, failing if a cursor comes back.
fn walk<T>(
    report: &mut Report,
    slot: &str,
    mut page: impl FnMut(&str) -> Result<(Vec<T>, Option<String>), ProviderError>,
) -> Vec<T> {
    let mut all = Vec::new();
    let mut cursor = String::new();
    let mut seen = BTreeSet::new();
    loop {
        let Some((items, next)) = report.answer(slot, page(&cursor)) else {
            return all;
        };
        all.extend(items);
        match next {
            None => return all,
            Some(next) => {
                if !seen.insert(next.clone()) {
                    report.fail(
                        &format!("{slot} paging ends"),
                        format!("the cursor '{next}' came back"),
                    );
                    return all;
                }
                cursor = next;
            }
        }
    }
}

/// The content type suite. `probes` are entries the type should and should not recognise.
pub fn content_type(
    provider: &dyn ContentType,
    probes: &[crate::kinds::content_type::Probe],
) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        is_id(&info.id),
        "the content type's id is a lowercase word",
        || info.id.clone(),
    );
    r.check(
        !info.item_kinds.is_empty(),
        "the content type describes an item kind",
        String::new,
    );
    let kinds: Vec<&str> = info.item_kinds.iter().map(|k| k.id.as_str()).collect();
    let twice = repeats(kinds.iter().copied());
    r.check(twice.is_empty(), "each item kind is described once", || {
        format!("{twice:?}")
    });
    for kind in &info.item_kinds {
        r.check(
            is_id(&kind.id),
            "an item kind's id is a lowercase word",
            || kind.id.clone(),
        );
        r.shape(
            "every item kind has a shape the core presents",
            &kind.id,
            &kind.shape,
        );
        if let Some(parent) = &kind.parent {
            r.check(
                kinds.contains(&parent.as_str()),
                "an item kind's parent is a described item kind",
                || format!("{} names {parent}", kind.id),
            );
        }
        if let Some(card) = &kind.card {
            r.check(!card.is_empty(), "an item kind's card is a word", || {
                kind.id.clone()
            });
        }
        for def in &kind.selectors {
            r.check(
                is_id(&def.kind),
                "a declared selector's kind is a lowercase word",
                || format!("{}: {}", kind.id, def.kind),
            );
            r.check(
                !def.examples.is_empty(),
                "a declared selector gives an example",
                || format!("{}: {}", kind.id, def.kind),
            );
            for example in &def.examples {
                let asked = crate::facets::Selector {
                    kind: def.kind.clone(),
                    value: example.clone(),
                };
                let Some(plain) = r.answer(
                    "check_selector",
                    provider.check_selector(kind.id.clone(), asked),
                ) else {
                    continue;
                };
                r.check(
                    plain.kind == def.kind,
                    "a checked selector keeps its kind",
                    || format!("{}: {example} became {}", kind.id, plain.kind),
                );
                let again = provider.check_selector(kind.id.clone(), plain.clone());
                r.check(
                    again.as_ref().ok() == Some(&plain),
                    "a checked selector checks again to itself",
                    || {
                        format!(
                            "{}: {example} became {} then {again:?}",
                            kind.id, plain.value
                        )
                    },
                );
            }
        }
        let twice = repeats(kind.selectors.iter().map(|d| d.kind.as_str()));
        r.check(
            twice.is_empty(),
            "each selector kind is declared once per item kind",
            || format!("{}: {twice:?}", kind.id),
        );
    }
    let mut recognised = 0;
    for probe in probes {
        let Some(recognition) = r.answer("recognise", provider.recognise(probe.clone())) else {
            continue;
        };
        r.crosses("recognise", &recognition);
        r.check(
            recognition.confidence <= 100,
            "confidence is 0 to 100",
            || format!("{}: {}", probe.name, recognition.confidence),
        );
        if recognition.confidence == 0 {
            continue;
        }
        recognised += 1;
        r.check(
            kinds.contains(&recognition.item_kind.as_str()),
            "a recognised item kind is one the type describes",
            || format!("{}: {}", probe.name, recognition.item_kind),
        );
        if let Some(shape) = &recognition.shape {
            r.shape(
                "a recognised shape is one the core presents",
                &probe.name,
                shape,
            );
        }
        let record = ItemRecord {
            id: probe.key.clone(),
            content_type: info.id.clone(),
            item_kind: recognition.item_kind.clone(),
            ..ItemRecord::default()
        };
        match record.to_map() {
            Ok(map) => {
                r.answer("icon", provider.icon(&map));
            }
            Err(e) => r.fail("an item record is a map", format!("{e:?}")),
        }
        if let Some(head) = &probe.head {
            let mut stream = MockStream::new(head.as_ref().to_vec());
            if let Some(probed) = r.optional("probe", provider.probe(&mut stream)) {
                r.crosses("probe", &probed);
                if let Some(shape) = &probed.shape {
                    r.shape(
                        "a probed shape is one the core presents",
                        &probe.name,
                        shape,
                    );
                }
            }
        }
    }
    r.check(
        recognised > 0,
        "the content type recognises one of the probes",
        || format!("{} probes", probes.len()),
    );
    r
}

/// The suite of a content type's page details, over items of it. A type that lays out no page passes.
pub fn page(provider: &dyn ContentType, items: &[PageItem]) -> Report {
    let mut r = Report::default();
    for item in items {
        let Some(page) = r.optional("page", provider.page(item.clone())) else {
            continue;
        };
        r.crosses("page", &page);
        let id = &item.item.id;
        r.check(
            page.badges.iter().all(|b| !b.is_empty()),
            "a badge says something",
            || format!("{id}: {:?}", page.badges),
        );
        for section in &page.sections {
            r.check(
                !section.title.is_empty() && !section.lines.is_empty(),
                "a section of a page has a title and a line",
                || format!("{id}: {section:?}"),
            );
            r.check(
                section
                    .lines
                    .iter()
                    .all(|l| !l.label.is_empty() && !l.text.is_empty()),
                "a line of a page has a label and says something",
                || format!("{id}: {section:?}"),
            );
        }
        r.check(
            provider.page(item.clone()).as_ref().ok() == Some(&page),
            "an item's page is the same asked again",
            || id.clone(),
        );
    }
    r
}

/// The source suite. It writes only when a capability offers it, under the key `areyto-suite/`.
pub fn source(provider: &dyn Source) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        is_id(&info.scheme),
        "the scheme is a lowercase word",
        || info.scheme.clone(),
    );
    let offers = |c: &str| info.capabilities.iter().any(|x| x == c);
    let entries: Vec<Entry> = walk(&mut r, "list", |cursor| {
        provider.list(cursor).map(|p| (p.entries, p.next))
    });
    let twice = repeats(entries.iter().map(|e| e.key.as_str()));
    r.check(twice.is_empty(), "a listing names each key once", || {
        format!("{twice:?}")
    });
    for entry in &entries {
        r.crosses("an entry", entry);
        r.check(!entry.stamp.is_empty(), "every entry has a stamp", || {
            entry.key.clone()
        });
        if entry.dir {
            continue;
        }
        if let Some(mut stream) = r.answer("open", provider.open(&entry.key, 0))
            && let Some(bytes) = r.answer("read", read_all(&mut *stream))
        {
            if let Some(size) = entry.size {
                r.check(
                    bytes.len() as u64 == size,
                    "an entry's size is the bytes it opens to",
                    || format!("{}: listed {size}, read {}", entry.key, bytes.len()),
                );
            }
            if offers(names::capability::SEEK) && bytes.len() > 1 {
                let half = (bytes.len() / 2) as u64;
                if let Some(at) = r.answer("seek", stream.seek(half)) {
                    r.check(at == half, "seek moves to the offset asked", || {
                        format!("{at} for {half}")
                    });
                    let rest = r
                        .answer("read after seek", read_all(&mut *stream))
                        .unwrap_or_default();
                    r.check(
                        rest == bytes[half as usize..],
                        "a read after seek continues there",
                        || entry.key.clone(),
                    );
                }
            }
        }
        if let Some(stat) = r.optional("stat", provider.stat(&entry.key)) {
            r.check(
                stat.stamp == entry.stamp,
                "stat agrees with the listing",
                || entry.key.clone(),
            );
        }
    }
    if offers(names::capability::CHANGES) {
        r.answer("changes", provider.changes(""));
    }
    let key = "areyto-suite/probe.bin";
    let bytes = b"areyto contract suite".to_vec();
    if offers(names::capability::WRITE) {
        r.answer("write", provider.write(key, &bytes));
        let back = provider.open(key, 0).and_then(|mut s| read_all(&mut *s));
        let back = r.answer("open after write", back).unwrap_or_default();
        r.check(back == bytes, "what write stored opens again", || {
            format!("{} bytes", back.len())
        });
    }
    if offers(names::capability::CREATE) {
        if let Some(mut sink) = r.answer("create", provider.create(key, bytes.len() as i64)) {
            r.answer("ByteSink::write", sink.write(&bytes));
            if let Some(stored) = r.answer("ByteSink::finish", sink.finish()) {
                r.check(stored.key == key, "finish answers the stored entry", || {
                    stored.key.clone()
                });
            }
            let back = provider.open(key, 0).and_then(|mut s| read_all(&mut *s));
            let back = r.answer("open after create", back).unwrap_or_default();
            r.check(back == bytes, "what create stored opens again", || {
                format!("{} bytes", back.len())
            });
        }
        if let Some(mut sink) = r.answer("create", provider.create("areyto-suite/aborted.bin", -1))
        {
            r.answer("ByteSink::write", sink.write(&bytes));
            r.answer("ByteSink::abort", sink.abort());
            r.check(
                provider.open("areyto-suite/aborted.bin", 0).is_err(),
                "abort leaves nothing behind",
                String::new,
            );
        }
    }
    if offers(names::capability::REMOVE)
        && (offers(names::capability::WRITE) || offers(names::capability::CREATE))
    {
        r.answer("remove", provider.remove(key));
        r.check(
            provider.open(key, 0).is_err(),
            "a removed entry does not open",
            String::new,
        );
    }
    r
}

/// The metadata suite, for one item, reading through `at`.
pub fn metadata(provider: &dyn Metadata, item: &ItemRef, at: &mut dyn SourceAccess) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        is_id(&info.id),
        "the provider's id is a lowercase word",
        || info.id.clone(),
    );
    r.check(
        is_id(&info.location),
        "the location is a lowercase word",
        || info.location.clone(),
    );
    let Some(candidates) = r.answer("find", provider.find(item.clone(), at)) else {
        return r;
    };
    r.check(
        !candidates.is_empty(),
        "find names metadata for the item the test gave",
        || item.id.clone(),
    );
    for candidate in &candidates {
        r.crosses("a candidate", candidate);
        r.check(
            candidate.confidence <= 100,
            "confidence is 0 to 100",
            || candidate.key.clone(),
        );
        let Some(record) = r.answer("read", provider.read(item.clone(), &candidate.key, at)) else {
            continue;
        };
        r.crosses("a record", &record);
        if info.writes {
            r.answer("write", provider.write(item.clone(), record.clone(), at));
            let again = r.answer(
                "read after write",
                provider.read(item.clone(), &candidate.key, at),
            );
            r.check(
                again.as_ref() == Some(&record),
                "what write stored reads back",
                || format!("{again:?}"),
            );
        }
    }
    r
}

/// The vocabulary suite.
pub fn vocabulary(provider: &dyn Vocabulary) -> Report {
    let mut r = Report::default();
    let Some(infos) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.check(
        !infos.is_empty(),
        "the provider describes a vocabulary",
        String::new,
    );
    for info in &infos {
        r.crosses("describe", info);
        r.check(
            is_id(&info.id),
            "a vocabulary's id is a lowercase word",
            || info.id.clone(),
        );
        let terms = walk(&mut r, "terms", |cursor| {
            provider.terms(&info.id, cursor).map(|p| (p.terms, p.next))
        });
        let ids: Vec<&str> = terms.iter().map(|t| t.id.as_str()).collect();
        let twice = repeats(ids.iter().copied());
        r.check(
            twice.is_empty(),
            "a vocabulary names each term once",
            || format!("{twice:?}"),
        );
        for term in &terms {
            if let Some(parent) = &term.parent {
                r.check(info.hierarchical, "only a hierarchy has parents", || {
                    term.id.clone()
                });
                r.check(
                    ids.contains(&parent.as_str()),
                    "a term's parent is a term",
                    || term.id.clone(),
                );
            }
        }
        if let Some(first) = terms.first() {
            let found = r.optional(
                "lookup",
                provider.lookup(&info.id, &first.label.to_uppercase()),
            );
            if let Some(found) = found {
                r.check(
                    found.iter().any(|t| t.id == first.id),
                    "lookup finds a term by its label, any case",
                    || first.label.clone(),
                );
            }
        }
    }
    r
}

/// The enricher suite, for one job over `input`.
pub fn enricher(provider: &dyn Enricher, input: &mut dyn EnrichInput) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        is_id(&info.id),
        "the enricher's id is a lowercase word",
        || info.id.clone(),
    );
    let format = info.input.split_once('/').is_some_and(|(kind, sub)| {
        [kind, sub]
            .iter()
            .all(|part| !part.is_empty() && !part.contains('*'))
    });
    r.check(
        format || [names::input::RECORD, names::input::BYTES].contains(&info.input.as_str()),
        "the input is `record`, `bytes` or one format",
        || info.input.clone(),
    );
    r.check(
        is_id(&info.when),
        "when it runs is a lowercase word",
        || info.when.clone(),
    );
    let produces: Vec<&str> = info.produces.iter().map(|f| f.id.as_str()).collect();
    let item = match input.record().and_then(|map| {
        ItemRecord::from_map(&map)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))
    }) {
        Ok(record) => ItemRef {
            id: record.id,
            ..ItemRef::default()
        },
        Err(e) => {
            r.fail("the input's record is an item record", format!("{e:?}"));
            ItemRef::default()
        }
    };
    let job = crate::kinds::enricher::Job {
        id: "suite".to_string(),
        item,
        device: names::compute::CPU.to_string(),
        options: Map::new(),
        selector: None,
    };
    let Some(found) = r.answer("enrich", provider.enrich(job, input)) else {
        return r;
    };
    r.crosses("an enrichment", &found);
    let source = names::source::of(names::source::ENRICHER, &info.id);
    for value in &found.facets {
        r.check(
            produces.contains(&value.facet.as_str()),
            "a value is of a facet the enricher produces",
            || value.facet.clone(),
        );
        r.check(
            value.source == source,
            "a value names the enricher as its source",
            || value.source.clone(),
        );
        r.check(
            value.confidence.is_none_or(|c| c <= 100),
            "confidence is 0 to 100",
            || value.facet.clone(),
        );
    }
    if let Some(s) = &found.sensitivity {
        r.check(
            names::sensitivity::ALL.contains(&s.level.as_str()),
            "a sensitivity level is known",
            || s.level.clone(),
        );
    }
    r
}

/// The converter suite, over `sample` bytes in `format`: every edge that takes `format` is run.
pub fn converter(provider: &dyn Converter, format: &str, sample: &[u8]) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        !info.edges.is_empty(),
        "the converter has an edge",
        String::new,
    );
    let twice = repeats(info.edges.iter().map(|e| e.id.as_str()));
    r.check(twice.is_empty(), "each edge is described once", || {
        format!("{twice:?}")
    });
    let mut ran = 0;
    for edge in &info.edges {
        r.check(
            edge.cost.ratio >= 0.0 && edge.cost.cpu >= 0.0,
            "an edge's cost is not negative",
            || edge.id.clone(),
        );
        if !formats::matches(&edge.from, format) {
            continue;
        }
        ran += 1;
        let input = MockStream::new(sample.to_vec()).into_object();
        let Some(mut output) = r.answer("open", provider.open(&edge.id, input, Map::new())) else {
            continue;
        };
        r.answer("read the output", read_all(&mut *output));
        r.optional(
            "predict",
            provider.predict(&edge.id, &mut MockStream::new(sample.to_vec())),
        );
    }
    r.check(ran > 0, "an edge takes the sample's format", || {
        format.to_string()
    });
    let input = MockStream::new(sample.to_vec()).into_object();
    r.check(
        provider
            .open("areyto-suite-no-such-edge", input, Map::new())
            .is_err(),
        "an unknown edge is refused",
        || "it opened".to_string(),
    );
    r
}

/// The geocoder suite.
pub fn geocoder(provider: &dyn Geocoder) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    let points = vec![
        Point {
            lat: 18.4655,
            lon: -66.1057,
            alt: None,
        },
        Point {
            lat: 0.0,
            lon: 0.0,
            alt: None,
        },
    ];
    if let Some(names) = r.answer("reverse", provider.reverse(points.clone())) {
        r.check(
            names.len() == points.len(),
            "reverse names each point, in order",
            || format!("{} names for {} points", names.len(), points.len()),
        );
    }
    r.optional("search", provider.search("a"));
    r
}

/// The tiles suite.
pub fn tiles(provider: &dyn Tiles) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        info.min_zoom <= info.max_zoom,
        "the zooms are in order",
        || format!("{}..{}", info.min_zoom, info.max_zoom),
    );
    r.check(
        !info.attribution.is_empty(),
        "the tiles name their attribution",
        String::new,
    );
    if let Some(tile) = r.answer("tile", provider.tile(info.min_zoom, 0, 0)) {
        r.check(
            !tile.bytes.as_ref().is_empty(),
            "a tile has bytes",
            String::new,
        );
        r.check(
            formats::matches(&info.format, &tile.mime),
            "a tile is in the format described",
            || tile.mime.clone(),
        );
        if let Some(fresh) = r.answer("fresh_tile", provider.fresh_tile(info.min_zoom, 0, 0)) {
            r.check(fresh.image == tile, "a fresh tile is the tile", || {
                fresh.image.mime.clone()
            });
        }
    }
    r
}

/// What a play session told its host, as lines: `state <state>`, `progress <done>/<of>`, `ended`,
/// `failed <reason>`. Clones share one log.
#[derive(Debug, Clone, Default)]
pub struct EventLog(Arc<Mutex<Vec<String>>>);

impl EventLog {
    fn push(&self, event: String) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event);
        }
    }

    /// The lines so far, in order.
    pub fn events(&self) -> Vec<String> {
        self.0.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

impl PlayEvents for EventLog {
    fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError> {
        self.push(format!("state {}", state.state));
        Ok(())
    }

    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError> {
        self.push(format!("progress {done}/{of}"));
        Ok(())
    }

    fn ended(&mut self) -> Result<(), ProviderError> {
        self.push("ended".to_string());
        Ok(())
    }

    fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
        self.push(format!("failed {reason}"));
        Ok(())
    }
}

/// The play target suite, for one item record (as [`ItemRecord::to_map`] writes it).
pub fn play_target(provider: &dyn PlayTarget, item: &Map) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    r.crosses("describe", &info);
    r.check(
        is_id(&info.id),
        "the target's id is a lowercase word",
        || info.id.clone(),
    );
    r.check(is_id(&info.mode), "the mode is a lowercase word", || {
        info.mode.clone()
    });
    r.check(
        is_id(&info.runs_in),
        "where it runs is a lowercase word",
        || info.runs_in.clone(),
    );
    r.check(
        !info.right.is_empty(),
        "the target names the right it requires",
        String::new,
    );
    let unknown: Vec<&String> = info.needs.iter().filter(|n| !needs::is_known(n)).collect();
    r.check(
        unknown.is_empty(),
        "the target's needs are from the closed list",
        || format!("{unknown:?}"),
    );
    if info.mode == names::mode::RENDER {
        r.check(
            info.output.is_some(),
            "a render target says what it draws into",
            String::new,
        );
    }
    let Some(destinations) = r.answer("destinations", provider.destinations()) else {
        return r;
    };
    for destination in &destinations {
        r.crosses("a destination", destination);
    }
    let destination = destinations
        .first()
        .map(|d| d.id.clone())
        .unwrap_or_default();
    let Some(fit) = r.answer("fit", provider.fit(item, &destination)) else {
        return r;
    };
    r.crosses("fit", &fit);
    let record = match ItemRecord::from_map(item) {
        Ok(record) => record,
        Err(e) => {
            r.fail("the item the test gave is an item record", format!("{e:?}"));
            return r;
        }
    };
    let Some(ask) = &fit.ask else {
        r.check(
            fit.reason.is_some(),
            "a target that does not fit says why",
            String::new,
        );
        return r;
    };
    let format = record
        .format
        .filter(|format| {
            ask.takes
                .iter()
                .any(|take| crate::formats::matches(&take.format, format))
        })
        .or_else(|| ask.takes.first().map(|take| take.format.clone()))
        .unwrap_or_default();
    let request = PlayRequest {
        item: ItemRef {
            id: record.id.clone(),
            ..ItemRef::default()
        },
        destination,
        input: Input {
            url: format!("areyto-suite://{}", record.id),
            expires_s: None,
        },
        format,
        ..PlayRequest::default()
    };
    let log = EventLog::default();
    let Some(mut session) = r.answer("open", provider.open(request, log.clone().into_object()))
    else {
        return r;
    };
    if let Some(state) = r.answer("PlaySession::state", session.state()) {
        r.crosses("a session state", &state);
        r.check(
            is_id(&state.state),
            "a session's state is a lowercase word",
            || state.state.clone(),
        );
    }
    if let Err(e) = session.command(Command::new("areyto-suite-no-such-command")) {
        r.check(
            error::is_unsupported(&e),
            "an unknown command is unsupported",
            || format!("{e:?}"),
        );
    } else {
        r.fail("an unknown command is unsupported", "it was accepted");
    }
    drop(session);
    r
}
