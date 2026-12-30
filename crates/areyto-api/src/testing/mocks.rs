//! A provider of every kind, in memory, for the suites' own tests and for the core's, and what a node lends an
//! output ([`MockLent`]).
//!
//! The mock content type is `mock`, for entries named `*.mock`, in the format [`formats::MOCK`]. Its item kinds cover
//! every structure: `mockstill` (a single), `mockbook` (a sequence read right to left), `mockclip` (a recorded
//! stream), and `mockset` (a container `show/<name>.mock` entries are grouped into).

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard};

use guatiao::library::{Object, ProviderError};
use guatiao::{List, Map, ToValue};

mod output;
pub use output::{MOCK_OUTLET, MockLent, MockOutput};

use super::read_all;
use crate::facets::{FacetDef, FacetValue, Selector, Sensitivity};
use crate::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Page, PageItem, PageLine, PageSection, Probe, Probed,
    Recognition, SelectorDef, Unit, UnitAsk,
};
use crate::kinds::converter::{ConverterInfo, Cost, Edge};
use crate::kinds::enricher::{EnricherInfo, Enrichment, FrameList, FrameSpec, Job};
use crate::kinds::geocoder::GeocoderInfo;
use crate::kinds::metadata::{Candidate, MetadataInfo, Written};
use crate::kinds::play_target::{
    Accepts, Command, Destination, Fit, PlayRequest, SessionState, TargetInfo,
};
use crate::kinds::source::{Entry, EntryPage, SourceInfo};
use crate::kinds::tiles::TilesInfo;
use crate::kinds::vocabulary::{Term, TermPage, VocabularyInfo};
use crate::models::{GroupKey, IconRef, Image, ItemRecord, ItemRef, Outer, Record};
use crate::place::{PlaceName, Point};
use crate::shape::{self, Position, SequenceShape, SetRef, Shape, StreamShape, Track};
use crate::{
    ByteSink, ByteStream, ContentType, Converter, EnrichInput, Enricher, Geocoder, Metadata,
    PlayEvents, PlaySession, PlayTarget, Source, SourceAccess, Tiles, Vocabulary, error, formats,
    names, needs,
};

/// The mock content type's id.
pub const MOCK_TYPE: &str = "mock";

/// Bytes in memory, as a stream that can seek.
#[derive(Debug, Clone, Default)]
pub struct MockStream {
    bytes: Vec<u8>,
    at: usize,
}

impl MockStream {
    /// A stream over `bytes`, at its start.
    pub fn new(bytes: Vec<u8>) -> MockStream {
        MockStream { bytes, at: 0 }
    }
}

impl ByteStream for MockStream {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(dst.len());
        dst[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        i64::try_from(self.bytes.len()).map_err(|_| error::internal("a size larger than i64"))
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.at = usize::try_from(offset)
            .map_err(|_| error::bad_value("an offset past usize"))?
            .min(self.bytes.len());
        Ok(self.at as u64)
    }
}

/// The mock content type.
#[derive(Debug, Clone, Default)]
pub struct MockContentType;

impl MockContentType {
    fn kind(id: &str, title: &str, card: &str, shape: Shape) -> ItemKindInfo {
        ItemKindInfo {
            id: id.to_string(),
            title: title.to_string(),
            icon: Some(IconRef::symbol(id)),
            card: Some(card.to_string()),
            shape,
            ..ItemKindInfo::default()
        }
    }

    /// Entries it recognises and one it does not.
    pub fn probes() -> Vec<Probe> {
        [
            "still.mock",
            "book.mock",
            "clip.mock",
            "show/s01e02.mock",
            "notes.txt",
        ]
        .into_iter()
        .map(|key| Probe {
            name: key.rsplit('/').next().unwrap_or(key).to_string(),
            key: key.to_string(),
            head: key
                .ends_with(".mock")
                .then(|| b"#title A mock\nbody".to_vec().into()),
            ..Probe::default()
        })
        .collect()
    }

