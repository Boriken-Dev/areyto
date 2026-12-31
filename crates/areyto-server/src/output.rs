//! The node's side of the output contract.

use alloc::sync::Arc;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

extern crate alloc;

use areyto_api::error;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::output::{Engine, Lent, OutputItem};
use areyto_api::{ByteStream, Source};
use areyto_core::Item;
use cibucan::outlet::OutletInfo;
use cibucan::{Edges, Open, Run, Signal};
use sha2::{Digest as _, Sha256};

use crate::config::Convert;
use crate::convert::cache::Cache;
use crate::convert::reader::{Opener, buffered};
use crate::node::Built;
use crate::plugins::BuiltEngine;

mod making;
mod places;
pub(crate) use making::{Job, PieceRequest, Viewer};
pub(crate) use places::{Asker, Waiting};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Each field is length-prefixed. The resulting name contains no input path characters.
pub(crate) fn digest(parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part.as_bytes());
    }
    format!("{:x}", digest.finalize())
}

/// The engines lent to outputs, each with what it answered it can do.
#[derive(Debug, Default)]
pub(crate) struct Engines(Vec<(BuiltEngine, Arc<OnceLock<Edges>>)>);

impl Engines {
    pub(crate) fn ready(&self) -> bool {
        self.0.iter().all(|(_, edges)| edges.get().is_some())
    }

    pub(crate) fn known(&self) -> impl Iterator<Item = Engine> + '_ {
        self.0.iter().filter_map(|(engine, edges)| {
            Some(Engine {
                id: engine.id.clone(),
                edges: edges.get()?.clone(),
            })
        })
    }

    /// Takes up `engines`, asking each what it can do on a thread of its own, since one that proves its devices takes
    /// seconds. One built from the same settings as `before`'s is kept as it was, answer and all.
    pub(crate) fn ask(&mut self, engines: &[BuiltEngine], before: &Engines) {
        for engine in engines {
            let kept = before
                .0
                .iter()
                .find(|(old, _)| old.id == engine.id && old.settings == engine.settings);
            if let Some(kept) = kept {
                self.0.push(kept.clone());
                continue;
            }
            let known = Arc::new(OnceLock::new());
            self.0.push((engine.clone(), Arc::clone(&known)));
            let engine = engine.clone();
            let id = engine.id.clone();
            let answer = Arc::clone(&known);
            let started = std::thread::Builder::new()
                .name("areyto-output-edges".to_string())
                .spawn(move || match engine.step.edges() {
                    Ok(edges) => {
                        if edges.edges.is_empty()
                            && let Some(why) = &edges.why
                        {
                            eprintln!("areyto: {} converts nothing: {why}", engine.id);
                        }
                        let _ = known.set(edges);
                    }
                    Err(why) => {
                        eprintln!("areyto: {} could not describe its edges: {why}", engine.id);
                        let _ = known.set(Edges::default());
                    }
                });
            if let Err(why) = started {
                eprintln!("areyto: {id} could not be asked what it converts: {why}");
                let _ = answer.set(Edges::default());
            }
        }
    }
}

/// What outputs may keep in all: the pictures they made at the sizes asked are most of it.
const MEMO_BYTES: u64 = 256 * 1024 * 1024;
const ENTRY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct State {
    memo: Arc<Cache>,
    pub(crate) makings: making::Makings,
    /// The engine runs of outputs given by unit, counted apart from the makings.
    places: Arc<places::Places>,
    pub(crate) enabled: bool,
}

impl State {
    pub(crate) fn new(path: &Path, settings: &Convert) -> std::io::Result<Self> {
        let memo = Cache::open(&path.join("output-data"), MEMO_BYTES, "data")?;
        let pieces = Cache::open(
            &path.join("output-pieces"),
            settings
                .cache_mb
                .saturating_mul(1024 * 1024)
                .max(making::MAX_BYTES as u64),
            "piece",
        )?;
        Ok(Self {
            memo: Arc::new(memo),
            makings: making::Makings::new(Arc::new(pieces), settings.at_once),
            places: Arc::new(places::Places::new(making::capacity(
                settings.at_once,
                std::thread::available_parallelism().map_or(1, usize::from),
            ))),
            enabled: settings.enabled,
        })
    }

    /// One request for a unit, which may wait for a place at an engine.
    pub(crate) fn asker(&self) -> Arc<Asker> {
        Arc::new(Asker::new(Arc::clone(&self.places)))
    }

    /// A job's request for a unit, which waits behind people's.
    pub(crate) fn behind(&self) -> Arc<Asker> {
        Arc::new(Asker::behind(Arc::clone(&self.places)))
    }
}

