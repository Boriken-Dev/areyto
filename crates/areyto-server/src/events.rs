//! Events shared by every process on one PostgreSQL catalog.
//!
//! A process sends an event by keeping it in the catalog's `events` table, which announces its id on
//! [`EVENTS_CHANNEL`] as it commits ([`Feed`]). Each process serving the web listens on that channel, reads each
//! announced row and hands it to its own WebSocket clients by audience, the row's id as the event's `seq`
//! ([`share`]). When the listener reconnects or falls behind, it reads every row above the last id it delivered.
//! On SQLite one process holds the catalog and its events stay in process ([`Node::send`]).

extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use areyto_core::SqlStore;
use areyto_core::store::{EVENTS_CHANNEL, EventRow, Heard, Listener};

use crate::node::{Audience, Node};

/// How long the catalog keeps an event: long enough for a listener that reconnects to catch up.
pub const KEPT: Duration = Duration::from_secs(60 * 60);

/// How often a process forgets the events kept longer than [`KEPT`].
pub const PRUNED_EVERY: Duration = Duration::from_secs(10 * 60);

/// Rows read at once while catching up.
const BATCH: usize = 256;

/// Delivered ids kept above the watermark before the oldest is taken as its new value: an id whose transaction
/// rolled back never arrives, and must not hold the set open.
const SEEN: usize = 1024;

/// `audience` as the catalog keeps it: `everyone`, `managers` or `owner:<person>`.
pub fn audience_text(audience: &Audience) -> String {
    match audience {
        Audience::Everyone => "everyone".to_string(),
        Audience::Managers => "managers".to_string(),
        Audience::Owner(person) => format!("owner:{person}"),
    }
}

/// The audience [`audience_text`] wrote; `None` for text it never writes.
pub fn audience_of(text: &str) -> Option<Audience> {
    match text {
        "everyone" => Some(Audience::Everyone),
        "managers" => Some(Audience::Managers),
        _ => text
            .strip_prefix("owner:")
            .map(|person| Audience::Owner(person.to_string())),
    }
}

/// Where a process keeps the events it sends: a connection of its own to the catalog, so an event sent while a
/// scan holds the node's connection does not wait for it.
#[derive(Debug)]
pub struct Feed {
    store: Mutex<SqlStore>,
}

impl Feed {
    /// A feed writing through `store`.
    pub fn new(store: SqlStore) -> Feed {
        Feed {
            store: Mutex::new(store),
        }
    }

    /// Keeps `event` for `audience`; its id.
    ///
    /// # Errors
    ///
    /// Why it was not kept.
    pub fn publish(&self, audience: &Audience, event: &serde_json::Value) -> Result<i64, String> {
        self.store
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .put_event(&audience_text(audience), &event.to_string())
            .map_err(|e| e.to_string())
    }
}

/// The ids delivered so far: every id up to `watermark`, and those in `seen` above it. Transactions commit out of
/// id order, so a smaller id may arrive after a larger one.
#[derive(Debug, Default)]
struct Delivered {
    watermark: i64,
    seen: BTreeSet<i64>,
}

impl Delivered {
    fn has(&self, id: i64) -> bool {
        id <= self.watermark || self.seen.contains(&id)
    }

    fn add(&mut self, id: i64) {
        self.seen.insert(id);
        while let Some(&first) = self.seen.first() {
            if first == self.watermark + 1 || self.seen.len() > SEEN {
                self.seen.pop_first();
                self.watermark = first;
            } else {
                break;
            }
        }
    }
}

/// Reads announced events and delivers them to `node`'s listeners.
#[derive(Debug)]
struct Relay {
    node: Arc<Node>,
    store: SqlStore,
    delivered: Delivered,
}

impl Relay {
    fn deliver(&mut self, row: EventRow) {
        if self.delivered.has(row.id) {
            return;
        }
        self.delivered.add(row.id);
        let (Some(audience), Ok(event)) = (
            audience_of(&row.audience),
            serde_json::from_str::<serde_json::Value>(&row.event),
        ) else {
            eprintln!("areyto: event {} is not one this server writes", row.id);
            return;
        };
        self.node
            .deliver(u64::try_from(row.id).unwrap_or(0), audience, event);
    }

