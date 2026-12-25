//! The providers the core works with, each with its description read once when it is added.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;

use areyto_api::kinds::content_type::ContentTypeInfo;
use areyto_api::kinds::converter::ConverterInfo;
use areyto_api::kinds::enricher::EnricherInfo;
use areyto_api::kinds::geocoder::GeocoderInfo;
use areyto_api::kinds::metadata::MetadataInfo;
use areyto_api::kinds::play_target::TargetInfo;
use areyto_api::kinds::source::SourceInfo;
use areyto_api::models::Notice;
use areyto_api::{ContentType, Converter, Enricher, Geocoder, Metadata, PlayTarget, Source};

use crate::library::SourceValue;

use crate::{Error, Result};

/// A provider and its description.
pub struct Registered<T: ?Sized, I> {
    /// The provider.
    pub provider: Arc<T>,
    /// What its `describe` answered when it was added.
    pub info: I,
    /// Its place among providers that tie: higher first.
    pub priority: i32,
}

impl<T: ?Sized, I: core::fmt::Debug> core::fmt::Debug for Registered<T, I> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Registered")
            .field("info", &self.info)
            .field("priority", &self.priority)
            .finish_non_exhaustive()
    }
}

/// A registered source, by its id.
pub type RegisteredSource = Registered<dyn Source, SourceInfo>;

/// Every provider the core may call. The server fills it from the loaded extensions; a test from mocks.
#[derive(Debug, Default)]
pub struct Providers {
    /// Content types, in the order added.
    pub content_types: Vec<Registered<dyn ContentType, ContentTypeInfo>>,
    /// Metadata providers.
    pub metadata: Vec<Registered<dyn Metadata, MetadataInfo>>,
    /// Enrichers.
    pub enrichers: Vec<Registered<dyn Enricher, EnricherInfo>>,
    /// Sources, by id.
    pub sources: Vec<(String, RegisteredSource)>,
    /// The geocoder that names places, when one was added.
    pub geocoder: Option<Registered<dyn Geocoder, GeocoderInfo>>,
    /// Play targets, in the order added.
    pub targets: Vec<Registered<dyn PlayTarget, TargetInfo>>,
    /// Converters, in the order added: the conversions a node offers come from their edges.
    pub converters: Vec<Registered<dyn Converter, ConverterInfo>>,
    /// What each source says of everything it holds, by source id ([`crate::library::say`]).
    pub said: BTreeMap<String, Vec<SourceValue>>,
}

fn described<I>(
    what: &str,
    answer: core::result::Result<I, areyto_api::guatiao::library::ProviderError>,
) -> Result<I> {
    answer.map_err(|e| Error::Provider(format!("{what} could not describe itself: {e}")))
}

impl Providers {
    /// Adds a content type, answering a notice for each item kind whose shape the core does not present as written.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself; [`Error::Invalid`] when its id is taken.
    pub fn add_content_type(
        &mut self,
        provider: Arc<dyn ContentType>,
        priority: i32,
    ) -> Result<Vec<Notice>> {
        let info = described("a content type", provider.describe())?;
        if self.content_type(&info.id).is_some() {
            return Err(Error::Invalid(format!(
                "content type '{}' is already registered",
                info.id
            )));
        }
        let notices = info
            .item_kinds
            .iter()
            .flat_map(|k| k.shape.check())
            .collect();
        self.content_types.push(Registered {
            provider,
            info,
            priority,
        });
        Ok(notices)
    }

    /// Adds a metadata provider.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself.
    pub fn add_metadata(&mut self, provider: Arc<dyn Metadata>) -> Result<()> {
        let info = described("a metadata provider", provider.describe())?;
        self.metadata.push(Registered {
            provider,
            info,
            priority: 0,
        });
        Ok(())
    }

    /// Adds an enricher.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself.
    pub fn add_enricher(&mut self, provider: Arc<dyn Enricher>) -> Result<()> {
        let info = described("an enricher", provider.describe())?;
        self.enrichers.push(Registered {
            provider,
            info,
            priority: 0,
        });
        Ok(())
    }

