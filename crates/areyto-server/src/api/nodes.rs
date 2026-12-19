//! The routes a worker uses: check in, claim, renew, send back a result or a failure. Each needs the right
//! `node.work`; a worker holds no database credentials. A job's answer is taken only from the node holding its
//! claim: any other gets `409`, and the job's next holder's answer is the one written.

use areyto_api::guatiao::FromValue as _;
use areyto_api::kinds::enricher::Enrichment;
use areyto_core::Store as _;
use areyto_core::jobs::{self, Outcome};
use areyto_core::nodes::Node as NodeRecord;

use super::{
    Answer, ApiError, Json, Json_, JsonRejection, Path, Person, Shared, State, StatusCode,
    blocking, from_json, issue, json, rights, stream_path, to_json,
};
use axum::response::IntoResponse as _;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::post;
    axum::Router::new()
        .route("/api/v1/nodes/{id}/checkin", post(check_in))
        .route("/api/v1/nodes/{id}/claim", post(claim))
        .route("/api/v1/jobs/{id}/renew", post(renew))
        .route("/api/v1/jobs/{id}/result", post(result))
        .route("/api/v1/jobs/{id}/fail", post(fail))
}

/// The body of a claim.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct ClaimBody {
    /// The most jobs to answer; at least one.
    limit: usize,
    /// How long the claims last unless renewed, in seconds; at least one.
    lease_s: u64,
    /// Whether idle-priority jobs may be taken.
    idle: bool,
}

/// The body of a renewal.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct RenewBody {
    node: String,
    lease_s: u64,
}

/// The body of a failure.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct FailBody {
    node: String,
    reason: String,
}

fn lease(seconds: u64) -> core::time::Duration {
    core::time::Duration::from_secs(seconds.max(1))
}

fn job_id(id: &str) -> Result<i64, ApiError> {
    id.parse()
        .map_err(|_| ApiError::NotFound(format!("job {id}")))
}

fn parse_body<T: serde::de::DeserializeOwned>(
    body: Result<Json<Json_>, JsonRejection>,
) -> Result<(Json_, T), ApiError> {
    let Json(body) = body?;
    let parsed =
        serde_json::from_value(body.clone()).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok((body, parsed))
}

/// `POST /api/v1/nodes/{id}/checkin`: records what node `id` has (a node record); `204`.
async fn check_in(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Json<Json_>, JsonRejection>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let Json(body) = body?;
    let value = from_json(&body)?;
    blocking(move || {
        let record =
            NodeRecord::from_value(&value).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        if record.id != id {
            return Err(ApiError::BadRequest(format!(
                "the record names node `{}`, the path `{id}`",
                record.id
            )));
        }
        node.store().put_node(&record)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `POST /api/v1/nodes/{id}/claim`: claims up to `limit` jobs node `id` can run, as it last checked in. Each is
/// `{work, path}`: the job with what it reads, and, when the node does not read the job's source itself, the path of
/// a stream of its bytes with a ticket.
async fn claim(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Json<Json_>, JsonRejection>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let (_, asked) = parse_body::<ClaimBody>(body)?;
    blocking(move || {
        let mut store = node.store();
        let record = store
            .nodes()?
            .into_iter()
            .find(|n| n.id == id)
            .ok_or_else(|| ApiError::NotFound(format!("node {id}; it checks in first")))?;
        // Any source this server reads, the node reads too, through the stream API.
        let mut reaches = record.clone();
        for (source, _) in &node.built().providers().sources {
            if !reaches.sources.contains(source) {
                reaches.sources.push(source.clone());
            }
        }
        let claimed = store.claim(
            &reaches,
            lease(asked.lease_s),
            asked.limit.max(1),
            asked.idle,
        )?;
        let mut answered = Vec::new();
        for mut job in claimed {
            match jobs::describe(&*store, &job) {
                Ok(work) => {
                    let path = if record.sources.contains(&work.source) {
                        None
                    } else {
                        let (ticket, _) =
                            issue(&node, &mut *store, &work.bytes, &person.who.person)?;
                        Some(stream_path(&work.bytes, &ticket))
                    };
                    answered.push(json!({ "work": to_json(&work), "path": path }));
                }
                Err(e) => {
                    job.state = jobs::state::FAILED.to_string();
                    job.reason = Some(e.to_string());
                    store.finish(&job, &id)?;
                }
            }
        }
        Ok(json(json!({ "jobs": answered })))
    })
    .await
}

/// `POST /api/v1/jobs/{id}/renew`: `{node, lease_s}`; `204`, or `409` when the node no longer holds it.
async fn renew(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Json<Json_>, JsonRejection>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let (_, asked) = parse_body::<RenewBody>(body)?;
    blocking(move || {
        if node.store().renew(id, &asked.node, lease(asked.lease_s))? {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Err(not_held(id, &asked.node))
        }
    })
    .await
}

/// `POST /api/v1/jobs/{id}/result`: `{node, enrichment, model_version}` or `{node, hash}`; `204`, or `409` when the
/// node no longer holds it. Parts the enrichment adds get their own jobs.
async fn result(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Json<Json_>, JsonRejection>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let Json(body) = body?;
    let from = body["node"].as_str().unwrap_or_default().to_string();
    let outcome = if let Some(hash) = body["hash"].as_str() {
        Outcome::Hashed(hash.to_string())
    } else if body.get("enrichment").is_some_and(|e| !e.is_null()) {
        let enrichment = Enrichment::from_value(&from_json(&body["enrichment"])?)
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let version = body["model_version"].as_str().map(str::to_string);
        Outcome::Enriched(Box::new(enrichment), version)
    } else {
        return Err(ApiError::BadRequest(
            "a result carries `enrichment` or `hash`".to_string(),
        ));
    };
    answer(node, id, from, outcome).await
}

/// `POST /api/v1/jobs/{id}/fail`: `{node, reason}`; `204`, or `409` when the node no longer holds it.
async fn fail(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Json<Json_>, JsonRejection>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let (_, asked) = parse_body::<FailBody>(body)?;
    answer(node, id, asked.node, Outcome::Failed(asked.reason)).await
}

async fn answer(node: Shared, id: i64, from: String, outcome: Outcome) -> Answer {
    blocking(move || {
        let built = node.built();
        let scheduler = node.scheduler();
        let mut store = node.store();
        let Some((_, parts)) =
            scheduler.accept(&mut *store, built.providers(), &from, id, outcome)?
        else {
            return Err(not_held(id, &from));
        };
        if !parts.is_empty() {
            scheduler.queue_new(&mut *store, built.providers(), &parts)?;
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

fn not_held(id: i64, node: &str) -> ApiError {
    ApiError::Conflict(format!("node `{node}` does not hold job {id}"))
}
