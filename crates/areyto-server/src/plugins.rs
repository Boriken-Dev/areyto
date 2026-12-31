//! The plugin host: the only code that maps a library.
//!
//! One Guatiao [`Registry`] lives as long as the process; a library it mapped stays mapped. A
//! library is mapped only when it declares an areyto, coqui or cibucan kind, read from the file before it
//! is mapped. A library already loaded under another file name is reported as skipped, never
//! loaded twice. One provider that fails is a notice; the others load.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::path::{Path, PathBuf};

use areyto_api::guatiao::library::{
    Declared, Instance, InstantiateError, Kind, LoadReport, Order, Registry, SearchPath,
    scan_path_with,
};
use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::kinds::output::{Output, OutputInfo};
use areyto_api::{
    ContentType, Converter, Enricher, Geocoder, Metadata, PlayTarget, Source, Tiles, Vocabulary,
};
use areyto_core::registry::Providers;
use cibucan::Step;
use cibucan::outlet::{Outlet, OutletInfo};
use cibucan::receivers::Receivers;

extern crate alloc;

/// The kinds a library must declare one of to be mapped: areyto's, coqui-access's and cibucan's converter engines.
pub const KIND_PREFIXES: [&str; 3] = ["areyto_", "coqui_", "cibucan_"];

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
    /// speak. A file declaring none of [`KIND_PREFIXES`] is not listed.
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
    /// Its name for a person; empty when it gives none.
    pub name: String,
    /// The library offering it.
    pub library: String,
    /// The kinds it serves.
    pub kinds: Vec<String>,
    /// Why it cannot run here; absent when it can.
    pub unavailable: Option<String>,
    /// Why it is not in use although it can run here: its settings turn it off, or it could not be built from them.
    pub off: Option<String>,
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
    /// Its settings turn it off: it refused to be built with [`areyto_api::error::off`] (`enabled = false`). Not a
    /// failure.
    Off(String),
}

impl core::fmt::Display for PluginError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotFound(m) => write!(f, "no provider {m}"),
            Self::WrongKind(m) | Self::Unavailable(m) | Self::Off(m) => f.write_str(m),
        }
    }
}

impl core::error::Error for PluginError {}

/// What the loaded providers make, ready for the core, with what went wrong on the way.
#[derive(Default)]
pub struct Assembled {
    /// Content types, metadata providers, enrichers, play targets and the geocoder.
    pub providers: Providers,
    /// Map tiles, by provider id: those built from a settings record first, then those that answer without the
    /// network; the first is the one the app draws.
    pub tiles: Vec<(String, Arc<dyn Tiles>)>,
    /// Vocabularies, by provider id.
    pub vocabularies: Vec<(String, Arc<dyn Vocabulary>)>,
    /// Converter engines, not yet asked what they can do: that may take them seconds.
    pub engines: Vec<BuiltEngine>,
    /// Outputs in provider order, with the descriptions they gave when built.
    pub outputs: Vec<(OutputInfo, Arc<dyn Output>)>,
    /// Outlets in provider order, with the descriptions they gave when built.
    pub outlets: Vec<(OutletInfo, Arc<dyn Outlet>)>,
    /// One line per provider left out, `<id>: <why>`, and the core's notices.
    pub notices: Vec<String>,
    /// The providers left out because their settings turn them off ([`PluginError::Off`]), each id with what it says
    /// turns it on: no notice.
    pub off: BTreeMap<String, String>,
}

/// A converter engine as built.
#[derive(Clone)]
pub struct BuiltEngine {
    /// Its provider's id.
    pub id: String,
    /// The settings record it was built from.
    pub settings: Option<Value>,
    /// The engine.
    pub step: Arc<dyn Step>,
}

impl core::fmt::Debug for BuiltEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BuiltEngine")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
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
            .field("engines", &self.engines)
            .field(
                "outputs",
                &self
                    .outputs
                    .iter()
                    .map(|(info, _)| &info.id)
                    .collect::<Vec<_>>(),
            )
            .field(
                "outlets",
                &self
                    .outlets
                    .iter()
                    .map(|(info, _)| &info.id)
                    .collect::<Vec<_>>(),
            )
            .field("notices", &self.notices)
            .field("off", &self.off)
            .finish()
    }
}

/// The process's one registry and what its scan found.
#[derive(Debug)]
pub struct PluginHost {
    registry: Registry,
    summary: ScanSummary,
    receivers: Vec<crate::config::ReceiverAddresses>,
}

