//! The server itself, for who manages it: this process, the catalog's nodes, the catalog, the jobs and why some
//! failed, the room on the disks written to, and what areyto.cfg says.

extern crate alloc;

use alloc::collections::BTreeMap;
use std::path::Path;

use areyto_api::guatiao::{FromValue, Schema, ToValue, Value};
use areyto_core::Store as _;
use areyto_core::jobs::state;
use areyto_core::nodes;
use axum::extract::State;

use super::{Answer, ApiError, Model, Person, Shared, answer, blocking};
use crate::access::rights;
use crate::node::Node;

/// The failed jobs listed, at most; the count says how many there are.
const LISTED: usize = 100;

/// The jobs queued again in one write: between two, whoever waits for the catalog has it.
const QUEUED_AT_ONCE: usize = 500;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/v1/server", get(server))
        .route("/api/v1/jobs/retry", post(retry))
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Server {
    version: String,
    uptime_s: u64,
    nodes: Vec<Member>,
    catalog: Option<Catalog>,
    /// How many jobs are in each state.
    jobs: BTreeMap<String, u64>,
    failed: Vec<Failed>,
    disks: Vec<Disk>,
    config: Option<Configured>,
}

/// A node of the catalog.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Member {
    id: String,
    /// Whether it holds the lease of once-only work.
    leader: bool,
    /// Whether it is the one answering.
    this: bool,
    /// When it last checked in, in seconds since the Unix epoch.
    seen: Option<i64>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Catalog {
    /// `sqlite`, `postgres`, ...
    kind: String,
    /// Where it is, with no password.
    location: String,
    version: i64,
    /// Its files' bytes; none for one on a database server.
    size: Option<u64>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Failed {
    id: i64,
    item: String,
    title: Option<String>,
    task: String,
    reason: Option<String>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Disk {
    path: String,
    free: Option<u64>,
    total: Option<u64>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Configured {
    file: Option<String>,
    says: Value,
}

fn catalog(node: &Node) -> Option<Catalog> {
    let location = &node.launch()?.catalog;
    let size = location.file_path().and_then(|file| {
        let mut log = file.as_os_str().to_owned();
        log.push("-wal");
        let held = std::fs::metadata(file).ok()?.len();
        Some(held + std::fs::metadata(Path::new(&log)).map_or(0, |m| m.len()))
    });
    Some(Catalog {
        kind: format!("{:?}", location.dialect()).to_lowercase(),
        location: location.redacted(),
        version: areyto_core::store::CATALOG_VERSION,
        size,
    })
}

fn said(node: &Node) -> Result<Server, ApiError> {
    let (own, _) = node.identity();
    let store = node.store();
    let leader = store
        .leases(|leases, tx| leases.current(tx, nodes::LEADER))?
        .map(|lease| lease.holder().to_string());
    let members = store
        .nodes()?
        .into_iter()
        .map(|member| Member {
            leader: leader.as_deref() == Some(member.id.as_str()),
            this: member.id == own.id,
            seen: member.seen.map(|ms| ms / 1000),
            id: member.id,
        })
        .collect();
    let mut jobs = BTreeMap::new();
    for state in [
        state::QUEUED,
        state::WAITING,
        state::RUNNING,
        state::DONE,
        state::FAILED,
        state::STALE,
        state::BLOCKED,
    ] {
        jobs.insert(state.to_string(), store.job_count(state)?);
    }
    let mut failed = Vec::new();
    for job in store.first_jobs(state::FAILED, LISTED)? {
        failed.push(Failed {
            id: job.id,
            title: store.item(&job.item)?.and_then(|item| item.title),
            item: job.item,
            task: job.task,
            reason: job.reason,
        });
    }
    drop(store);
    let launch = node.launch();
    let disks = launch
        .map(|launch| launch.writes.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|folder| Disk {
            path: folder.display().to_string(),
            free: fs4::available_space(folder).ok(),
            total: fs4::total_space(folder).ok(),
        })
        .collect();
    Ok(Server {
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_s: node.uptime().as_secs(),
        nodes: members,
        catalog: catalog(node),
        jobs,
        failed,
        disks,
        config: launch.map(|launch| Configured {
            file: launch.file.as_ref().map(|file| file.display().to_string()),
            says: launch.says.clone(),
        }),
    })
}

async fn server(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || Ok(answer(said(&node)?))).await
}

/// `POST /api/v1/jobs/retry`: the failed job `id` queued again, or every failed one when none is named.
#[derive(Debug, FromValue, ToValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Retry {
    id: Option<i64>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Queued {
    queued: u64,
}

async fn retry(
    State(node): State<Shared>,
    person: Person,
    body: Result<Model<Retry>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(retry) = body?;
    blocking(move || {
        let mut jobs = match retry.id {
            Some(id) => vec![
                node.store()
                    .job(id)?
                    .filter(|job| job.state == state::FAILED)
                    .ok_or_else(|| ApiError::NotFound(format!("failed job {id}")))?,
            ],
            None => node.store().jobs(Some(state::FAILED))?,
        };
        for job in &mut jobs {
            job.state = state::QUEUED.to_string();
            job.reason = None;
            job.node = None;
            job.lease_until = None;
            job.not_before = None;
        }
        for some in jobs.chunks(QUEUED_AT_ONCE) {
            node.store().put_jobs(some)?;
        }
        Ok(answer(Queued {
            queued: jobs.len() as u64,
        }))
    })
    .await
}
