//! Providers' own tables as a person names one, for the API and `areyto records`: by its name in the database
//! (`r_type_pcap_flows`) or its record schema's name (`areyto:type:pcap/flows`). A dropped table is named by neither.

use areyto_core::{RecordTable, Store};

/// The tables the catalog keeps that are not dropped, by name.
///
/// # Errors
///
/// When the catalog cannot be read.
pub fn kept(store: &dyn Store) -> areyto_core::Result<Vec<RecordTable>> {
    Ok(store
        .record_tables()?
        .into_iter()
        .filter(|t| !t.dropped)
        .collect())
}

/// The table `named` names, if the catalog keeps one.
///
/// # Errors
///
/// When the catalog cannot be read.
pub fn find(store: &dyn Store, named: &str) -> areyto_core::Result<Option<RecordTable>> {
    Ok(kept(store)?
        .into_iter()
        .find(|t| t.table == named || t.name == named))
}

/// Drops the table `named` names: its rows and their facet values go at once, the table when the catalog is next
/// opened. The table dropped, or `None` when there was none.
///
/// # Errors
///
/// When the catalog cannot be read or changed.
pub fn drop(store: &mut dyn Store, named: &str) -> areyto_core::Result<Option<RecordTable>> {
    let Some(table) = find(store, named)? else {
        return Ok(None);
    };
    Ok(store
        .drop_records(&table.layer, &table.record)?
        .then_some(table))
}
