//! What one `areyto serve` process does on its catalog: `web` serves the HTTP API, `worker` claims and runs queued
//! jobs in the background. Several processes on one shared catalog split the roles between them; every one holds
//! a try for the leader lease, and a scan in a process without `worker` only queues its jobs.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;

use areyto_core::DbStore;

use crate::node::Node;

/// Serves the HTTP API: the routes, the event stream, scans asked of it.
pub const WEB: &str = "web";
/// Claims and runs the catalog's queued jobs, as this node, in the background.
pub const WORKER: &str = "worker";
/// Every role, the default.
pub const ALL: [&str; 2] = [WEB, WORKER];

/// Refuses an unknown role, naming it, and no role at all.
///
/// # Errors
///
/// Why, naming the role and the known ones.
pub fn check(roles: &[String]) -> Result<(), String> {
    if let Some(unknown) = roles.iter().find(|r| !ALL.contains(&r.as_str())) {
        return Err(format!(
            "`[server] roles`: unknown role `{unknown}`; the roles are {}",
            ALL.join(", ")
        ));
    }
    if roles.is_empty() {
        return Err(format!(
            "`[server] roles` names no role; give one or more of {}",
            ALL.join(", ")
        ));
    }
    Ok(())
}

/// Whether `roles` holds `role`.
pub fn has(roles: &[String], role: &str) -> bool {
    roles.iter().any(|r| r == role)
}

/// Runs the catalog's queued jobs as `node` on `store`, a connection of its own, on a thread of its own: claims until
/// nothing it can run is left, then waits `idle` and asks again. Idle-priority jobs are taken only in the compute
/// profile's idle hours, counted in UTC.
/// The providers are built again first whenever another process changed their settings ([`Node::refresh`]).
///
/// # Errors
///
/// When the thread cannot start.
pub fn work(node: Arc<Node>, mut store: DbStore, idle: Duration) -> Result<(), String> {
    std::thread::Builder::new()
        .name("areyto-worker".to_string())
        .spawn(move || {
            loop {
                if let Err(e) = node.refresh() {
                    eprintln!("areyto: the worker's providers: {e}");
                }
                let built = node.built();
                let scheduler = node.scheduler();
                let idle_now = scheduler.profile.is_idle(utc_hour());
                if let Err(e) = scheduler.run(&mut store, built.providers(), idle_now) {
                    eprintln!("areyto: the worker: {e}");
                }
                std::thread::sleep(idle);
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Runs the catalog's queued lookups (metadata from a service or another catalog, `areyto_core::lookup`) as `node` on
/// `store`, a connection of its own, on a thread of its own, apart from enrichment: a lookup paced by its service never
/// holds up a job on this machine's devices. Claims until nothing it may run now is left, then waits `idle`.
///
/// # Errors
///
/// When the thread cannot start.
pub fn look_up(node: Arc<Node>, mut store: DbStore, idle: Duration) -> Result<(), String> {
    std::thread::Builder::new()
        .name("areyto-lookups".to_string())
        .spawn(move || {
            loop {
                let built = node.built();
                let run = node
                    .all_libraries()
                    .map_err(|e| e.to_string())
                    .and_then(|libraries| {
                        node.lookups()
                            .run(&mut store, built.providers(), &libraries)
                            .map_err(|e| e.to_string())
                    });
                if let Err(e) = run {
                    eprintln!("areyto: the lookups: {e}");
                }
                std::thread::sleep(idle);
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Builds `node`'s providers again every `every` when another process on the catalog changed their settings, on a
/// thread of its own: what a web process on a shared catalog needs to stream and scan a source another added.
///
/// # Errors
///
/// When the thread cannot start.
pub fn follow_settings(node: Arc<Node>, every: Duration) -> Result<(), String> {
    std::thread::Builder::new()
        .name("areyto-settings".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(every);
                if let Err(e) = node.refresh() {
                    eprintln!("areyto: the providers' settings: {e}");
                }
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The hour of the day, 0 to 23, in UTC.
fn utc_hour() -> u8 {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    u8::try_from(seconds / 3600 % 24).unwrap_or(0)
}