    /// The record of an item of the kind `item_kind`, as a slot takes it.
    ///
    /// # Panics
    ///
    /// When `item_kind` is not one of the mock's.
    pub fn item(item_kind: &str) -> Map {
        let info = MockContentType
            .describe()
            .expect("the mock describes itself");
        let kind = info
            .item_kinds
            .into_iter()
            .find(|k| k.id == item_kind)
            .expect("a mock item kind");
        ItemRecord {
            id: format!("{item_kind}-1"),
            content_type: MOCK_TYPE.to_string(),
            item_kind: kind.id,
            format: Some(formats::MOCK.to_string()),
            shape: Some(kind.shape),
            ..ItemRecord::default()
        }
        .to_map()
        .expect("an item record is a map")
    }
}

impl ContentType for MockContentType {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let book = Shape {
            sequence: Some(SequenceShape {
                unit: shape::unit::PAGE.to_string(),
                layout: shape::layout::FIXED.to_string(),
                direction: shape::direction::RTL.to_string(),
                spreads: shape::spreads::PAIRS_AFTER_COVER.to_string(),
                ..SequenceShape::default()
            }),
            ..Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE)
        };
        let clip = Shape {
            stream: Some(StreamShape {
                tracks: vec![Track {
                    kind: shape::track::LINES.to_string(),
                    ..Track::default()
                }],
                clock: shape::clock::MEDIA.to_string(),
                ..StreamShape::default()
            }),
            ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
        };
        let mut clip_kind = Self::kind("mockclip", "Mock clip", names::card::WIDE, clip.clone());
        clip_kind.parent = Some("mockset".to_string());
        clip_kind.selectors = vec![SelectorDef {
            kind: names::selector::TIME.to_string(),
            title: "Time".to_string(),
            syntax: "START_MS-END_MS".to_string(),
            examples: vec!["0-1000".to_string(), "500-".to_string()],
        }];
        let mut scene = Self::kind("mockscene", "Mock scene", names::card::WIDE, clip);
        scene.parent = Some("mockclip".to_string());
        let mut book_kind = Self::kind("mockbook", "Mock book", names::card::PORTRAIT, book);
        book_kind.selectors = vec![SelectorDef {
            kind: names::selector::UNITS.to_string(),
            title: "Pages".to_string(),
            syntax: "FIRST-LAST".to_string(),
            examples: vec!["0-1".to_string()],
        }];
        Ok(ContentTypeInfo {
            id: MOCK_TYPE.to_string(),
            title: "Mock".to_string(),
            icon: Some(IconRef::symbol("mock")),
            item_kinds: vec![
                Self::kind(
                    "mockstill",
                    "Mock still",
                    names::card::SQUARE,
                    Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
                ),
                book_kind,
                clip_kind,
                scene,
                Self::kind(
                    "mockset",
                    "Mock set",
                    names::card::POSTER,
                    Shape::new(shape::temporality::STATIC, shape::structure::CONTAINER),
                ),
            ],
            formats: vec![formats::MOCK.to_string()],
            name_hints: vec!["*.mock".to_string()],
            unit_formats: vec![formats::MOCK.to_string()],
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let Some(stem) = probe.name.strip_suffix(".mock") else {
            return Ok(Recognition::not_mine());
        };
        let (folder, _) = probe.key.rsplit_once('/').unwrap_or_default();
        if !folder.is_empty() {
            // `<show>/s<season>e<episode>.mock`: an episode of a set; `<show>/<season>/...`: of a set within the
            // show's.
            let episode = stem
                .rsplit_once('e')
                .map(|(_, e)| e.trim_start_matches('0'))
                .unwrap_or_default();
            let group = GroupKey {
                kind: "mockset".to_string(),
                key: folder.to_lowercase(),
                title: folder.rsplit('/').next().unwrap_or(folder).to_string(),
                index: None,
                within: folder.split_once('/').map(|(show, _)| Outer {
                    kind: "mockset".to_string(),
                    key: show.to_lowercase(),
                    title: show.to_string(),
                }),
            };
            return Ok(Recognition {
                item_kind: "mockclip".to_string(),
                confidence: 90,
                positions: vec![Position {
                    set: SetRef {
                        group: Some(group.clone()),
                        ..SetRef::default()
                    },
                    axis: names::axis::EPISODE.to_string(),
                    index: episode.to_string(),
                    ..Position::default()
                }],
                group: Some(group),
                ..Recognition::default()
            });
        }
        let item_kind = match stem {
            "book" => "mockbook",
            "clip" => "mockclip",
            _ => "mockstill",
        };
        Ok(Recognition {
            item_kind: item_kind.to_string(),
            confidence: 90,
            ..Recognition::default()
        })
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item).map_err(|e| error::bad_value(&format!("{e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        let info = self.describe()?;
        let declared = info
            .item_kinds
            .iter()
            .find(|k| k.id == item_kind)
            .is_some_and(|k| k.selectors.iter().any(|d| d.kind == selector.kind));
        if !declared {
            return Err(error::bad_value(&format!(
                "a {item_kind} is not cut by '{}'",
                selector.kind
            )));
        }
        crate::selector::normalise(&selector)
    }

    /// Unit `n` of a mock book is a one-pixel PNG for each line of its bytes; a mock still is one such unit.
    fn unit(
        &self,
        item_kind: String,
        stream: &mut dyn ByteStream,
        ask: UnitAsk,
    ) -> Result<Unit, ProviderError> {
        let bytes = read_all(stream)?;
        let count = match item_kind.as_str() {
            "mockbook" => bytes.split(|b| *b == b'\n').count(),
            "mockstill" => 1,
            other => return Err(error::unsupported(&format!("a {other} has no units"))),
        };
        if ask.path.is_some() || ask.index as usize >= count {
            return Err(error::not_found(&format!("unit {} of {count}", ask.index)));
        }
        Ok(Unit {
            format: formats::PNG.to_string(),
            bytes: ONE_PIXEL_PNG.to_vec().into(),
            path: None,
            width: Some(1),
            height: Some(1),
        })
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let bytes = read_all(stream)?;
        let mut facts = Map::new();
        facts.set("bytes", value(&(bytes.len() as u64))?);
        if let Some(title) = title_of(&bytes) {
            facts.set(crate::facets::id::TITLE, title);
        }
        Ok(Probed {
            facts,
            ..Probed::default()
        })
    }

    /// One section of the item's facts, a line each, and its format as a badge.
    fn page(&self, item: PageItem) -> Result<Page, ProviderError> {
        let lines: Vec<PageLine> = (&item.item.facts)
            .into_iter()
            .map(|fact| PageLine {
                label: fact.key().to_string(),
                text: format!("{:?}", fact.value()),
            })
            .collect();
        let sections = (!lines.is_empty()).then(|| PageSection {
            title: "Facts".to_string(),
            lines,
        });
        Ok(Page {
            badges: item.item.format.into_iter().collect(),
            sections: sections.into_iter().collect(),
        })
    }
}

/// A PNG of one pixel.
const ONE_PIXEL_PNG: [u8; 67] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// A value of `v`, as an error the slot can answer.
fn value<T: ToValue>(v: &T) -> Result<guatiao::Value, ProviderError> {
    v.to_value().map_err(|e| error::internal(&format!("{e:?}")))
}

/// The mock format's title line, `#title <title>`.
fn title_of(bytes: &[u8]) -> Option<String> {
    let text = core::str::from_utf8(bytes).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("#title "))
        .map(str::to_string)
}

/// Files in memory: each key's bytes and its version, which is its stamp.
type Store = BTreeMap<String, (Vec<u8>, u64)>;

/// A store several handles share.
type Files = Arc<Mutex<Store>>;

fn lock(files: &Files) -> Result<MutexGuard<'_, Store>, ProviderError> {
    files
        .lock()
        .map_err(|_| error::internal("the mock's files were poisoned"))
}

