//! The jobs' queue on coqui-db's claims: a claim reads the lanes present, keeps those its node may take, and takes
//! jobs of those lanes by the queue's index, stopping at its limit; a job that requires a task of its item still
//! queued, running or waiting is `waiting`, outside every claim, until none is.
//!
//! Every write here holds the jobs table's counter before it reads (`RecordTx::hold`), so two writers of the queue
//! never decide on what the other has not yet committed: a job queued as waiting while the one it requires ends is
//! seen by whichever of the two comes second.

use alloc::collections::BTreeSet;
use core::time::Duration;

use coqui_db::Value as DbValue;
use coqui_db::records::{Claims, Expr, Filter, Order, RecordTx, Stored};

use crate::Result;
use crate::jobs::{Job, priority, state};
use crate::nodes::{Needs, Node};
use crate::store::tables::{JOB_ID, JobRow, LeaseRow, Tables};

/// The most branches one claim splits into: each of its two states with each of up to 64 lanes.
const BRANCHES: usize = 128;

/// How many lanes a claim asks for first; four times as many each time there were more.
const FIRST_LANES: usize = 64;

/// What a finish renews a lapsed claim nobody took by, before it writes the outcome and lets the claim go.
const FINISHING: Duration = Duration::from_secs(60);

/// The states of a job not yet run: which of the two is the store's to say.
const PENDING: [&str; 2] = [state::QUEUED, state::WAITING];

/// The states of a job that one requiring its task waits for.
const ACTIVE: [&str; 3] = [state::QUEUED, state::RUNNING, state::WAITING];

/// The lease row whose presence says the jobs a build before records version 14 queued have been sorted into queued
/// and waiting; never held.
pub(crate) const SORTED: &str = "areyto:queue-waiting";

/// The queue's order: higher priority first, then the order jobs were added in.
pub(crate) fn by_priority() -> Order {
    Order::desc("priority").then_asc(JOB_ID)
}

fn key(id: i64) -> [DbValue; 1] {
    [DbValue::from(id)]
}

/// The claims on the jobs: queued jobs, and running ones whose claim lapsed or never was, highest priority first, then
/// oldest. A claim makes its jobs `running` and counts the attempt.
pub(crate) fn claims(t: &Tables) -> Result<Claims<JobRow>> {
    Ok(Claims::new(&t.jobs, "node", "lease_until")?
        .ready(Filter::in_list("state", [state::QUEUED, state::RUNNING]))
        .order(by_priority())
        .set(&[
            ("state", Expr::value(state::RUNNING)),
            ("attempts", Expr::column("attempts").add(Expr::value(1_i64))),
        ])
        .branch_limit(BRANCHES))
}

/// The jobs that may run now: not waiting out a time, by the database's clock; idle-priority ones only when `idle`.
fn due(idle: bool) -> Filter {
    let due = Filter::is_null("not_before").or(Expr::column("not_before").le(Expr::now()));
    if idle {
        due
    } else {
        due.and(Filter::gt("priority", priority::IDLE))
    }
}

/// Every lane with a job `claims` could take now.
fn lanes(tx: &mut RecordTx<'_>, claims: &Claims<JobRow>) -> Result<Vec<String>> {
    let mut max = FIRST_LANES;
    loop {
        let lanes = claims.lanes(tx, "lane", max)?;
        if !lanes.more {
            return Ok(lanes.values);
        }
        max = max.saturating_mul(4);
    }
}

/// The claim `node` makes now: of the lanes present, those whose needs it meets; `None` when it meets none.
pub(crate) fn claim_of(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    node: &Node,
    idle: bool,
) -> Result<Option<Claims<JobRow>>> {
    let claims = claims(t)?.ready(due(idle));
    let lanes: Vec<String> = lanes(tx, &claims)?
        .into_iter()
        .filter(|lane| Needs::from_lane(lane).is_some_and(|needs| node.meets(&needs)))
        .collect();
    Ok((!lanes.is_empty()).then(|| claims.ready(Filter::in_list("lane", lanes))))
}