/// A view of the item and the exact source names belonging to it.
pub(crate) struct Input {
    pub(crate) item: OutputItem,
    pub(crate) stamp: String,
    open: Arc<OpenBytes>,
    source: Option<(Arc<dyn Source>, String)>,
}

impl Input {
    /// `whole` is what a part is cut from.
    pub(crate) fn new(
        built: &Built,
        item: &Item,
        whole: Option<&Item>,
        beside: Vec<String>,
    ) -> Self {
        let providers = built.providers();
        let source = item.source.as_ref().and_then(|reference| {
            providers
                .source(&reference.source)
                .map(|source| (Arc::clone(&source.provider), reference.key.clone()))
        });
        let selector = item
            .part_of
            .as_ref()
            .map(|part| crate::api::to_json(&part.selector).to_string());
        let stamp = item.source.as_ref().map_or_else(
            || digest(&[&item.id]),
            |reference| {
                let current = source
                    .as_ref()
                    .and_then(|(source, key)| source.stat(key).ok());
                let stamp = current
                    .as_ref()
                    .map_or(reference.stamp.as_str(), |entry| entry.stamp.as_str());
                digest(&[
                    &item.id,
                    &reference.source,
                    &reference.key,
                    stamp,
                    selector.as_deref().unwrap_or_default(),
                ])
            },
        );
        let selected = item.part_of.as_ref().and_then(|part| {
            let whole = whole?;
            let kind = providers.content_type(&whole.content_type)?;
            Some((
                Arc::clone(&kind.provider),
                whole.item_kind.clone(),
                part.selector.clone(),
            ))
        });
        let is_part = item.part_of.is_some();
        let from = source.clone();
        let open = Arc::new(move |offset| {
            let (source, key) = from
                .as_ref()
                .ok_or_else(|| error::not_found("the item's source"))?;
            if !is_part {
                return source.open(key, offset);
            }
            let (kind, name, selector) = selected
                .as_ref()
                .ok_or_else(|| error::not_found("the item's whole"))?;
            let mut slice = kind.select(name.clone(), source.open(key, 0)?, selector.clone())?;
            seek_or_skip(&mut *slice, offset)?;
            Ok(slice)
        });
        Self {
            item: OutputItem {
                id: item.id.clone(),
                content_type: item.content_type.clone(),
                item_kind: item.item_kind.clone(),
                format: item.format.clone(),
                shape: item.shape.clone(),
                facets: Map::new(),
                beside,
            },
            stamp,
            open,
            source,
        }
    }

    /// The item's bytes from `offset`, a part's cut from its whole.
    pub(crate) fn bytes(&self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        (self.open)(offset)
    }

    pub(crate) fn lent(
        &self,
        built: &Arc<Built>,
        state: Option<&State>,
        provider: &str,
    ) -> Object<dyn Lent> {
        self.lending(built, state, provider).into_object()
    }

    /// What is lent to open a unit: with an `asker`, each engine run holds a place, waited for while it stays.
    pub(crate) fn lent_for_unit(
        &self,
        built: &Arc<Built>,
        state: Option<&State>,
        provider: &str,
        asker: Option<Arc<Asker>>,
    ) -> Object<dyn Lent> {
        Lending {
            units: asker,
            ..self.lending(built, state, provider)
        }
        .into_object()
    }

    pub(crate) fn lender(
        &self,
        built: &Arc<Built>,
        state: Option<&State>,
        provider: &str,
    ) -> making::Loan {
        let lending = self.lending(built, state, provider);
        Arc::new(move || lending.clone().into_object())
    }

    fn lending(&self, built: &Arc<Built>, state: Option<&State>, provider: &str) -> Lending {
        Lending {
            built: Arc::clone(built),
            memo: state.map(|state| Arc::clone(&state.memo)),
            stamp: self.stamp.clone(),
            provider: provider.to_string(),
            open: Arc::clone(&self.open),
            source: self.source.clone(),
            beside: self.item.beside.clone(),
            enabled: state.is_none_or(|state| state.enabled),
            units: None,
        }
    }
}

pub(crate) fn seek_or_skip(source: &mut dyn ByteStream, offset: u64) -> Result<(), ProviderError> {
    if offset == 0 || source.seek(offset).is_ok_and(|at| at == offset) {
        return Ok(());
    }
    let mut left = offset;
    let mut buffer = vec![0; 64 * 1024];
    while left > 0 {
        let want = left.min(buffer.len() as u64) as usize;
        let got = source.read(&mut buffer[..want])?;
        if got < 1 || got as u64 > want as u64 {
            return Err(error::gone("the source did not reach the requested offset"));
        }
        left -= got as u64;
    }
    Ok(())
}

type OpenBytes = dyn Fn(u64) -> Result<Object<dyn ByteStream>, ProviderError> + Send + Sync;

