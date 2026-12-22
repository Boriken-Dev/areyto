//! The plugin host: the only code that maps a library.
//!
//! One Guatiao [`Registry`] lives as long as the process; a library it mapped stays mapped. A
//! library is mapped only when it declares an areyto or coqui kind, read from the file before it
//! is mapped. A library already loaded under another file name is reported as skipped, never
//! loaded twice. One provider that fails is a notice; the others load.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::path::{Path, PathBuf};

use areyto_api::guatiao::library::{
    Declared, Instance, Kind, LoadReport, Order, Registry, SearchPath, scan_path_with,
};
use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::{
    ContentType, Converter, Enricher, Geocoder, Metadata, PlayTarget, Source, Tiles, Vocabulary,
};
use areyto_core::registry::Providers;

extern crate alloc;

/// The kinds a library must declare one of to be mapped: areyto's and coqui-access's.
pub const KIND_PREFIXES: [&str; 2] = ["areyto_", "coqui_"];

/// A file the scan read, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct FileOutcome {
    /// The file.
    pub file: String,
    /// The library's key when it loaded; why not otherwise.
    pub detail: String,
}

/// What a scan found: `/api/v1/plugins` answers it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ScanSummary {
    /// The folders and files searched, in order.
    pub searched: Vec<String>,
    /// Libraries loaded, each with its key.
    pub loaded: Vec<FileOutcome>,
    /// Libraries not loaded on purpose: a copy of one already loaded, an ABI this build does not
    /// speak. A file declaring no areyto or coqui kind is not listed.
    pub skipped: Vec<FileOutcome>,
    /// Files that could not be read or loaded.
    pub failed: Vec<FileOutcome>,
}

/// One provider a loaded library offers.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PluginProvider {
    /// Its id, unique across every provider loaded.
    pub id: String,
    /// The library offering it.
    pub library: String,
    /// The kinds it serves.
    pub kinds: Vec<String>,
    /// Why it cannot run here; absent when it can.
    pub unavailable: Option<String>,
    /// Whether it is built from settings (its schema is its form).
    pub configured: bool,
}

/// Why a provider could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// No provider has that id.
    NotFound(String),
    /// It does not serve the kind asked for.
    WrongKind(String),
    /// It cannot run here, or refused its settings.
    Unavailable(String),
}

impl core::fmt::Display for PluginError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotFound(m) => write!(f, "no provider {m}"),
            Self::WrongKind(m) | Self::Unavailable(m) => f.write_str(m),
        }
    }
}

impl core::error::Error for PluginError {}

/// What the loaded providers make, ready for the core, with what went wrong on the way.
#[derive(Default)]
pub struct Assembled {
    /// Content types, metadata providers, enrichers, play targets and the geocoder.
    pub providers: Providers,
    /// Map tiles, by provider id.
    pub tiles: Vec<(String, Arc<dyn Tiles>)>,
    /// Vocabularies, by provider id.
    pub vocabularies: Vec<(String, Arc<dyn Vocabulary>)>,
    /// One line per provider left out, `<id>: <why>`, and the core's notices.
    pub notices: Vec<String>,
}

impl core::fmt::Debug for Assembled {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        fn ids<T: ?Sized>(list: &[(String, Arc<T>)]) -> Vec<&str> {
            list.iter().map(|(id, _)| id.as_str()).collect()
        }
        f.debug_struct("Assembled")
            .field("providers", &self.providers)
            .field("tiles", &ids(&self.tiles))
            .field("vocabularies", &ids(&self.vocabularies))
            .field("notices", &self.notices)
            .finish()
    }
}

/// The process's one registry and what its scan found.
#[derive(Debug)]
pub struct PluginHost {
    registry: Registry,
    summary: ScanSummary,
}

