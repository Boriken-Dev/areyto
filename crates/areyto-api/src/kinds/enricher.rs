//! `areyto_enricher`: facets added as a job, from the record, the bytes or a form of the item.
//!
//! An enricher never decodes video itself and never opens a path: it reads through the [`EnrichInput`] the core
//! lends for the job, which serves bytes and converted forms.

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, Map, Schema, ToValue};

use crate::facets::{Entity, FacetDef, FacetValue, Part, Relation, Selector, Sensitivity};
use crate::kinds::source::ByteStream;
use crate::models::{ItemRef, Notice, OwnRows, RecordDecl};
use crate::place::PlaceValue;
use crate::time::TimeValue;

/// Adds facets to items.
#[guatiao::kind(name = "areyto_enricher")]
pub trait Enricher: Send + Sync {
    /// What it reads and what it fills.
    fn describe(&self) -> Result<EnricherInfo, ProviderError>;

    /// Runs one job. It blocks; the core runs it on a worker and cancels through
    /// [`EnrichInput::progress`].
    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError>;
}

/// What an enricher reads, lent by the core for one job.
#[guatiao::kind(object, name = "areyto_enrich_input")]
pub trait EnrichInput: Send {
    /// The item's record, its shape and its facets so far.
    fn record(&mut self) -> Result<Map, ProviderError>;

    /// The item's bytes from `offset`.
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// The item as `format` under `options`, named as an output's ask names them in `/content` (`limit.max_edge`,
    /// `track.sound`, an output's own). Lent to an enricher whose [`EnricherInfo::input`] is a format. `not_found`
    /// when nothing gives that form of the item and `busy` when it cannot be made now; an enricher passes both on.
    fn convert(
        &mut self,
        format: &str,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// Reports how much is done, 0 to 1; `false` means the job was cancelled and the enricher stops.
    fn progress(&mut self, done: f64) -> Result<bool, ProviderError>;
}

/// An enricher, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct EnricherInfo {
    /// Its id: `labels`, `pcap-dissect`, `geoip`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The items it applies to; empty for every item.
    #[map(default)]
    pub applies_to: Vec<Applies>,
    /// The facets it fills.
    #[map(default)]
    pub produces: Vec<FacetDef>,
    /// Facet ids another enricher fills first.
    #[map(default)]
    pub requires: Vec<String>,
    /// What it reads: a word of [`names::input`](crate::names::input), or the format it asks of
    /// [`EnrichInput::convert`] (`image/jpeg`, `text/plain`).
    pub input: String,
    /// Where it may run: [`names::compute`](crate::names::compute).
    #[map(default)]
    pub compute: Vec<String>,
    /// Whether it sends the item's bytes off this node.
    #[map(default)]
    pub sends_content: bool,
    /// The model it runs.
    pub model: Option<ModelInfo>,
    /// When it runs: [`names::when`](crate::names::when).
    pub when: String,
    /// Its own tables, which `Enrichment::own` fills.
    #[map(default)]
    pub records: Vec<RecordDecl>,
}

/// Which items something applies to: an item matches when every non-empty list names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Applies {
    /// Content type ids.
    #[map(default)]
    pub content_types: Vec<String>,
    /// Item kind ids.
    #[map(default)]
    pub item_kinds: Vec<String>,
    /// [`shape::structure`](crate::shape::structure) words.
    #[map(default)]
    pub structures: Vec<String>,
    /// [`shape::temporality`](crate::shape::temporality) words.
    #[map(default)]
    pub temporalities: Vec<String>,
    /// Formats, patterns allowed.
    #[map(default)]
    pub formats: Vec<String>,
    /// The selector kinds ([`names::selector`](crate::names::selector)) of the parts it runs on, reading its slice of
    /// the whole's bytes by [`Job::selector`]. Empty: it runs on wholes only.
    #[map(default)]
    pub selectors: Vec<String>,
}

/// A model an enricher runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct ModelInfo {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence, as an SPDX expression.
    pub licence: Option<String>,
}

/// One job.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Job {
    /// Its id.
    pub id: String,
    /// The item.
    pub item: ItemRef,
    /// Where it runs: [`names::compute`](crate::names::compute), with an index (`npu:0`).
    pub device: String,
    /// The enricher's settings for this job.
    #[map(default)]
    pub options: Map,
    /// When the item is a part, the slice of its parent's bytes it is, of a kind the enricher's `applies_to` lists;
    /// the input serves the whole's bytes and the enricher reads only the slice.
    pub selector: Option<Selector>,
}

/// What a job found.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Enrichment {
    /// Facet values.
    #[map(default)]
    pub facets: Vec<FacetValue>,
    /// Entities.
    #[map(default)]
    pub entities: Vec<Entity>,
    /// Relations.
    #[map(default)]
    pub relations: Vec<Relation>,
    /// Places.
    #[map(default)]
    pub places: Vec<PlaceValue>,
    /// Times.
    #[map(default)]
    pub times: Vec<TimeValue>,
    /// Parts it found.
    #[map(default)]
    pub parts: Vec<Part>,
    /// How sensitive the item is.
    pub sensitivity: Option<Sensitivity>,
    /// What went wrong without failing the job.
    #[map(default)]
    pub notices: Vec<Notice>,
    /// Rows of its own tables, each declared in `EnricherInfo::records`.
    #[map(default)]
    pub own: Vec<OwnRows>,
}