fn entry_of(key: &str, bytes: &[u8], version: u64) -> Entry {
    let (parent, name) = key
        .rsplit_once('/')
        .map_or((None, key), |(p, n)| (Some(p.to_string()), n));
    Entry {
        key: key.to_string(),
        parent,
        name: name.to_string(),
        size: Some(bytes.len() as u64),
        stamp: format!("v{version}"),
        mime: key.ends_with(".mock").then(|| formats::MOCK.to_string()),
        ..Entry::default()
    }
}

/// A source in memory. Its listing is paged by `page`, so a test walks more than one page.
#[derive(Debug, Clone)]
pub struct MemorySource {
    files: Files,
    page: usize,
}

impl Default for MemorySource {
    fn default() -> Self {
        MemorySource {
            files: Files::default(),
            page: 2,
        }
    }
}

impl MemorySource {
    /// A source holding these files.
    pub fn with_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> MemorySource {
        let source = MemorySource::default();
        if let Ok(mut map) = source.files.lock() {
            for (key, bytes) in files {
                map.insert(key.to_string(), (bytes.to_vec(), 1));
            }
        }
        source
    }

    /// Its files, lent as a metadata provider sees them; writes are refused unless `writable`.
    pub fn access(&self, writable: bool) -> MemoryAccess {
        MemoryAccess {
            files: self.files.clone(),
            writable,
        }
    }