impl PluginHost {
    /// Scans `path` (folders and files, in order) and loads every library declaring an areyto or
    /// coqui kind.
    pub fn scan(path: &[PathBuf]) -> PluginHost {
        let mut registry = Registry::new("areyto", env!("CARGO_PKG_VERSION"));
        let mut search = SearchPath::new();
        for entry in path {
            search.push(entry.clone());
        }
        let report = scan_path_with(&mut registry, &search, Order::Ascending, ours);
        let summary = summarize(path, report);
        PluginHost { registry, summary }
    }

    /// What the scan found.
    pub fn summary(&self) -> &ScanSummary {
        &self.summary
    }

    /// Every provider loaded, in the registry's order.
    pub fn providers(&self) -> Vec<PluginProvider> {
        self.registry
            .all()
            .iter()
            .map(|p| PluginProvider {
                id: p.id().to_string(),
                library: p.library().to_string(),
                kinds: p.kinds().to_vec(),
                unavailable: p.available().err().map(str::to_string),
                configured: self.configured(p.id()),
            })
            .collect()
    }

    fn configured(&self, id: &str) -> bool {
        macro_rules! any_builds {
            ($($k:ty),*) => {
                false $(|| matches!(self.registry.offer::<$k>(id), Some(Ok(o)) if o.builds_instances()))*
            };
        }
        any_builds!(
            dyn ContentType,
            dyn Converter,
            dyn Metadata,
            dyn Enricher,
            dyn Geocoder,
            dyn PlayTarget,
            dyn Source,
            dyn Tiles,
            dyn Vocabulary
        )
    }

    /// Provider `id`'s settings schema and declared metadata, either absent; `None` when there is
    /// no such provider.
    pub fn provider_schema(&self, id: &str) -> Option<(Option<Value>, Option<Map>)> {
        let provider = self.registry.all().iter().find(|p| p.id() == id)?;
        Some((provider.config_schema().cloned(), provider.meta().cloned()))
    }

    /// The top-level settings keys provider `id`'s schema names: `None` when there is no such
    /// provider, `Some(None)` when it describes none to check against.
    pub fn settings_keys(&self, id: &str) -> Option<Option<Vec<String>>> {
        let provider = self.registry.all().iter().find(|p| p.id() == id)?;
        let keys = provider
            .config_schema()
            .and_then(|schema| Map::try_from(schema.clone()).ok())
            .and_then(|schema| schema.get("properties").cloned())
            .and_then(|properties| Map::try_from(properties).ok())
            .map(|properties| properties.keys().map(str::to_string).collect());
        Some(keys)
    }

    /// Provider `id` as kind `K`: its own instance, or one built from `settings` (an empty map
    /// when `None`) when it is built from settings.
    ///
    /// # Errors
    ///
    /// [`PluginError`]: no such provider, not of kind `K`, unavailable here, or settings it
    /// refused.
    pub fn build<K>(&self, id: &str, settings: Option<&Value>) -> Result<Arc<K>, PluginError>
    where
        K: ?Sized + Kind,
        Box<K>: From<Instance<K>>,
    {
        let offer = self
            .registry
            .offer::<K>(id)
            .ok_or_else(|| PluginError::NotFound(id.to_string()))?
            .map_err(|e| PluginError::WrongKind(format!("{id}: {e}")))?;
        offer
            .available()
            .map_err(|why| PluginError::Unavailable(format!("{id}: {why}")))?;
        if !offer.builds_instances() {
            return offer
                .shared()
                .ok_or_else(|| PluginError::Unavailable(format!("{id}: not callable")));
        }
        let empty: Value = Map::new().into();
        let instance = offer
            .instantiate(settings.unwrap_or(&empty))
            .map_err(|e| PluginError::Unavailable(format!("{id}: {e}")))?;
        Ok(Arc::from(Box::<K>::from(instance)))
    }

