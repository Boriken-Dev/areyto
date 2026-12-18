//! The store every part of the core reads and writes through.

pub mod sqlite;

use areyto_api::facets::{FacetDef, FacetValue};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::Notice;

use crate::Result;
use crate::collections::Collection;
use crate::entities::Graph;
use crate::model::Item;
use crate::places::Cluster;
use crate::query::Query;
use crate::times::Bucket;

/// What a query answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryResult {
    /// The items, by id, in id order.
    pub ids: Vec<String>,
    /// How many of them have each facet value, for the filters.
    pub counts: Vec<FacetCount>,
    /// The views the items can fill ([`crate::views`]).
    pub views: Vec<String>,
}

/// How many items of a result have one facet value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetCount {
    /// The facet.
    pub facet: String,
    /// The value, as text.
    pub value: String,
    /// How many items.
    pub count: u64,
}

/// Items, their facet values in layers, entities, relations, times, places and collections.
///
/// A layer is everything one source said about one item: writing it again replaces it, and leaves every other
/// source's alone. A person's rejection of a value hides it whoever wrote it, and survives their reruns.
pub trait Store: Send {
    /// Adds or replaces an item.
    fn put_item(&mut self, item: &Item) -> Result<()>;

    /// The item `id`.
    fn item(&self, id: &str) -> Result<Option<Item>>;

    /// Files the facets a type declares, answering a notice for each id it means differently from a type before it;
    /// that facet is filed as `<type>.<id>`.
    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>>;

    /// The facet filed as `id`.
    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>>;

    /// Replaces what `source` said about `item`: its facet values, relations, times and places. Entities are shared
    /// across items and replaced by id. Every value's source is `source`.
    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()>;

    /// A person (`source`, `person:<id>`) says `item`'s `facet` is not `value`.
    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()>;

    /// The item's facet values that stand: every layer's, less those a person rejected.
    fn values(&self, item: &str) -> Result<Vec<FacetValue>>;

    /// The items a query matches, with their facet counts and the views they fill.
    fn query(&self, query: &Query) -> Result<QueryResult>;

    /// The places of a query's items, counted per cell of the grid at `zoom`.
    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>>;

    /// The query's items counted per `unit` of time ([`crate::times::unit`]), for times of `reason` or of any.
    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>>;

    /// The entities and relations of a query's items.
    fn graph(&self, query: &Query) -> Result<Graph>;

    /// Adds or replaces a collection.
    fn put_collection(&mut self, collection: &Collection) -> Result<()>;

    /// The collection `id`.
    fn collection(&self, id: &str) -> Result<Option<Collection>>;

    /// Sets a manual collection's members, in order.
    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()>;

    /// A collection's items: a smart one's query answers, a manual one's members (in their order when ordered).
    fn collection_items(&self, id: &str) -> Result<Vec<String>>;
}
