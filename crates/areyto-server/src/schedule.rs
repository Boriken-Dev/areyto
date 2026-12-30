//! Scans nobody asks for: each library is scanned again once its
//! [`scan_every_s`](areyto_core::library::LibrarySettings::scan_every_s) has passed since its last scan ended, by the
//! node that leads.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;

use areyto_api::guatiao::{FromValue as _, Value};
use areyto_core::Store as _;
use areyto_core::library::Library;

use crate::error::ApiError;
use crate::node::{Node, family};

/// Records that `library` was scanned now, whoever asked.
pub(crate) fn scanned(node: &Node, library: &str) -> Result<(), ApiError> {
    let now = Value::from(node.now());
    node.store().put_setting(family::SCANNED, library, &now)?;
    Ok(())
}

/// Whether `library` is due. One with no scan on record (this build's first start on its catalog, or a library just
/// made) is counted from now, so starting the server scans nothing.
fn due(node: &Node, library: &Library) -> Result<bool, ApiError> {
    let every = i64::try_from(library.settings.scan_every_s).unwrap_or(i64::MAX);
    if every == 0 || library.sources.is_empty() || node.scan_running(&library.id) {
        return Ok(false);
    }
    let last = node.store().setting(family::SCANNED, &library.id)?;
    let now = node.now();
    match last.and_then(|at| i64::from_value(&at).ok()) {
        // A time to come was written by a clock since set back.
        Some(at) if at <= now => Ok(now - at >= every),
        _ => {
            scanned(node, &library.id)?;
            Ok(false)
        }
    }
}

/// Scans the libraries that are due, one after another, while this node leads; which they were.
///
/// # Errors
///
/// When the catalog cannot be read. A scan that fails says so on its task and in the log, and is due again after as
/// long.
pub fn scan_due(node: &Node) -> Result<Vec<String>, ApiError> {
    let mut done = Vec::new();
    for library in node.all_libraries()? {
        if !node.is_leader() {
            break;
        }
        if due(node, &library)? {
            if let Err(why) = crate::api::scan_unasked(node, &library) {
                eprintln!("areyto: the scan of `{}`: {why}", library.id);
            }
            done.push(library.id);
        }
    }
    Ok(done)
}

/// Runs [`scan_due`] every `every`, on a thread of its own.
///
/// # Errors
///
/// When the thread cannot start.
pub fn keep_scanning(node: Arc<Node>, every: Duration) -> Result<(), String> {
    std::thread::Builder::new()
        .name("areyto-schedule".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(every);
                if let Err(e) = scan_due(&node) {
                    eprintln!("areyto: the libraries' scans: {e}");
                }
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}
