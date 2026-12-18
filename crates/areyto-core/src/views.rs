//! Which views a result can fill.

/// A list.
pub const LIST: &str = "list";
/// Cards.
pub const CARD: &str = "card";
/// The map: some item has a place.
pub const MAP: &str = "map";
/// The timeline: some item has a time.
pub const TIMELINE: &str = "timeline";
/// The graph: some item reports a relation.
pub const GRAPH: &str = "graph";

/// The views for a result whose items have, or not, places, times and relations: list and card always.
pub fn applicable(places: bool, times: bool, relations: bool) -> Vec<String> {
    [
        (LIST, true),
        (CARD, true),
        (MAP, places),
        (TIMELINE, times),
        (GRAPH, relations),
    ]
    .into_iter()
    .filter(|(_, offered)| *offered)
    .map(|(view, _)| view.to_string())
    .collect()
}