    /// The entry `key`, as an enricher's input.
    pub fn enrich_input(&self, key: &str) -> MemoryInput {
        MemoryInput {
            files: self.files.clone(),
            key: key.to_string(),
        }
    }

    fn store(&self, key: &str, bytes: Vec<u8>) -> Result<Entry, ProviderError> {
        let mut files = lock(&self.files)?;
        let version = files.get(key).map_or(1, |(_, v)| v + 1);
        let entry = entry_of(key, &bytes, version);
        files.insert(key.to_string(), (bytes, version));
        Ok(entry)
    }
}

impl Source for MemorySource {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Ok(SourceInfo {
            scheme: "memory".to_string(),
            capabilities: [
                names::capability::WRITE,
                names::capability::CREATE,
                names::capability::REMOVE,
                names::capability::SEEK,
            ]
            .map(str::to_string)
            .to_vec(),
        })
    }

    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        let start: usize = if cursor.is_empty() {
            0
        } else {
            cursor.parse().map_err(|_| error::bad_value(cursor))?
        };
        let files = lock(&self.files)?;
        let entries: Vec<Entry> = files
            .iter()
            .skip(start)
            .take(self.page)
            .map(|(k, (b, v))| entry_of(k, b, *v))
            .collect();
        let end = start + entries.len();
        Ok(EntryPage {
            entries,
            next: (end < files.len()).then(|| end.to_string()),
            ..EntryPage::default()
        })
    }

    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let bytes = lock(&self.files)?
            .get(key)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| error::not_found(key))?;
        let mut stream = MockStream::new(bytes);
        stream.seek(offset)?;
        Ok(stream.into_object())
    }

    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        lock(&self.files)?
            .get(key)
            .map(|(b, v)| entry_of(key, b, *v))
            .ok_or_else(|| error::not_found(key))
    }

    fn write(&self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.store(key, bytes.to_vec()).map(drop)
    }

    fn create(&self, key: &str, size_hint: i64) -> Result<Object<dyn ByteSink>, ProviderError> {
        let _ = size_hint;
        Ok(MemorySink {
            source: self.clone(),
            key: key.to_string(),
            bytes: Vec::new(),
        }
        .into_object())
    }

    fn remove(&self, key: &str) -> Result<(), ProviderError> {
        lock(&self.files)?
            .remove(key)
            .map(drop)
            .ok_or_else(|| error::not_found(key))
    }
}

/// A large object being written to a [`MemorySource`]: stored on `finish`, never before.
#[derive(Debug)]
pub struct MemorySink {
    source: MemorySource,
    key: String,
    bytes: Vec<u8>,
}

impl ByteSink for MemorySink {
    fn write(&mut self, src: &[u8]) -> Result<(), ProviderError> {
        self.bytes.extend_from_slice(src);
        Ok(())
    }

    fn finish(&mut self) -> Result<Entry, ProviderError> {
        self.source
            .store(&self.key, core::mem::take(&mut self.bytes))
    }

    fn abort(&mut self) -> Result<(), ProviderError> {
        self.bytes.clear();
        Ok(())
    }
}

/// A [`MemorySource`]'s files, lent for a call.
#[derive(Debug)]
pub struct MemoryAccess {
    files: Files,
    writable: bool,
}

impl SourceAccess for MemoryAccess {
    fn list_dir(&mut self, key: &str) -> Result<Vec<Entry>, ProviderError> {
        let files = lock(&self.files)?;
        Ok(files
            .iter()
            .map(|(k, (b, v))| entry_of(k, b, *v))
            .filter(|e| e.parent.as_deref().unwrap_or_default() == key)
            .collect())
    }

