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

/// The entries of playlist `id` whose items `within` answers, in play order: what a person is shown of it.
///
/// # Errors
///
/// [`Error::NotFound`](crate::Error::NotFound) for no such playlist; when the store fails.
pub fn entries(
    store: &dyn crate::Store,
    id: &str,
    within: &crate::query::Query,
) -> crate::Result<Vec<PlaylistEntry>> {
    let playlist = store
        .playlist(id)?
        .ok_or_else(|| crate::Error::NotFound(format!("playlist '{id}'")))?;
    let items: Vec<String> = playlist.entries.iter().map(|e| e.item.clone()).collect();
    let seen: alloc::collections::BTreeSet<String> =
        store.seen(within, &items)?.into_iter().collect();
    Ok(playlist
        .entries
        .into_iter()
        .filter(|e| seen.contains(&e.item))
        .collect())
}
