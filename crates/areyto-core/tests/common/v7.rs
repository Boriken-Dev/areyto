//! A catalog in the store's layout at schema version 7, made from one the store writes today: the declared text,
//! bounds and hash indexes and the words column taken away, and in their place what version 7 kept in SQL, filled from
//! the rows as version 7 wrote them. On SQLite that is the FTS5 table `texts` with `text_rows` and the R*Tree
//! `place_index`; on PostgreSQL the table `texts` with its `tsvector` and GIN index, and the GiST index
//! `places_bounds`. Both keep the index `facet_values_text` and the view `effective`, recorded as the record schema's
//! objects.
//!
//! The statements are version 7's, frozen here as the version 3 and 5 tables are in [`super::v3`] and [`super::v5`].

use coqui_db::{Database, Dialect, Transaction, Value as Sql};

/// The schema version this layout is.
pub const VERSION: i64 = 7;

/// The record tables' version at schema version 7.
pub const RECORDS_VERSION: i64 = 3;

/// The objects version 7 made in SQL for the record schema, as `coqui_db_objects` names them.
pub const OBJECTS_SQLITE: &[&str] = &["facet_values_text", "effective"];
/// As [`OBJECTS_SQLITE`], on PostgreSQL.
pub const OBJECTS_POSTGRES: &[&str] = &["facet_values_text", "effective", "places_bounds"];

const SQLITE: &str = r"
CREATE INDEX facet_values_text ON facet_values (value_facet, text);
CREATE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = 0 AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = 1 AND r.item = v.item AND r.value_facet = v.value_facet AND r.text = v.text);
CREATE VIRTUAL TABLE texts USING fts5 (item UNINDEXED, facet UNINDEXED, source UNINDEXED, body);
CREATE TABLE text_rows (id INTEGER PRIMARY KEY, item TEXT NOT NULL, source TEXT NOT NULL);
CREATE INDEX text_rows_item ON text_rows (item, source);
CREATE VIRTUAL TABLE place_index USING rtree (id, min_lon, max_lon, min_lat, max_lat);
INSERT INTO text_rows (id, item, source)
    SELECT id, item, value_source FROM facet_values WHERE num IS NULL AND rejected = 0 ORDER BY id;
INSERT INTO texts (rowid, item, facet, source, body)
    SELECT id, item, value_facet, value_source, text FROM facet_values WHERE num IS NULL AND rejected = 0 ORDER BY id;
INSERT INTO place_index (id, min_lon, max_lon, min_lat, max_lat)
    SELECT id, min_lon, max_lon, min_lat, max_lat FROM places;
";

const POSTGRES: &str = r#"
CREATE INDEX facet_values_text ON facet_values USING hash (text);
CREATE OR REPLACE VIEW effective AS
    SELECT v.* FROM facet_values v WHERE v.rejected = FALSE AND NOT EXISTS (
        SELECT 1 FROM facet_values r
        WHERE r.rejected = TRUE AND r.item = v.item AND r.value_facet = v.value_facet AND r.text = v.text);
CREATE INDEX places_bounds ON places
    USING gist (box(point(min_lon, min_lat), point(max_lon, max_lat)));
CREATE TABLE texts (
    item TEXT COLLATE "C" NOT NULL, facet TEXT COLLATE "C" NOT NULL, source TEXT COLLATE "C" NOT NULL,
    body TEXT COLLATE "C" NOT NULL,
    words tsvector GENERATED ALWAYS AS (to_tsvector('simple'::regconfig, body)) STORED);
CREATE INDEX texts_item ON texts (item, source);
CREATE INDEX texts_words ON texts USING gin (words);
INSERT INTO texts (item, facet, source, body)
    SELECT item, value_facet, value_source, text FROM facet_values WHERE num IS NULL AND rejected = FALSE ORDER BY id;
"#;

const OBJECTS: &str = "CREATE TABLE coqui_db_objects (schema_name TEXT NOT NULL, name TEXT NOT NULL, \
                       digest TEXT NOT NULL, PRIMARY KEY (schema_name, name))";

/// Gives the catalog in `db`, written by the store today, version 7's layout and versions.
pub fn downgrade(db: &Database) {
    db.write(|tx| {
        let (made, objects) = if tx.dialect() == Dialect::Postgres {
            drop_postgres(tx)?;
            (POSTGRES, OBJECTS_POSTGRES)
        } else {
            drop_sqlite(tx)?;
            (SQLITE, OBJECTS_SQLITE)
        };
        tx.batch("ALTER TABLE facet_values DROP COLUMN words")?;
        tx.batch(made)?;
        tx.batch(OBJECTS)?;
        for name in objects {
            tx.execute(
                "INSERT INTO coqui_db_objects (schema_name, name, digest) VALUES ('areyto-catalog', $1, 'v7')",
                &[Sql::from(*name)],
            )?;
        }
        tx.execute(
            "UPDATE catalog_version SET version = $1",
            &[Sql::from(VERSION)],
        )?;
        tx.execute(
            "UPDATE coqui_db_schema SET version = $1 WHERE name = 'areyto-catalog'",
            &[Sql::from(RECORDS_VERSION)],
        )?;
        Ok::<_, coqui_db::Error>(())
    })
    .expect("the catalog as version 7 left it");
}

/// The first column of each row `sql` answers, as text.
fn names(tx: &mut Transaction<'_>, sql: &str) -> coqui_db::Result<Vec<String>> {
    tx.query(sql, &[])?.iter().map(|row| row.text(0)).collect()
}

/// Drops SQLite's text and bounds indexes (their triggers, virtual tables with their shadow tables, mapping tables)
/// and the B-tree a hash index is there.
fn drop_sqlite(tx: &mut Transaction<'_>) -> coqui_db::Result<()> {
    for trigger in names(
        tx,
        "SELECT name FROM sqlite_master WHERE type = 'trigger' AND (name LIKE 'coqui\\_db\\_text\\_%' ESCAPE '\\' \
         OR name LIKE 'coqui\\_db\\_bounds\\_%' ESCAPE '\\')",
    )? {
        tx.batch(&format!("DROP TRIGGER \"{trigger}\""))?;
    }
    for table in names(
        tx,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL TABLE%' \
         AND (name LIKE 'coqui\\_db\\_text\\_%' ESCAPE '\\' OR name LIKE 'coqui\\_db\\_bounds\\_%' ESCAPE '\\')",
    )? {
        tx.batch(&format!("DROP TABLE \"{table}\""))?;
    }
    for table in names(
        tx,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND (name LIKE 'coqui\\_db\\_textkey\\_%' ESCAPE '\\' \
         OR name LIKE 'coqui\\_db\\_boundskey\\_%' ESCAPE '\\')",
    )? {
        tx.batch(&format!("DROP TABLE \"{table}\""))?;
    }
    for index in names(
        tx,
        "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'facet_values' \
         AND sql LIKE '%(\"text\")'",
    )? {
        tx.batch(&format!("DROP INDEX \"{index}\""))?;
    }
    Ok(())
}

/// Drops PostgreSQL's GIN, GiST and hash indexes of the values and places.
fn drop_postgres(tx: &mut Transaction<'_>) -> coqui_db::Result<()> {
    for index in names(
        tx,
        "SELECT indexname::text FROM pg_indexes WHERE schemaname = current_schema() \
         AND tablename IN ('facet_values', 'places') \
         AND (indexdef LIKE '% USING gin %' OR indexdef LIKE '% USING gist %' OR indexdef LIKE '% USING hash %')",
    )? {
        tx.batch(&format!("DROP INDEX \"{index}\""))?;
    }
    Ok(())
}
