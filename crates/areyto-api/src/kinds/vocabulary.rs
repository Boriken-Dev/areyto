//! `areyto_vocabulary`: the terms a facet takes, when several types share them or there are too many to describe.

use guatiao::library::ProviderError;
use guatiao::{FromValue, Schema, ToValue};

/// Lists of terms.
#[guatiao::kind(name = "areyto_vocabulary")]
pub trait Vocabulary: Send + Sync {
    /// The vocabularies it has.
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError>;

    /// A page of the vocabulary `id`: `""` starts, and each page's `next` continues until it is absent.
    fn terms(&self, id: &str, cursor: &str) -> Result<TermPage, ProviderError>;

    /// The terms whose label or alias is `text`, ignoring case. Without this slot the core walks `terms`.
    fn lookup(&self, id: &str, text: &str) -> Result<Vec<Term>, ProviderError> {
        let _ = (id, text);
        Err(crate::error::unsupported("lookup"))
    }
}

/// A vocabulary, described.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct VocabularyInfo {
    /// Its id: `genre.film`, `iana.services`.
    pub id: String,
    /// What to show.
    pub title: String,
    /// Whether its terms form a tree.
    #[map(default)]
    pub hierarchical: bool,
    /// Whether a value it does not list is kept.
    #[map(default)]
    pub open: bool,
    /// How many terms it has, when known.
    pub size: Option<u64>,
}

/// One term.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Term {
    /// Its id, stable: what a facet value stores.
    pub id: String,
    /// What to show.
    pub label: String,
    /// Its parent's id, in a tree.
    pub parent: Option<String>,
    /// Other spellings it is found under.
    #[map(default)]
    pub aliases: Vec<String>,
}

/// A page of terms.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct TermPage {
    /// Its terms.
    pub terms: Vec<Term>,
    /// The cursor of the next page; absent on the last.
    pub next: Option<String>,
}