impl PluginHost {
    /// Scans `path` (folders and files, in order) and loads every library declaring one of [`KIND_PREFIXES`].
    pub fn scan(path: &[PathBuf]) -> PluginHost {
        let mut registry = Registry::new("areyto", env!("CARGO_PKG_VERSION"));
        let mut search = SearchPath::new();
        for entry in path {
            search.push(entry.clone());
        }
        let report = scan_path_with(&mut registry, &search, Order::Ascending, ours);
        let summary = summarize(path, report);
        PluginHost {
            registry,
            summary,
            receivers: Vec::new(),
        }
    }

    /// The receiver addresses declared by the operator at launch.
    pub fn with_receiver_addresses(
        mut self,
        addresses: Vec<crate::config::ReceiverAddresses>,
    ) -> Self {
        self.receivers = addresses;
        self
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
                name: p.display_name().to_string(),
                library: p.library().to_string(),
                kinds: p.kinds().to_vec(),
                unavailable: p.available().err().map(str::to_string),
                off: None,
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
            dyn Step,
            dyn Output,
            dyn Outlet,
            dyn Receivers,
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
            .map_err(|e| match &e {
                // Its own words, for a person: the status would only name a code.
                InstantiateError::Refused(why) if !why.message().is_empty() => {
                    let said = format!("{id}: {}", why.message());
                    if areyto_api::error::is_off(why) {
                        PluginError::Off(said)
                    } else {
                        PluginError::Unavailable(said)
                    }
                }
                _ => PluginError::Unavailable(format!("{id}: {e}")),
            })?;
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
        self.assembled(settings, None)
    }

    /// Why provider `id` is not built from `settings`, as [`PluginHost::assemble`] would say it; `None` when it is, or
    /// when they turn it off.
    pub fn refused(&self, id: &str, settings: &Value) -> Option<String> {
        let settings = BTreeMap::from([(id.to_string(), settings.clone())]);
        let prefix = format!("{id}: ");
        self.assembled(&settings, Some(id))
            .notices
            .into_iter()
            .find(|notice| notice.starts_with(&prefix))
    }

