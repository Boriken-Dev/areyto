//! The graph: entities and the relations between them, for a query's items.

use areyto_api::facets::{Entity, Relation};
use areyto_api::guatiao::ToValue;

/// What the graph view draws.
#[derive(Debug, Clone, Default, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Graph {
    /// The entities the edges name, each once, by id.
    pub nodes: Vec<Entity>,
    /// Every relation the items report.
    pub edges: Vec<Relation>,
}