    fn stat(&mut self, key: &str) -> Result<Entry, ProviderError> {
        lock(&self.files)?
            .get(key)
            .map(|(b, v)| entry_of(key, b, *v))
            .ok_or_else(|| error::not_found(key))
    }

    fn read(&mut self, key: &str, offset: u64, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let files = lock(&self.files)?;
        let (bytes, _) = files.get(key).ok_or_else(|| error::not_found(key))?;
        let mut stream = MockStream::new(bytes.clone());
        stream.seek(offset)?;
        stream.read(dst)
    }

    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        if !self.writable {
            return Err(error::refused("writing is off for this library"));
        }
        let mut files = lock(&self.files)?;
        let version = files.get(key).map_or(1, |(_, v)| v + 1);
        files.insert(key.to_string(), (bytes.to_vec(), version));
        Ok(())
    }

    fn xattr(&mut self, key: &str) -> Result<Map, ProviderError> {
        let _ = key;
        Err(error::unsupported("the memory source has no attributes"))
    }

    fn set_xattr(&mut self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        let _ = (key, name, value);
        Err(error::unsupported("the memory source has no attributes"))
    }
}

/// Reads a whole entry through what the core lent.
fn read_entry(at: &mut dyn SourceAccess, key: &str) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = usize::try_from(at.read(key, out.len() as u64, &mut buf)?)
            .map_err(|_| error::internal("a negative read"))?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// An entry of a [`MemorySource`] as an enricher's input. It serves bytes only: no conversions, no frames.
#[derive(Debug)]
pub struct MemoryInput {
    files: Files,
    key: String,
}

impl EnrichInput for MemoryInput {
    fn record(&mut self) -> Result<Map, ProviderError> {
        ItemRecord {
            id: self.key.clone(),
            content_type: MOCK_TYPE.to_string(),
            item_kind: "mockstill".to_string(),
            format: Some(formats::MOCK.to_string()),
            ..ItemRecord::default()
        }
        .to_map()
        .map_err(|e| error::internal(&format!("{e:?}")))
    }

    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let bytes = lock(&self.files)?
            .get(&self.key)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| error::not_found(&self.key))?;
        let mut stream = MockStream::new(bytes);
        stream.seek(offset)?;
        Ok(stream.into_object())
    }

    fn convert(
        &mut self,
        format: &str,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = (format, options);
        Err(error::unsupported("the mock input converts nothing"))
    }

    fn frames(&mut self, spec: FrameSpec) -> Result<FrameList, ProviderError> {
        let _ = spec;
        Err(error::unsupported("the mock input has no frames"))
    }

    fn frame(&mut self, index: u32, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let _ = (index, dst);
        Err(error::unsupported("the mock input has no frames"))
    }

    fn progress(&mut self, done: f64) -> Result<bool, ProviderError> {
        let _ = done;
        Ok(true)
    }
}

/// Metadata in the mock format: embedded (the item's `#title` line) or a sidecar (`<key>.meta`, `name=value` lines).
#[derive(Debug, Clone)]
pub struct MockMetadata {
    sidecar: bool,
}

impl MockMetadata {
    /// The title line inside the item.
    pub fn embedded() -> MockMetadata {
        MockMetadata { sidecar: false }
    }

    /// A `.meta` file beside the item, which it also writes.
    pub fn sidecar() -> MockMetadata {
        MockMetadata { sidecar: true }
    }

    fn sidecar_of(item: &ItemRef) -> Result<String, ProviderError> {
        item.key
            .as_ref()
            .map(|k| format!("{k}.meta"))
            .ok_or_else(|| error::bad_value("an item with no key"))
    }
}

