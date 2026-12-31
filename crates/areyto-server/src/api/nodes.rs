//! The routes a worker uses: check in, claim, renew, send back a result or a failure. Each needs the right
//! `node.work`; a worker holds no database credentials. A job's answer is taken only from the node holding its
//! claim: any other gets `409`, and the job's next holder's answer is the one written.

use areyto_api::guatiao::{FromValue, ToValue, Value};
use areyto_api::kinds::enricher::Enrichment;
use areyto_core::Store as _;
use areyto_core::jobs::{self, Outcome, Work};
use areyto_core::nodes::Node as NodeRecord;

use super::{
    Answer, ApiError, Model, Path, Person, Shared, State, StatusCode, answer, blocking, form_path,
    form_scope, issue, rights, stream_path,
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
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default)]
struct ClaimBody {
    /// The most jobs to answer; at least one.
    limit: usize,
    /// How long the claims last unless renewed, in seconds; at least one.
    lease_s: u64,
    /// Whether idle-priority jobs may be taken.
    idle: bool,
}

/// The body of a renewal.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default)]
struct RenewBody {
    node: String,
    lease_s: u64,
}

/// The body of a failure.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default)]
struct FailBody {
    node: String,
    reason: String,
}

/// The body of a result: `enrichment` (with `model_version`), `hash`, `blocked` or `later` (with `wait_s`); a null
/// `enrichment` is none.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default)]
struct ResultBody {
    node: String,
    hash: Option<String>,
    enrichment: Option<Enrichment>,
    model_version: Option<String>,
    blocked: Option<String>,
    later: Option<String>,
    wait_s: Option<u64>,
}

/// `POST /api/v1/nodes/{id}/claim`: the jobs claimed.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Claimed {
    jobs: Vec<ClaimedJob>,
}

/// A job claimed: the work, the path of its bytes' stream (null when the node reads its source itself), and the path
/// its enricher's form is asked at (null when it reads none).
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct ClaimedJob {
    work: Work,
    path: Value,
    form: Value,
}

fn lease(seconds: u64) -> core::time::Duration {
    core::time::Duration::from_secs(seconds.max(1))
}

fn job_id(id: &str) -> Result<i64, ApiError> {
    id.parse()
        .map_err(|_| ApiError::NotFound(format!("job {id}")))
}

/// `POST /api/v1/nodes/{id}/checkin`: records what node `id` has (a node record); `204`.
async fn check_in(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<NodeRecord>, ApiError>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let Model(record) = body?;
    blocking(move || {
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
    body: Result<Model<ClaimBody>, ApiError>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let Model(asked) = body?;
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
            match jobs::describe(&*store, node.built().providers(), &job) {
                Ok(work) => {
                    let path = if record.sources.contains(&work.source) {
                        None
                    } else {
                        let (ticket, _) =
                            issue(&node, &mut *store, &work.bytes, &person.who.person)?;
                        Some(stream_path(&work.bytes, &ticket))
                    };
                    let built = node.built();
                    let form = match jobs::form_asked(built.providers(), &work.job.task) {
                        None => None,
                        Some(format) => {
                            let scope = form_scope(&work.item.id, format);
                            let (ticket, _) =
                                issue(&node, &mut *store, &scope, &person.who.person)?;
                            Some(form_path(&work.item.id, &ticket))
                        }
                    };
                    answered.push(ClaimedJob {
                        work,
                        path: path.map_or_else(Value::null, Value::from),
                        form: form.map_or_else(Value::null, Value::from),
                    });
                }
                Err(e) => {
                    job.state = jobs::state::FAILED.to_string();
                    job.reason = Some(e.to_string());
                    store.finish(&job, &id)?;
                }
            }
        }
        Ok(answer(Claimed { jobs: answered }))
    })
    .await
}

/// `POST /api/v1/jobs/{id}/renew`: `{node, lease_s}`; `204`, or `409` when the node no longer holds it.
async fn renew(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<RenewBody>, ApiError>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let Model(asked) = body?;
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
    body: Result<Model<ResultBody>, ApiError>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let Model(body) = body?;
    let outcome = if let Some(hash) = body.hash {
        Outcome::Hashed(hash)
    } else if let Some(enrichment) = body.enrichment {
        Outcome::Enriched(Box::new(enrichment), body.model_version)
    } else if let Some(why) = body.blocked {
        Outcome::Blocked(why)
    } else if let Some(why) = body.later {
        let wait = core::time::Duration::from_secs(body.wait_s.unwrap_or(60));
        Outcome::Later(why, wait)
    } else {
        return Err(ApiError::BadRequest(
            "a result carries `enrichment`, `hash`, `blocked` or `later`".to_string(),
        ));
    };
    accept(node, id, body.node, outcome).await
}

/// `POST /api/v1/jobs/{id}/fail`: `{node, reason}`; `204`, or `409` when the node no longer holds it.
async fn fail(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<FailBody>, ApiError>,
) -> Answer {
    person.needs(rights::NODE_WORK)?;
    let id = job_id(&id)?;
    let Model(asked) = body?;
    accept(node, id, asked.node, Outcome::Failed(asked.reason)).await
}

async fn accept(node: Shared, id: i64, from: String, outcome: Outcome) -> Answer {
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
