//! Named leases: one holder at a time, for as long as it renews. The `leader` lease decides which
//! node runs the work that must run once (scheduled scans, change feeds, model refresh, purging).

use core::time::Duration;

use crate::Result;
use crate::store::Store;

/// The lease the node running once-only work holds.
pub const LEADER: &str = "leader";

/// Takes lease `name` for `holder` when it is free or lapsed, or renews it when `holder` holds it;
/// whether `holder` holds it now, for `ttl`.
///
/// # Errors
///
/// When the store fails.
pub fn acquire(store: &mut dyn Store, name: &str, holder: &str, ttl: Duration) -> Result<bool> {
    store.hold_lease(name, holder, ttl, true)
}

/// Extends lease `name` by `ttl` when `holder` still holds it; `false` when another took it.
///
/// # Errors
///
/// When the store fails.
pub fn renew(store: &mut dyn Store, name: &str, holder: &str, ttl: Duration) -> Result<bool> {
    store.hold_lease(name, holder, ttl, false)
}

/// Lets lease `name` go when `holder` holds it.
///
/// # Errors
///
/// When the store fails.
pub fn release(store: &mut dyn Store, name: &str, holder: &str) -> Result<()> {
    store.release_lease(name, holder)
}

/// Who holds lease `name` until it lapses; `None` when nobody does.
///
/// # Errors
///
/// When the store fails.
pub fn holder(store: &dyn Store, name: &str) -> Result<Option<String>> {
    store.lease_holder(name)
}
