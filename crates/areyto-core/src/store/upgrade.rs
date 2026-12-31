//! What brings a catalog of version 14 to version 15.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

use areyto_api::guatiao::{FromValue, Map, Schema, Timestamp, ToValue, Value};
use coqui_db::Value as DbValue;
use coqui_db::records::{self, Filter, Order, RecordSchemaBuilder, RecordTx, Step, Table};

use crate::scan::Readers;
use crate::store::tables::{ReaderRow, Tables};
use crate::{Error, Result};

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
    schema
        .step(15, Step::add_table("plays"))
        .step(15, Step::add_table("readers"))
        .step(15, Step::add_column("artwork", "art_slice"))
        .step(15, Step::add_column("artwork", "art_from_ms"))
        .step(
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

/// The settings family version 14 kept each source's reader versions in, under the source's id.
pub(crate) const READERS_SETTING: &str = "scan_readers";

/// Moves what version 14 kept in [`READERS_SETTING`] to the readers' table and drops the settings, in one write: a
/// step of coqui-db's cannot move rows between tables. Whether there was anything to move; an interrupted opening
/// leaves the settings for the next. A version already in the table is only raised. A setting that reads as no record
/// counts as none, so its source is read again.
pub(crate) fn move_readers(records: &records::Store, t: &Tables) -> Result<bool> {
    let kept = Filter::eq("family", READERS_SETTING);
    if records.read(|tx| {
        Ok::<_, Error>(!tx.exists(&records::Query::table(&t.settings).filter(kept.clone()))?)
    })? {
        return Ok(false);
    }
    records.write(|tx| {
        tx.hold(&[&t.settings, &t.readers])?;
        for setting in tx.find(&t.settings, &kept, &Order::by_key(), usize::MAX)? {
            let setting = setting.row;
            if let Ok(readers) = Readers::from_value(&setting.value) {
                raise_readers_in(tx, t, &setting.id, &readers)?;
            }
        }
        tx.delete_where(&t.settings, &kept)?;
        Ok::<_, Error>(())
    })?;
    Ok(true)
}

/// Raises `source`'s rows to `readers`' versions where those are higher.
pub(crate) fn raise_readers_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    source: &str,
    readers: &Readers,
) -> Result<()> {
    for reader in &readers.layers {
        let key = [DbValue::from(source), DbValue::from(reader.layer.as_str())];
        let kept = tx.get(&t.readers, &key)?;
        if kept
            .as_ref()
            .is_some_and(|kept| kept.row.version >= reader.version)
        {
            continue;
        }
        tx.put(
            &t.readers,
            &ReaderRow {
                source: source.to_string(),
                layer: reader.layer.clone(),
                version: reader.version,
            },
        )?;
    }
    Ok(())
}
