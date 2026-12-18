//! Playlists: ordered entries, of any types mixed. The play queue is a playlist that is not saved.

use areyto_api::guatiao::{FromValue, Schema, ToValue};

/// A playlist.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Playlist {
    /// Its id.
    pub id: String,
    /// Whose it is (`person:<id>`); absent when shared.
    pub owner: Option<String>,
    /// What to show.
    pub name: String,
    /// Its entries, in play order.
    #[map(default)]
    pub entries: Vec<PlaylistEntry>,
}

/// One entry of a playlist.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PlaylistEntry {
    /// The item.
    pub item: String,
    /// Where to start, in milliseconds.
    pub start_ms: Option<u64>,
    /// Where to stop, in milliseconds.
    pub end_ms: Option<u64>,
}
