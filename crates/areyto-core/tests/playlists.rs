//! Playlists keep their order, and a person's state of an item is kept, across a reopen of the store.

mod common;

use areyto_api::guatiao::Timestamp;
use areyto_core::playlists::{Playlist, PlaylistEntry};
use areyto_core::state::UserState;
use areyto_core::{Settings, SqliteStore, Store};

fn entry(item: &str) -> PlaylistEntry {
    PlaylistEntry {
        item: item.to_string(),
        ..PlaylistEntry::default()
    }
}

fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("areyto-core-{name}-{}.sqlite", std::process::id()))
}

fn remove(path: &std::path::Path) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn a_reordered_playlist_keeps_its_order_after_a_reopen() {
    let db = path("playlists");
    remove(&db);
    {
        let mut s = SqliteStore::open(&db, Settings::default()).expect("a store");
        let mut list = Playlist {
            id: "trip".to_string(),
            owner: Some("person:a".to_string()),
            name: "Trip".to_string(),
            entries: vec![entry("a"), entry("b"), entry("c")],
        };
        s.put_playlist(&list).expect("stored");
        list.entries.rotate_right(1);
        list.entries[0].start_ms = Some(1_500);
        s.put_playlist(&list).expect("reordered");
        let state = UserState {
            person: "person:a".to_string(),
            item: "a".to_string(),
            position_ms: Some(42_000),
            played: 2,
            last_played: Some(Timestamp::from_unix(1_800_000_000, 0).expect("a time")),
            favourite: true,
            rating: Some(4),
            ..UserState::default()
        };
        s.put_user_state(&state).expect("state");
    }
    let s = SqliteStore::open(&db, Settings::default()).expect("reopened");
    let list = s.playlist("trip").expect("read").expect("the playlist");
    let order: Vec<&str> = list.entries.iter().map(|e| e.item.as_str()).collect();
    assert_eq!(order, ["c", "a", "b"]);
    assert_eq!(list.entries[0].start_ms, Some(1_500));
    let state = s
        .user_state("person:a", "a")
        .expect("read")
        .expect("the state");
    assert_eq!(
        (
            state.position_ms,
            state.played,
            state.favourite,
            state.rating
        ),
        (Some(42_000), 2, true, Some(4))
    );
    assert!(s.user_state("person:b", "a").expect("read").is_none());
    drop(s);
    remove(&db);
}