impl Metadata for MockMetadata {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        let (id, location) = if self.sidecar {
            ("mock-sidecar", names::location::SIDECAR)
        } else {
            ("mock-embedded", names::location::EMBEDDED)
        };
        Ok(MetadataInfo {
            id: id.to_string(),
            title: id.to_string(),
            content_types: vec![MOCK_TYPE.to_string()],
            location: location.to_string(),
            facets: vec![crate::facets::id::TITLE.to_string()],
            writes: self.sidecar,
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let key = if self.sidecar {
            Self::sidecar_of(&item)?
        } else {
            item.key
                .clone()
                .ok_or_else(|| error::bad_value("an item with no key"))?
        };
        match at.stat(&key) {
            Ok(_) => Ok(vec![Candidate {
                key: key.clone(),
                title: key,
                confidence: 100,
                ..Candidate::default()
            }]),
            Err(e) if e.status == guatiao::Status::GUATIAO_ERR_NOT_FOUND => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = item;
        let bytes = read_entry(at, key)?;
        let mut fields = Map::new();
        if self.sidecar {
            let text = core::str::from_utf8(&bytes)
                .map_err(|_| error::bad_value("a sidecar that is not UTF-8"))?;
            for (name, v) in text.lines().filter_map(|line| line.split_once('=')) {
                fields.set(name.trim(), v.trim());
            }
        } else if let Some(title) = title_of(&bytes) {
            fields.set(crate::facets::id::TITLE, title);
        }
        Ok(Record {
            fields,
            ..Record::default()
        })
    }

    fn write(
        &self,
        item: ItemRef,
        record: Record,
        at: &mut dyn SourceAccess,
    ) -> Result<Written, ProviderError> {
        if !self.sidecar {
            return Err(error::unsupported("the embedded mock does not write"));
        }
        let key = Self::sidecar_of(&item)?;
        let mut text = String::new();
        for field in record.fields.iter() {
            let v: &str = field
                .value()
                .try_into()
                .map_err(|_| error::bad_value("a sidecar holds text only"))?;
            text.push_str(&format!("{}={v}\n", field.key()));
        }
        at.write(&key, text.as_bytes())?;
        Ok(Written {
            keys: vec![key],
            ..Written::default()
        })
    }
}

/// A hierarchical vocabulary of three terms, paged one term at a time.
#[derive(Debug, Clone, Default)]
pub struct MockVocabulary;

impl MockVocabulary {
    const ID: &'static str = "mock.genre";

    fn all() -> Vec<Term> {
        let term = |id: &str, label: &str, parent: Option<&str>| Term {
            id: id.to_string(),
            label: label.to_string(),
            parent: parent.map(str::to_string),
            aliases: Vec::new(),
        };
        vec![
            term("story", "Story", None),
            term("story/comedy", "Comedy", Some("story")),
            term("story/drama", "Drama", Some("story")),
        ]
    }
}

impl Vocabulary for MockVocabulary {
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError> {
        Ok(vec![VocabularyInfo {
            id: Self::ID.to_string(),
            title: "Mock genres".to_string(),
            hierarchical: true,
            open: false,
            size: Some(Self::all().len() as u64),
        }])
    }

    fn terms(&self, id: &str, cursor: &str) -> Result<TermPage, ProviderError> {
        if id != Self::ID {
            return Err(error::not_found(id));
        }
        let all = Self::all();
        let at = if cursor.is_empty() {
            0
        } else {
            cursor.parse().map_err(|_| error::bad_value(cursor))?
        };
        let terms: Vec<Term> = all.get(at..at + 1).unwrap_or_default().to_vec();
        Ok(TermPage {
            next: (at + 1 < all.len()).then(|| (at + 1).to_string()),
            terms,
        })
    }

    fn lookup(&self, id: &str, text: &str) -> Result<Vec<Term>, ProviderError> {
        if id != Self::ID {
            return Err(error::not_found(id));
        }
        Ok(Self::all()
            .into_iter()
            .filter(|t| t.label.eq_ignore_ascii_case(text))
            .collect())
    }
}

/// An enricher that labels an item with its words, and marks it secret when one of them is `secret`.
#[derive(Debug, Clone, Default)]
pub struct MockEnricher;

impl Enricher for MockEnricher {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            id: "mock-words".to_string(),
            title: "Mock words".to_string(),
            produces: vec![FacetDef {
                id: crate::facets::id::LABELS.to_string(),
                title: "Labels".to_string(),
                value: names::value::TEXT.to_string(),
                multi: true,
                ..FacetDef::default()
            }],
            input: names::input::BYTES.to_string(),
            compute: vec![names::compute::CPU.to_string()],
            when: names::when::INGEST.to_string(),
            ..EnricherInfo::default()
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = job;
        let mut stream = input.open(0)?;
        let bytes = read_all(&mut *stream)?;
        let text = String::from_utf8_lossy(&bytes);
        let source = names::source::of(names::source::ENRICHER, "mock-words");
        let mut words: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        words.sort();
        words.dedup();
        let sensitivity = words.iter().any(|w| w == "secret").then(|| Sensitivity {
            level: names::sensitivity::SECRET.to_string(),
            reasons: vec!["credentials".to_string()],
            source: source.clone(),
        });
        let facets = words
            .into_iter()
            .map(|w| FacetValue {
                facet: crate::facets::id::LABELS.to_string(),
                value: w.as_str().into(),
                confidence: Some(50),
                source: source.clone(),
                ..FacetValue::default()
            })
            .collect();
        input.progress(1.0)?;
        Ok(Enrichment {
            facets,
            sensitivity,
            ..Enrichment::default()
        })
    }
}

/// A converter with two edges over the mock format: `upper` (to [`formats::MOCK_UPPER`]) and `redact` (replaces the
/// word `secret`).
#[derive(Debug, Clone, Default)]
pub struct MockConverter;

impl Converter for MockConverter {
    fn describe(&self) -> Result<ConverterInfo, ProviderError> {
        let edge = |id: &str, to: &str| Edge {
            id: id.to_string(),
            from: formats::MOCK.to_string(),
            to: to.to_string(),
            cost: Cost {
                cpu: 1.0,
                ratio: 1.0,
                latency_ms: 0,
            },
            streaming: true,
            ..Edge::default()
        };
        let mut redact = edge("redact", formats::MOCK);
        redact.removes = vec!["secret".to_string()];
        Ok(ConverterInfo {
            id: "mock-convert".to_string(),
            title: "Mock conversions".to_string(),
            edges: vec![edge("upper", formats::MOCK_UPPER), redact],
        })
    }

