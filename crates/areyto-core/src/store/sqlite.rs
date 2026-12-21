//! The store's SQLite side: the table kept in SQL (events).

/// The store, under the name it has on SQLite: a [`SqlStore`](crate::store::sql::SqlStore) opened at a file or in
/// memory.
pub type SqliteStore = crate::store::sql::SqlStore;

pub(crate) const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, audience TEXT NOT NULL, event BLOB NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS events_at ON events (at);
";