    /// Delivers event `id` when it is in this catalog and not yet delivered. The channel is the whole database's,
    /// so an id may be another schema's.
    fn announced(&mut self, id: i64) {
        if self.delivered.has(id) {
            return;
        }
        match self.store.event(id) {
            Ok(Some(row)) => self.deliver(row),
            Ok(None) => {}
            Err(e) => eprintln!("areyto: event {id}: {e}"),
        }
    }

    /// Delivers every kept event above the watermark not yet delivered.
    fn catch_up(&mut self) {
        let mut after = self.delivered.watermark;
        loop {
            let rows = match self.store.events_after(after, BATCH) {
                Ok(rows) => rows,
                Err(e) => {
                    eprintln!("areyto: the events: {e}");
                    return;
                }
            };
            let full = rows.len() == BATCH;
            for row in rows {
                after = row.id;
                self.deliver(row);
            }
            if !full {
                return;
            }
        }
    }
}

/// Shares `node`'s events through the catalog: from now on [`Node::send`] keeps them through `writer`. With
/// `reader` (a process serving the web), a thread listens on [`EVENTS_CHANNEL`] and delivers every event kept from
/// now on, its own included, to this process's clients, and prunes events older than [`KEPT`].
///
/// # Errors
///
/// When the listener cannot start or the catalog cannot be read.
pub fn share(node: &Arc<Node>, writer: SqlStore, reader: Option<SqlStore>) -> Result<(), String> {
    let Some(reader) = reader else {
        node.share_events(Feed::new(writer));
        return Ok(());
    };
    // Listening before reading the last id: an event committed in between is heard, and delivered once.
    let listener = reader
        .listen(&[EVENTS_CHANNEL])
        .map_err(|e| e.to_string())?;
    let watermark = reader.last_event().map_err(|e| e.to_string())?;
    node.share_events(Feed::new(writer));
    let relay = Relay {
        node: Arc::clone(node),
        store: reader,
        delivered: Delivered {
            watermark,
            seen: BTreeSet::new(),
        },
    };
    std::thread::Builder::new()
        .name("areyto-events".to_string())
        .spawn(move || run(relay, &listener))
        .map(drop)
        .map_err(|e| e.to_string())
}

fn run(mut relay: Relay, listener: &Listener) {
    let mut pruned = Instant::now();
    loop {
        match listener.recv(Duration::from_secs(5)) {
            Ok(Some(Heard::Notification(heard))) => {
                if let Ok(id) = heard.payload.parse::<i64>() {
                    relay.announced(id);
                }
            }
            // Reconnected or Lagged: what was announced meanwhile is lost; the rows are not.
            Ok(Some(_)) => relay.catch_up(),
            Ok(None) => {}
            Err(e) => {
                eprintln!("areyto: the event listener: {e}");
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        if pruned.elapsed() >= PRUNED_EVERY {
            pruned = Instant::now();
            if let Err(e) = relay.store.prune_events(KEPT) {
                eprintln!("areyto: pruning the events: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiences_read_back_as_written() {
        for audience in [
            Audience::Everyone,
            Audience::Managers,
            Audience::Owner("ana:x".to_string()),
        ] {
            assert_eq!(audience_of(&audience_text(&audience)), Some(audience));
        }
        assert_eq!(audience_of("nobody"), None);
    }

    #[test]
    fn ids_arriving_out_of_order_are_delivered_once() {
        let mut delivered = Delivered {
            watermark: 10,
            seen: BTreeSet::new(),
        };
        delivered.add(12);
        assert!(delivered.has(12) && !delivered.has(11));
        assert_eq!(delivered.watermark, 10);
        delivered.add(11);
        assert_eq!(delivered.watermark, 12);
        assert!(delivered.seen.is_empty());
        for id in 14..14 + i64::try_from(SEEN).unwrap_or(0) + 1 {
            delivered.add(id);
        }
        assert!(
            delivered.seen.len() <= SEEN,
            "a lost id does not hold the set open"
        );
        assert!(delivered.has(13), "skipped past");
    }
}
