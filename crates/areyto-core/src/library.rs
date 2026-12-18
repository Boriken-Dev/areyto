//! A library: sources scanned together, the types enabled in them, and how they are paired.

use areyto_api::guatiao::{FromValue, Schema, ToValue};

use crate::profile::MetadataProfile;

/// A library.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Library {
    /// Its id, the first part of its items' ids.
    pub id: String,
    /// What to show.
    #[map(default)]
    pub name: String,
    /// The ids of its sources in the registry.
    pub sources: Vec<String>,
    /// The content types enabled; empty enables every registered type.
    #[map(default)]
    pub content_types: Vec<String>,
    /// How its items are paired with metadata.
    #[map(default)]
    pub metadata: MetadataProfile,
    /// Its settings.
    #[map(default)]
    pub settings: LibrarySettings,
}

impl Library {
    /// A library over `sources` with every type enabled and the default profile and settings.
    pub fn new(id: &str, sources: &[&str]) -> Library {
        Library {
            id: id.to_string(),
            name: id.to_string(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            ..Library::default()
        }
    }

    /// Whether the content type `id` is enabled.
    pub fn enables(&self, id: &str) -> bool {
        self.content_types.is_empty() || self.content_types.iter().any(|t| t == id)
    }
}

/// A library's settings.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct LibrarySettings {
    /// Whether a person's edits are written back to the metadata providers that write.
    #[map(default)]
    pub write_metadata: bool,
    /// How long a gone entry keeps its item, in seconds, so a source away for a moment loses nothing.
    #[map(default = LibrarySettings::GRACE_S)]
    pub grace_s: u64,
}

impl LibrarySettings {
    /// The default [`grace_s`](LibrarySettings::grace_s): a week.
    pub const GRACE_S: u64 = 7 * 24 * 3600;
}

impl Default for LibrarySettings {
    fn default() -> LibrarySettings {
        LibrarySettings {
            write_metadata: false,
            grace_s: LibrarySettings::GRACE_S,
        }
    }
}
