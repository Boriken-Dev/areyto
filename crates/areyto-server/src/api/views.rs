//! What a client draws its views from: the content types' descriptions (card shapes, list columns, facet titles),
//! the timeline's histogram and the graph of a query's items. Each needs `list`.

use areyto_api::guatiao::ToValue;
use areyto_api::kinds::content_type::ContentTypeInfo;
use areyto_core::Store as _;
use areyto_core::entities::Graph;
use areyto_core::times::{self, Bucket};

use super::{
    Answer, Params, Person, QueryRejection, Shared, State, answer, blocking, parsed, rights,
};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::get;
    axum::Router::new()
        .route("/api/v1/types", get(types))
        .route("/api/v1/timeline", get(timeline))
        .route("/api/v1/graph", get(graph))
}

/// `GET /api/v1/types`: every content type loaded, as it describes itself, by id.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Types {
    types: Vec<ContentTypeInfo>,
}

async fn types(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::LIST)?;
    let built = node.built();
    let mut types: Vec<ContentTypeInfo> = built
        .providers()
        .content_types
        .iter()
        .map(|registered| registered.info.clone())
        .collect();
    types.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(answer(Types { types }))
}

/// `q` (the text query), `unit` (`year` unless given) and `reason` (a time's reason; any when absent).
#[derive(Debug, Default, serde::Deserialize)]
struct TimelineParams {
    q: Option<String>,
    unit: Option<String>,
    reason: Option<String>,
}

/// `GET /api/v1/timeline`: the unit counted in, and how many of the query's items have a time in each bucket.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Timeline {
    unit: String,
    buckets: Vec<Bucket>,
}

async fn timeline(
    State(node): State<Shared>,
    person: Person,
    p: Result<Params<TimelineParams>, QueryRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let Params(p) = p?;
    blocking(move || {
        let query = parsed(p.q.as_deref(), &person)?;
        let unit = p.unit.unwrap_or_else(|| times::unit::YEAR.to_string());
        let buckets = node.store().histogram(&query, &unit, p.reason.as_deref())?;
        Ok(answer(Timeline { unit, buckets }))
    })
    .await
}

/// `q`, the text query.
#[derive(Debug, Default, serde::Deserialize)]
struct GraphParams {
    q: Option<String>,
}

async fn graph(
    State(node): State<Shared>,
    person: Person,
    p: Result<Params<GraphParams>, QueryRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let Params(p) = p?;
    blocking(move || {
        let query = parsed(p.q.as_deref(), &person)?;
        let graph: Graph = node.store().graph(&query)?;
        Ok(answer(graph))
    })
    .await
}