    /// [`PluginHost::assemble`], of the provider `only` alone when it is given.
    fn assembled(&self, settings: &BTreeMap<String, Value>, only: Option<&str>) -> Assembled {
        let mut out = Assembled::default();
        let mut configured_tiles = Vec::new();
        for provider in self.registry.all() {
            let id = provider.id();
            if only.is_some_and(|only| only != id) {
                continue;
            }
            let priority = provider.priority();
            let config = settings.get(id);
            for kind in provider.kinds() {
                let built = match kind.as_str() {
                    "areyto_content_type" => self
                        .build::<dyn ContentType>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_content_type(p, priority)
                                .map(|notices| {
                                    out.notices.extend(
                                        notices.into_iter().map(|n| format!("{id}: {}", n.text)),
                                    );
                                })
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_metadata" => self
                        .build::<dyn Metadata>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_metadata(p)
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_enricher" => self
                        .build::<dyn Enricher>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_enricher(p)
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_geocoder" => self
                        .build::<dyn Geocoder>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_geocoder(p)
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_play_target" => self
                        .build::<dyn PlayTarget>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_target(p)
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_converter" => self
                        .build::<dyn Converter>(id, config)
                        .map_err(Why::from)
                        .and_then(|p| {
                            out.providers
                                .add_converter(p)
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "areyto_output" => self
                        .build::<dyn Output>(id, config)
                        .map_err(Why::from)
                        .and_then(|output| {
                            let info = output.describe().map_err(|e| Why::Failed(e.to_string()))?;
                            if !areyto_api::kinds::output::is_key(&info.id)
                                || out.outputs.iter().any(|(other, _)| other.id == info.id)
                            {
                                return Err(Why::Failed(format!(
                                    "invalid or repeated output id {}",
                                    info.id
                                )));
                            }
                            out.outputs.push((info, output));
                            Ok(())
                        }),
                    "cibucan_outlet" => self
                        .build::<dyn Outlet>(id, config)
                        .map_err(Why::from)
                        .and_then(|outlet| {
                            let info = outlet.describe().map_err(|e| Why::Failed(e.to_string()))?;
                            if !areyto_api::kinds::output::is_key(&info.id)
                                || out.outlets.iter().any(|(other, _)| other.id == info.id)
                            {
                                return Err(Why::Failed(format!(
                                    "invalid or repeated outlet id {}",
                                    info.id
                                )));
                            }
                            out.outlets.push((info, outlet));
                            Ok(())
                        }),
                    "cibucan_receivers" => self
                        .build::<dyn Receivers>(id, config)
                        .map_err(Why::from)
                        .and_then(|provider| {
                            if only.is_none() {
                                for address in self
                                    .receivers
                                    .iter()
                                    .filter(|entry| entry.provider == id)
                                    .flat_map(|entry| &entry.addresses)
                                {
                                    if provider.add(address).is_err() {
                                        out.notices.push(format!(
                                            "{id}: could not add receiver at {address}"
                                        ));
                                    }
                                }
                            }
                            out.providers
                                .add_target(Arc::new(crate::receiver::Target::new(id, provider)))
                                .map_err(|e| Why::Failed(e.to_string()))
                        }),
                    "cibucan_converter" => self
                        .build::<dyn Step>(id, config)
                        .map(|step| {
                            out.engines.push(BuiltEngine {
                                id: id.to_string(),
                                settings: config.cloned(),
                                step,
                            });
                        })
                        .map_err(Why::from),
                    "areyto_tiles" => self
                        .build::<dyn Tiles>(id, config)
                        .map(|p| {
                            if config.is_some() {
                                configured_tiles.push(id.to_string());
                            }
                            out.tiles.push((id.to_string(), p));
                        })
                        .map_err(Why::from),
                    "areyto_vocabulary" => self
                        .build::<dyn Vocabulary>(id, config)
                        .map(|p| out.vocabularies.push((id.to_string(), p)))
                        .map_err(Why::from),
                    _ => Ok(()),
                };
                match built {
                    Ok(()) => {}
                    Err(Why::Off(why)) => {
                        out.off.insert(id.to_string(), why);
                    }
                    Err(Why::Failed(why)) => out.notices.push(format!("{id}: {why}")),
                }
            }
        }
        order_tiles(&mut out.tiles, &configured_tiles);
        out
    }
}

/// Why a provider was left out of what was assembled.
enum Why {
    /// Its settings turn it off, and this is what it says turns it on.
    Off(String),
    /// It failed, in these words.
    Failed(String),
}

impl From<PluginError> for Why {
    fn from(e: PluginError) -> Why {
        match e {
            PluginError::Off(said) => Why::Off(
                said.split_once(areyto_api::error::OFF)
                    .map_or(said.as_str(), |(_, how)| how)
                    .to_string(),
            ),
            other => Why::Failed(other.to_string()),
        }
    }
}

/// Puts the tile sets someone set up (those in `configured`) first, then those that answer without the network, each
/// group in the order it came: a file of one's own comes before a service that works with no settings at all.
fn order_tiles(tiles: &mut [(String, Arc<dyn Tiles>)], configured: &[String]) {
    tiles.sort_by_cached_key(|(id, set)| {
        let offline = set.describe().is_ok_and(|info| info.offline);
        (!configured.contains(id), !offline)
    });
}

/// Maps only a library that declares one of our kinds.
fn ours(declared: &Declared) -> Result<(), String> {
    if declared
        .kinds()
        .any(|k| KIND_PREFIXES.iter().any(|p| k.starts_with(p)))
    {
        Ok(())
    } else {
        Err("it declares no kind this server loads".to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use areyto_api::guatiao::library::ProviderError;
    use areyto_api::kinds::tiles::TilesInfo;
    use areyto_api::models::Image;

    struct Set(bool);

    impl Tiles for Set {
        fn describe(&self) -> Result<TilesInfo, ProviderError> {
            Ok(TilesInfo {
                offline: self.0,
                ..TilesInfo::default()
            })
        }

        fn tile(&self, _: u8, _: u32, _: u32) -> Result<Image, ProviderError> {
            Ok(Image::default())
        }
    }

    fn ids(tiles: &[(String, Arc<dyn Tiles>)]) -> Vec<&str> {
        tiles.iter().map(|(id, _)| id.as_str()).collect()
    }

    #[test]
    fn a_set_up_tile_set_comes_first_then_one_without_the_network() {
        let set = |id: &str, offline| (id.to_string(), Arc::new(Set(offline)) as Arc<dyn Tiles>);
        let mut tiles = vec![
            set("online-default", false),
            set("offline-default", true),
            set("online-set-up", false),
            set("file-set-up", true),
        ];
        order_tiles(
            &mut tiles,
            &["online-set-up".to_string(), "file-set-up".to_string()],
        );
        assert_eq!(
            ids(&tiles),
            [
                "file-set-up",
                "online-set-up",
                "offline-default",
                "online-default"
            ]
        );
    }
}