    fn open(
        &self,
        edge: &str,
        mut input: Object<dyn ByteStream>,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = options;
        let convert: fn(String) -> String = match edge {
            "upper" => |t| t.to_uppercase(),
            "redact" => |t| t.replace("secret", "******"),
            _ => return Err(error::not_found(edge)),
        };
        let bytes = read_all(&mut *input)?;
        let text =
            String::from_utf8(bytes).map_err(|_| error::bad_value("the mock format is UTF-8"))?;
        Ok(MockStream::new(convert(text).into_bytes()).into_object())
    }
}

/// A geocoder that names a point by its coordinates.
#[derive(Debug, Clone, Default)]
pub struct MockGeocoder;

impl Geocoder for MockGeocoder {
    fn describe(&self) -> Result<GeocoderInfo, ProviderError> {
        Ok(GeocoderInfo {
            id: "mock-geocoder".to_string(),
            title: "Mock geocoder".to_string(),
            offline: true,
            levels: vec!["label".to_string()],
            ..GeocoderInfo::default()
        })
    }

    fn reverse(&self, points: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError> {
        Ok(points
            .iter()
            .map(|p| PlaceName {
                label: Some(format!("{:.2}, {:.2}", p.lat, p.lon)),
                ..PlaceName::default()
            })
            .collect())
    }
}

/// A tile set whose tiles are their own coordinates as text.
#[derive(Debug, Clone, Default)]
pub struct MockTiles;

impl MockTiles {
    const FORMAT: &'static str = "text/x-mock-tile";
}

impl Tiles for MockTiles {
    fn describe(&self) -> Result<TilesInfo, ProviderError> {
        Ok(TilesInfo {
            id: "mock-tiles".to_string(),
            title: "Mock tiles".to_string(),
            format: Self::FORMAT.to_string(),
            min_zoom: 0,
            max_zoom: 2,
            attribution: "mock".to_string(),
            copyright: String::new(),
            offline: true,
        })
    }

