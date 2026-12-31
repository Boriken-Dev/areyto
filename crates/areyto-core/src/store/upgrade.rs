//! What brings a catalog of version 14 to version 15.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

use areyto_api::guatiao::{FromValue, Map, Schema, Timestamp, ToValue, Value};
use coqui_db::records::{RecordSchemaBuilder, Step, Table};

/// A lease as version 14 kept it.
#[derive(Debug, Clone, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct LeaseV14 {
    name: String,
    holder: String,
    until: i64,
}

/// `schema` with the steps to version 15; `ran` is set as they rewrite a catalog's rows.
pub(crate) fn steps(schema: RecordSchemaBuilder, ran: &Arc<AtomicBool>) -> RecordSchemaBuilder {
    let ran = Arc::clone(ran);
    let leases = Table::new::<LeaseV14>("leases").key(&["name"]);
    // Every lease is let go: who holds one is asked again by the processes that are running.
    schema.step(15, Step::add_table("plays")).step(
        15,
        Step::copy(&leases, "leases", move |row| {
            ran.store(true, Ordering::Relaxed);
            // As coqui-db's own record of a lease, which cannot be built outside it.
            let mut free = Map::new();
            free.set("name", LeaseV14::from_value(&row)?.name);
            free.set("holder", "");
            let epoch = Timestamp::from_unix(0, 0).and_then(|at| at.to_value());
            free.set("expires", epoch.expect("the epoch as a value"));
            free.set("term", 0_i64);
            Ok(Value::from(free))
        }),
    )
}