#[derive(Clone)]
struct Lending {
    built: Arc<Built>,
    memo: Option<Arc<Cache>>,
    stamp: String,
    provider: String,
    open: Arc<OpenBytes>,
    source: Option<(Arc<dyn Source>, String)>,
    beside: Vec<String>,
    enabled: bool,
    /// Set when a unit is being opened.
    units: Option<Arc<Asker>>,
}

impl Lending {
    fn memo_key(&self, name: &str) -> Result<String, ProviderError> {
        if name.is_empty() || name.len() > 1024 {
            return Err(error::bad_value(
                "a saved entry's name must have 1 to 1024 bytes",
            ));
        }
        Ok(digest(&[&self.provider, &self.stamp, name]))
    }
}

impl Lent for Lending {
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let open = Arc::clone(&self.open);
        buffered(Box::new(move |offset| open(offset)), offset)
    }

    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        if !self.beside.iter().any(|other| other == name)
            || matches!(name, "." | "..")
            || name.contains(['/', '\\', '\0'])
        {
            return Err(error::not_found("that name does not belong to the item"));
        }
        let (source, key) = self
            .source
            .as_ref()
            .ok_or_else(|| error::not_found("the item's source"))?;
        let adjacent = key.rsplit_once('/').map_or_else(
            || name.to_string(),
            |(folder, _)| format!("{folder}/{name}"),
        );
        let open: Opener = {
            let source = Arc::clone(source);
            Box::new(move |offset| source.open(&adjacent, offset))
        };
        buffered(open, 0)
    }

    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        // All or none: an offer made from the engines that answered first would not be made again later.
        if !self.built.output_engines.ready() {
            return Err(error::busy_for(
                1,
                "the converters are still being asked what they do",
            ));
        }
        Ok(self.built.output_engines.known().collect())
    }

    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        if !self.enabled {
            return Err(error::refused("making is disabled"));
        }
        let (engine, _) = self
            .built
            .output_engines
            .0
            .iter()
            .find(|(lent, _)| lent.id == engine)
            .ok_or_else(|| error::not_found("that engine is not loaded"))?;
        let Some(asker) = &self.units else {
            return engine.step.open(open, wake);
        };
        let place = asker.place()?;
        let run = engine.step.open(open, wake)?;
        Ok(places::Placed::new(run, place).into_object())
    }

    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(self
            .built
            .assembled
            .outlets
            .iter()
            .map(|(info, _)| info.clone())
            .collect())
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        let key = self.memo_key(name)?;
        Ok(self
            .memo
            .as_ref()
            .and_then(|cache| cache.get(&key, 0))
            .map(Into::into))
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        let key = self.memo_key(name)?;
        if bytes.len() > ENTRY_BYTES {
            return Err(error::bad_value("a saved entry may hold at most 4 MiB"));
        }
        if let Some(cache) = &self.memo {
            cache
                .put(&key, 0, bytes)
                .map_err(|e| error::internal(&e.to_string()))?;
        }
        Ok(())
    }
}

pub(crate) fn facets(item: &mut OutputItem, values: Vec<areyto_api::facets::FacetValue>) {
    let mut values_by_name = Map::new();
    for value in values {
        values_by_name.set(&value.facet, value.value);
    }
    for value in &item.facets {
        values_by_name.set(value.key(), value.value().clone());
    }
    item.facets = values_by_name;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_data_uses_the_provider_stamp_and_opaque_name_and_evicts_the_oldest() {
        let folder =
            std::env::temp_dir().join(format!("areyto-output-memory-{}", std::process::id()));
        let cache = Cache::open(&folder, 8192, "data").expect("a bounded cache");
        let mut lent = Lending {
            built: Arc::new(Built::default()),
            memo: Some(Arc::new(cache)),
            stamp: "first".to_string(),
            provider: "a".to_string(),
            open: Arc::new(|_| Err(error::unsupported("no test source"))),
            source: None,
            beside: Vec::new(),
            enabled: true,
            units: None,
        };
        let name = "../outside";
        lent.remember(name, b"a").expect("an opaque name");
        lent.remember("old", b"b").expect("a second name");
        assert_eq!(lent.recall(name).unwrap().unwrap().as_ref(), b"a");
        lent.remember("new", b"c").expect("evicts the least recent");
        assert_eq!(lent.recall("old").unwrap(), None);
        lent.stamp = "second".to_string();
        assert_eq!(lent.recall(name).unwrap(), None);
        lent.stamp = "first".to_string();
        lent.provider = "b".to_string();
        assert_eq!(lent.recall(name).unwrap(), None);
        assert!(lent.remember("large", &vec![0; ENTRY_BYTES + 1]).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).expect("remove the test cache");
    }
}
