//! A catalog older than the oldest the store opens (records version 14) is refused, naming its version and what brings it
//! up, and left as it was. A new catalog keeps each model as a column per field. Runs on the backend the run chose
//! (`AREYTO_TEST_POSTGRES_URL`).

mod common;

use areyto_core::Error;
use common::*;
use coqui_db::Database;

/// The build a refusal names, the last that upgrades an older catalog.
const UPGRADES: &str = "103d36ae";

/// The first number `sql` answers.
fn number(db: &Database, sql: &str) -> i64 {
    db.read_one(sql, &[]).expect("an answer")[0]
        .int(0)
        .expect("a number")
}

/// The version of the catalog's records, as kept.
fn records_version(db: &Database) -> i64 {
    number(
        db,
        "SELECT version FROM coqui_db_schema WHERE name = 'areyto-catalog'",
    )
}

/// The message of the store's refusal to open `db`, an older catalog's.
fn refusal(db: &TempDb) -> String {
    match db.try_open(areyto_core::Settings::default()) {
        Err(Error::Invalid(message)) => message,
        Err(other) => panic!("refused otherwise: {other}"),
        Ok(_) => panic!("an older catalog opened"),
    }
}

#[test]
fn a_catalog_older_than_version_14_is_refused_by_its_version_and_left_as_it_was() {
    let db = TempDb::new("older-records");
    let mut store = db.open();
    add(&mut store, &["a"]);
    drop(store);
    let raw = db.raw();
    for version in [2, 13] {
        raw.write(|tx| {
            tx.batch(&format!(
                "UPDATE coqui_db_schema SET version = {version} WHERE name = 'areyto-catalog'"
            ))
        })
        .expect("the version an older build left");
        let message = refusal(&db);
        assert!(
            message.contains(&format!("areyto-catalog are at version {version};"))
                && message.contains("at version 15 (")
                && message.contains(UPGRADES),
            "{message}"
        );
        assert_eq!(records_version(&raw), version, "left as it was");
        assert_eq!(number(&raw, "SELECT count(*) FROM items"), 1);
    }
}

/// Every column of bytes a new catalog holds, by table: a nested field of a record, kept in the wire encoding.
const BYTES_COLUMNS: &[(&str, &str)] = &[
    ("access_records", "record"),
    ("artwork", "art_slice"),
    ("collections", "query"),
    ("entities", "merged_from"),
    ("entities", "properties"),
    // An event is kept for an hour at most, as the value it was sent as.
    ("events", "event"),
    // An id that is not text, as it was given.
    ("external_ids", "value"),
    ("facet_defs", "applies_to"),
    ("facet_defs", "use_for"),
    ("facet_values", "value_anchor"),
    // The value itself, of the kind its facet declares.
    ("facet_values", "value_value"),
    ("items", "art"),
    ("items", "icon"),
    ("items", "positions"),
    ("items", "shape_live"),
    ("items", "shape_sequence"),
    ("items", "shape_stream"),
    ("items", "shape_toc"),
    ("jobs", "requires"),
    // A record of a part, whose fields the core does not know.
    ("layer_children", "child"),
    // A field of a record that is neither text, a number, a bool nor a list of them.
    ("layer_fields", "value"),
    ("layer_positions", "at_set"),
    ("links", "candidates"),
    ("nodes", "converters"),
    ("nodes", "devices"),
    ("nodes", "interfaces"),
    ("nodes", "networks"),
    ("nodes", "services"),
    ("nodes", "sources"),
    ("people", "person_ids"),
    ("places", "place_geometry"),
    ("places", "place_name"),
    ("playlists", "entries"),
    // A provider's table as declared, kept so the table is read without its provider.
    ("record_tables", "indexes"),
    ("record_tables", "key"),
    ("record_tables", "schema"),
    ("relations", "relation_anchor"),
    ("relations", "relation_facets"),
    ("settings", "value"),
];

/// Every column of bytes in `db`'s tables, past those SQLite's text and bounds indexes keep for themselves.
fn bytes_columns(db: &Database) -> Vec<(String, String)> {
    let sql = if postgres_url().is_none() {
        "SELECT m.name, c.name FROM sqlite_master m, pragma_table_xinfo(m.name) c WHERE m.type = 'table' \
         AND m.name NOT LIKE 'coqui\\_db\\_text\\_%' ESCAPE '\\' \
         AND m.name NOT LIKE 'coqui\\_db\\_bounds\\_%' ESCAPE '\\' \
         AND upper(c.type) = 'BLOB' ORDER BY 1, 2"
    } else {
        "SELECT table_name::text, column_name::text FROM information_schema.columns \
         WHERE table_schema = current_schema() AND data_type = 'bytea' AND table_name IN (\
         SELECT table_name FROM information_schema.tables WHERE table_schema = current_schema() \
         AND table_type = 'BASE TABLE') ORDER BY 1, 2"
    };
    db.read_one(sql, &[])
        .expect("the columns")
        .iter()
        .map(|row| {
            (
                row.text(0).expect("a table"),
                row.text(1).expect("a column"),
            )
        })
        .collect()
}

/// No column of a new catalog keeps a model whole: each model, a job and a provider's record included, is a column per
/// field.
#[test]
fn a_catalog_keeps_its_models_as_columns() {
    let new = TempDb::new("columns-new");
    drop(new.open());
    let expected: Vec<(String, String)> = BYTES_COLUMNS
        .iter()
        .map(|(table, column)| ((*table).to_string(), (*column).to_string()))
        .collect();
    assert_eq!(bytes_columns(&new.raw()), expected);
}