/// Up to `limit` jobs for `node`, as [`crate::Store::claim`] says.
pub(crate) fn claim_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    node: &Node,
    lease: Duration,
    limit: usize,
    idle: bool,
) -> Result<Vec<Job>> {
    tx.hold(&[&t.jobs])?;
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(claims) = claim_of(tx, t, node, idle)? else {
        return Ok(Vec::new());
    };
    claims
        .claim(tx, &node.id, lease, limit)?
        .rows
        .into_iter()
        .map(|stored| stored.row.job())
        .collect()
}

/// The job `id` as read, when `node` holds it running, its claim lapsed or not.
fn running_by(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    id: i64,
    node: &str,
) -> Result<Option<Stored<JobRow>>> {
    Ok(tx.get(&t.jobs, &key(id))?.filter(|stored| {
        stored.row.state == state::RUNNING && stored.row.node.as_deref() == Some(node)
    }))
}

/// Moves `node`'s claim on job `id` to now plus `lease`, as [`crate::Store::renew`] says.
pub(crate) fn renew_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    id: i64,
    node: &str,
    lease: Duration,
) -> Result<bool> {
    tx.hold(&[&t.jobs])?;
    if running_by(tx, t, id, node)?.is_none() {
        return Ok(false);
    }
    Ok(claims(t)?.renew(tx, node, &[&key(id)], lease)? == 1)
}

/// Writes the outcome of `job` while `node` holds it, as [`crate::Store::finish`] says, and moves the jobs of its item
/// between queued and waiting.
pub(crate) fn finish_in(tx: &mut RecordTx<'_>, t: &Tables, job: &Job, node: &str) -> Result<bool> {
    tx.hold(&[&t.jobs])?;
    if running_by(tx, t, job.id, node)?.is_none() {
        return Ok(false);
    }
    let claims = claims(t)?;
    let key = key(job.id);
    // A claim that lapsed and that nobody took is still `node`'s: live again, so the outcome is written under it.
    claims.renew(tx, node, &[&key], FINISHING)?;
    let again = PENDING.contains(&job.state.as_str());
    let mut row = JobRow::of(job)?;
    if again {
        row.state = state::QUEUED.to_string();
    }
    let set = [("state", Expr::value(row.state.as_str()))];
    if !claims.update_held(tx, node, &key, &set, again)? {
        return Ok(false);
    }
    // An ended job keeps the node that ran it; one queued again is let go.
    row.node = (!again).then(|| node.to_string());
    row.lease_until = None;
    tx.put(&t.jobs, &row)?;
    settle(tx, t, &row.item)?;
    Ok(true)
}

/// Stores `job`, a new one when its id is 0, and answers its id. A job not yet run is waiting when a task it requires
/// is queued, running or waiting for its item, else queued; the item's jobs that require its task wait for it, or no
/// longer, as its state says.
pub(crate) fn put_in(tx: &mut RecordTx<'_>, t: &Tables, job: &Job) -> Result<i64> {
    tx.hold(&[&t.jobs])?;
    let mut row = JobRow::of(job)?;
    let others: Vec<JobRow> = of_item(tx, t, &row.item)?
        .into_iter()
        .filter(|other| job.id == 0 || other.id != job.id)
        .collect();
    let mut active = active_tasks(&others);
    if ACTIVE.contains(&row.state.as_str()) {
        active.insert(row.task.clone());
    }
    if PENDING.contains(&row.state.as_str()) {
        row.state = pending_state(&row, &active).to_string();
    }
    // A job under an id of its own keeps it, and the ids the database gives later are past it.
    let id = if job.id == 0 {
        tx.insert_assigned(&t.jobs, &row)?.key
    } else {
        tx.put(&t.jobs, &row)?;
        job.id
    };
    restate(tx, t, &others, &active)?;
    Ok(id)
}

/// The jobs of `item`, by id.
fn of_item(tx: &mut RecordTx<'_>, t: &Tables, item: &str) -> Result<Vec<JobRow>> {
    Ok(tx
        .find(
            &t.jobs,
            &Filter::eq("item", item),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .map(|stored| stored.row)
        .collect())
}

/// The tasks of `jobs` that a job requiring one waits for.
fn active_tasks(jobs: &[JobRow]) -> BTreeSet<String> {
    jobs.iter()
        .filter(|j| ACTIVE.contains(&j.state.as_str()))
        .map(|j| j.task.clone())
        .collect()
}

/// Waiting when a task `job` requires is among `active`, else queued.
fn pending_state(job: &JobRow, active: &BTreeSet<String>) -> &'static str {
    if job.requires.iter().any(|task| active.contains(task)) {
        state::WAITING
    } else {
        state::QUEUED
    }
}

