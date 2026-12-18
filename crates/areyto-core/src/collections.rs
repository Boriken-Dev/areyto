//! Collections: a saved query (smart) or a chosen list of items (manual), of any types mixed.

use areyto_api::guatiao::{FromValue, Schema, ToValue};

use crate::query::Query;

/// A collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Collection {
    /// Its id.
    pub id: String,
    /// What to show.
    pub name: String,
    /// The query a smart collection answers; absent for a manual one, whose members are chosen.
    pub query: Option<Query>,
    /// Whether a manual collection's members keep the order they were given in.
    #[map(default)]
    pub ordered: bool,
}

impl Collection {
    /// A smart collection.
    pub fn smart(id: &str, name: &str, query: Query) -> Collection {
        Collection {
            id: id.to_string(),
            name: name.to_string(),
            query: Some(query),
            ordered: false,
        }
    }

    /// A manual collection, its members in the order given when `ordered`.
    pub fn manual(id: &str, name: &str, ordered: bool) -> Collection {
        Collection {
            id: id.to_string(),
            name: name.to_string(),
            query: None,
            ordered,
        }
    }
}