    /// Registers providers this process links rather than loads (the `library` that `local_providers!` writes),
    /// under `<name>`, beside the libraries the scan loaded.
    ///
    /// # Errors
    ///
    /// The registry's refusal, as text.
    pub fn register_local(
        &mut self,
        name: &str,
        library: fn(
            areyto_api::guatiao::library::Host,
        ) -> Option<areyto_api::guatiao::library::kind::LibraryParts>,
    ) -> Result<(), String> {
        self.registry
            .register_local(name, library)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Builds every provider of the kinds the core and the API take, each from its `settings`
    /// entry when it has one. Sources are not built here: a library names its sources with their
    /// settings ([`PluginHost::build`]).
    pub fn assemble(&self, settings: &BTreeMap<String, Value>) -> Assembled {
        let mut out = Assembled::default();
        for provider in self.registry.all() {
            let id = provider.id();
            let priority = provider.priority();
            let config = settings.get(id);
            for kind in provider.kinds() {
                let built = match kind.as_str() {
                    "areyto_content_type" => self
                        .build::<dyn ContentType>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| {
                            out.providers
                                .add_content_type(p, priority)
                                .map(|notices| {
                                    out.notices.extend(
                                        notices.into_iter().map(|n| format!("{id}: {}", n.text)),
                                    );
                                })
                                .map_err(|e| e.to_string())
                        }),
                    "areyto_metadata" => self
                        .build::<dyn Metadata>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| out.providers.add_metadata(p).map_err(|e| e.to_string())),
                    "areyto_enricher" => self
                        .build::<dyn Enricher>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| out.providers.add_enricher(p).map_err(|e| e.to_string())),
                    "areyto_geocoder" => self
                        .build::<dyn Geocoder>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| out.providers.add_geocoder(p).map_err(|e| e.to_string())),
                    "areyto_play_target" => self
                        .build::<dyn PlayTarget>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| out.providers.add_target(p).map_err(|e| e.to_string())),
                    "areyto_converter" => self
                        .build::<dyn Converter>(id, config)
                        .map_err(|e| e.to_string())
                        .and_then(|p| out.providers.add_converter(p).map_err(|e| e.to_string())),
                    "areyto_tiles" => self
                        .build::<dyn Tiles>(id, config)
                        .map(|p| out.tiles.push((id.to_string(), p)))
                        .map_err(|e| e.to_string()),
                    "areyto_vocabulary" => self
                        .build::<dyn Vocabulary>(id, config)
                        .map(|p| out.vocabularies.push((id.to_string(), p)))
                        .map_err(|e| e.to_string()),
                    _ => Ok(()),
                };
                if let Err(why) = built {
                    out.notices.push(format!("{id}: {why}"));
                }
            }
        }
        out
    }
}

/// Maps only a library that declares one of our kinds.
fn ours(declared: &Declared) -> Result<(), String> {
    if declared
        .kinds()
        .any(|k| KIND_PREFIXES.iter().any(|p| k.starts_with(p)))
    {
        Ok(())
    } else {
        Err("it declares no areyto or coqui kind".to_string())
    }
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn summarize(path: &[PathBuf], report: LoadReport) -> ScanSummary {
    use areyto_api::guatiao::library::Skipped;
    let outcome = |file: &Path, detail: String| FileOutcome {
        file: shown(file),
        detail,
    };
    ScanSummary {
        searched: path.iter().map(|p| shown(p)).collect(),
        loaded: report
            .loaded
            .iter()
            .map(|(file, key)| outcome(file, key.clone()))
            .collect(),
        skipped: report
            .skipped
            .iter()
            .filter(|(_, why)| {
                !matches!(
                    why,
                    Skipped::NoEntrySymbol | Skipped::Filtered { .. } | Skipped::NotExaminable
                )
            })
            .map(|(file, why)| outcome(file, why.to_string()))
            .collect(),
        failed: report
            .failed
            .iter()
            .map(|(file, why)| outcome(file, why.to_string()))
            .chain(
                report
                    .unreadable
                    .iter()
                    .map(|(file, why)| outcome(file, why.to_string())),
            )
            .collect(),
    }
}
