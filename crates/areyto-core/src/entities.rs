//! The graph: entities and the relations between them, for a query's items.

use areyto_api::facets::{Entity, Relation};

/// What the graph view draws.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    /// The entities the edges name, each once, by id.
    pub nodes: Vec<Entity>,
    /// Every relation the items report.
    pub edges: Vec<Relation>,
}