/// Writes the state each of `jobs` not yet run should have with `active` where it has another. Only queued and
/// waiting change, and both are active, so one pass settles them.
fn restate(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    jobs: &[JobRow],
    active: &BTreeSet<String>,
) -> Result<()> {
    for job in jobs {
        if !PENDING.contains(&job.state.as_str()) {
            continue;
        }
        let wanted = pending_state(job, active);
        if job.state != wanted {
            tx.update_where(
                &t.jobs,
                &Filter::eq(JOB_ID, job.id).and(Filter::eq("state", job.state.as_str())),
                &[("state", Expr::value(wanted))],
            )?;
        }
    }
    Ok(())
}

/// Moves the jobs of `item` between queued and waiting as what they require stands now.
fn settle(tx: &mut RecordTx<'_>, t: &Tables, item: &str) -> Result<()> {
    let jobs = of_item(tx, t, item)?;
    let active = active_tasks(&jobs);
    restate(tx, t, &jobs, &active)
}

/// Whether the jobs a build before records version 14 queued are still to be sorted into queued and waiting.
pub(crate) fn behind(tx: &mut RecordTx<'_>, t: &Tables) -> Result<bool> {
    Ok(tx.get(&t.leases, &[DbValue::from(SORTED)])?.is_none())
}

/// Sorts every queued job into queued and waiting, as a build before records version 14 did not, once.
pub(crate) fn catch_up_in(tx: &mut RecordTx<'_>, t: &Tables) -> Result<()> {
    tx.hold(&[&t.jobs, &t.leases])?;
    if tx.get(&t.leases, &[DbValue::from(SORTED)])?.is_some() {
        return Ok(());
    }
    let items: BTreeSet<String> = tx
        .find(
            &t.jobs,
            &Filter::eq("state", state::QUEUED),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .filter(|stored| !stored.row.requires.is_empty())
        .map(|stored| stored.row.item)
        .collect();
    for item in &items {
        settle(tx, t, item)?;
    }
    tx.insert(
        &t.leases,
        &LeaseRow {
            name: SORTED.to_string(),
            holder: String::new(),
            until: 0,
        },
    )?;
    Ok(())
}

/// The claims over the jobs in `state`, of those idle-priority only when `idle`: what [`Claims::lanes`] reads them
/// by.
fn in_state(t: &Tables, job_state: &str, idle: bool) -> Result<Claims<JobRow>> {
    let mut ready = Filter::eq("state", job_state);
    if !idle {
        ready = ready.and(Filter::gt("priority", priority::IDLE));
    }
    Ok(Claims::new(&t.jobs, "node", "lease_until")?.ready(ready))
}

/// What the jobs in `state` need, each once, as [`crate::Store::job_needs`] says.
pub(crate) fn needs_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    job_state: &str,
    idle: bool,
) -> Result<Vec<Needs>> {
    lanes(tx, &in_state(t, job_state, idle)?)?
        .iter()
        .map(|lane| {
            Needs::from_lane(lane).ok_or_else(|| {
                crate::Error::Invalid(format!("a job's lane no needs write: '{lane}'"))
            })
        })
        .collect()
}

/// The jobs in `state` that need what `needs` asks, as [`crate::Store::jobs_needing`] says.
pub(crate) fn needing_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    job_state: &str,
    needs: &Needs,
    idle: bool,
) -> Result<Vec<Job>> {
    let mut filter = Filter::eq("state", job_state).and(Filter::eq("lane", needs.lane()));
    if !idle {
        filter = filter.and(Filter::gt("priority", priority::IDLE));
    }
    tx.find(&t.jobs, &filter, &by_priority(), usize::MAX)?
        .into_iter()
        .map(|stored| stored.row.job())
        .collect()
}