    fn tile(&self, z: u8, x: u32, y: u32) -> Result<Image, ProviderError> {
        let side = 1u32
            .checked_shl(u32::from(z))
            .ok_or_else(|| error::not_found("zoom"))?;
        if z > self.describe()?.max_zoom || x >= side || y >= side {
            return Err(error::not_found(&format!("{z}/{x}/{y}")));
        }
        Ok(Image {
            mime: Self::FORMAT.to_string(),
            bytes: format!("{z}/{x}/{y}").into_bytes().into(),
        })
    }
}

/// A play target of one mode, for items of the mock type. It plays the mock format directly and asks for it
/// otherwise.
#[derive(Debug, Clone)]
pub struct MockTarget {
    mode: String,
}

impl MockTarget {
    /// A target of the mode `mode`: [`names::mode`].
    pub fn new(mode: &str) -> MockTarget {
        MockTarget {
            mode: mode.to_string(),
        }
    }

    /// What the mode does to the world, and the right it requires.
    fn needs_and_right(&self) -> (Vec<&'static str>, &'static str) {
        match self.mode.as_str() {
            names::mode::RENDER => (vec![needs::DISPLAY], names::right::PLAY),
            names::mode::CAST => (
                vec![needs::NET_CONNECT, needs::SENDS_CONTENT],
                names::right::CAST,
            ),
            names::mode::REPLAY => (vec![needs::NET_RAW], names::right::REPLAY),
            names::mode::STREAM => (
                vec![needs::NET_LISTEN, needs::SENDS_CONTENT],
                names::right::STREAM,
            ),
            _ => (vec![needs::FS_WRITE], names::right::EXPORT),
        }
    }
}

impl PlayTarget for MockTarget {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        let (needs, right) = self.needs_and_right();
        let render = self.mode == names::mode::RENDER;
        Ok(TargetInfo {
            id: format!("mock-{}", self.mode),
            title: format!("Mock {}", self.mode),
            mode: self.mode.clone(),
            runs_in: if render {
                names::runs_in::APP
            } else {
                names::runs_in::SERVER
            }
            .to_string(),
            accepts: vec![Accepts {
                content_types: vec![MOCK_TYPE.to_string()],
                ..Accepts::default()
            }],
            output: render.then(|| names::output::RECORDS.to_string()),
            needs: needs.into_iter().map(str::to_string).collect(),
            right: right.to_string(),
            ..TargetInfo::default()
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        if self.mode == names::mode::RENDER {
            return Ok(Vec::new());
        }
        Ok(vec![Destination {
            id: "mock-1".to_string(),
            name: "Mock destination".to_string(),
            kind: names::destination::TOOL.to_string(),
            ..Destination::default()
        }])
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let _ = destination;
        let record = ItemRecord::from_map(item).map_err(|e| error::bad_value(&format!("{e:?}")))?;
        if record.content_type != MOCK_TYPE {
            return Ok(Fit {
                reason: Some("only mock items".to_string()),
                ..Fit::default()
            });
        }
        let direct = record.format.as_deref() == Some(formats::MOCK);
        Ok(Fit {
            direct,
            needs_format: (!direct).then(|| formats::MOCK.to_string()),
            reason: None,
        })
    }

    fn open(
        &self,
        request: PlayRequest,
        mut events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let _ = request;
        let state = SessionState::new(names::state::PLAYING);
        events.state_changed(state.clone())?;
        Ok(MockSession {
            mode: self.mode.clone(),
            state,
            events,
        }
        .into_object())
    }
}

/// A session of a [`MockTarget`].
pub struct MockSession {
    mode: String,
    state: SessionState,
    events: Object<dyn PlayEvents>,
}

impl core::fmt::Debug for MockSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MockSession")
            .field("mode", &self.mode)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl PlaySession for MockSession {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(self.state.clone())
    }

    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        use names::command as c;
        let transfer = matches!(
            self.mode.as_str(),
            names::mode::EXPORT | names::mode::REPLAY
        );
        let next = match command.name.as_str() {
            c::PLAY if !transfer => names::state::PLAYING,
            c::PAUSE if !transfer => names::state::PAUSED,
            c::CANCEL => names::state::ENDED,
            _ => return Err(error::unsupported(&command.name)),
        };
        self.state = SessionState::new(next);
        self.events.state_changed(self.state.clone())?;
        if next == names::state::ENDED {
            self.events.ended()?;
        }
        Ok(())
    }

    fn rows(&mut self, offset: u64, count: u32) -> Result<List, ProviderError> {
        let _ = (offset, count);
        Ok(List::new())
    }
}