    /// Makes `provider` the geocoder that names places, in place of any before it.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself.
    pub fn add_geocoder(&mut self, provider: Arc<dyn Geocoder>) -> Result<()> {
        let info = described("a geocoder", provider.describe())?;
        self.geocoder = Some(Registered {
            provider,
            info,
            priority: 0,
        });
        Ok(())
    }

    /// Adds a play target.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself; [`Error::Invalid`] when its id is taken or it names a
    /// need outside [`areyto_api::needs`].
    pub fn add_target(&mut self, provider: Arc<dyn PlayTarget>) -> Result<()> {
        let info = described("a play target", provider.describe())?;
        if self.target(&info.id).is_some() {
            return Err(Error::Invalid(format!(
                "play target '{}' is taken",
                info.id
            )));
        }
        if let Some(unknown) = info.needs.iter().find(|n| !areyto_api::needs::is_known(n)) {
            return Err(Error::Invalid(format!(
                "play target '{}' names an unknown need '{unknown}'",
                info.id
            )));
        }
        self.targets.push(Registered {
            provider,
            info,
            priority: 0,
        });
        Ok(())
    }

    /// Adds a converter.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself; [`Error::Invalid`] when its id is taken.
    pub fn add_converter(&mut self, provider: Arc<dyn Converter>) -> Result<()> {
        let info = described("a converter", provider.describe())?;
        if self.converters.iter().any(|c| c.info.id == info.id) {
            return Err(Error::Invalid(format!("converter '{}' is taken", info.id)));
        }
        self.converters.push(Registered {
            provider,
            info,
            priority: 0,
        });
        Ok(())
    }

    /// The play target `id`.
    pub fn target(&self, id: &str) -> Option<&Registered<dyn PlayTarget, TargetInfo>> {
        self.targets.iter().find(|t| t.info.id == id)
    }

    /// Adds a source under `id`.
    ///
    /// # Errors
    ///
    /// [`Error::Provider`] when it cannot describe itself; [`Error::Invalid`] when `id` is taken.
    pub fn add_source(&mut self, id: &str, provider: Arc<dyn Source>) -> Result<()> {
        let info = described("a source", provider.describe())?;
        if self.source(id).is_some() {
            return Err(Error::Invalid(format!(
                "source '{id}' is already registered"
            )));
        }
        self.sources.push((
            id.to_string(),
            Registered {
                provider,
                info,
                priority: 0,
            },
        ));
        Ok(())
    }

    /// The content type `id`.
    pub fn content_type(&self, id: &str) -> Option<&Registered<dyn ContentType, ContentTypeInfo>> {
        self.content_types.iter().find(|r| r.info.id == id)
    }

    /// The metadata provider `id`.
    pub fn metadata_provider(&self, id: &str) -> Option<&Registered<dyn Metadata, MetadataInfo>> {
        self.metadata.iter().find(|r| r.info.id == id)
    }

    /// The enricher `id`.
    pub fn enricher(&self, id: &str) -> Option<&Registered<dyn Enricher, EnricherInfo>> {
        self.enrichers.iter().find(|r| r.info.id == id)
    }

    /// The source `id`.
    pub fn source(&self, id: &str) -> Option<&RegisteredSource> {
        self.sources.iter().find(|(s, _)| s == id).map(|(_, r)| r)
    }
}

impl Providers {
    /// What source `id` says of everything it holds; nothing when it says nothing.
    pub fn said(&self, id: &str) -> &[SourceValue] {
        self.said.get(id).map_or(&[], Vec::as_slice)
    }

    /// Whether `facet` is one the core shares ([`areyto_api::facets::id`]) or one a loaded content type, metadata
    /// provider or enricher fills.
    pub fn knows_facet(&self, facet: &str) -> bool {
        use areyto_api::facets::id;
        [
            id::TITLE,
            id::YEAR,
            id::GENRE,
            id::LANGUAGE,
            id::PEOPLE,
            id::SUMMARY,
            id::LABELS,
            id::SERIES,
        ]
        .contains(&facet)
            || self
                .content_types
                .iter()
                .any(|t| t.info.facets.iter().any(|d| d.id == facet))
            || self
                .metadata
                .iter()
                .any(|m| m.info.facets.iter().any(|f| f == facet))
            || self
                .enrichers
                .iter()
                .any(|e| e.info.produces.iter().any(|d| d.id == facet))
    }
}
