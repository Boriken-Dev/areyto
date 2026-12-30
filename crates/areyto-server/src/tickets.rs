//! Stream tickets: a stream URL carries one, so a player or a play target that holds no key can
//! read one item's bytes for a short while.
//!
//! They are coqui-access-kit's signed tickets ([`coqui_access_kit::ticket`]) under a key kept in the catalog, so any
//! process on the catalog checks any ticket. One's scope is the item, and its holder the session it was issued under or,
//! for a key's, the person. A revoked ticket's name is kept in the catalog until it would have expired.

use core::time::Duration;
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::signins::Clock;

use areyto_api::guatiao::{FromValue as _, ToValue as _, Value};
use areyto_core::Store;
use coqui_access_kit::{secret, ticket};

/// How long a ticket lasts unless the node says otherwise.
pub const LASTS: Duration = Duration::from_secs(60 * 60);

/// The settings family holding the signing key, under [`KEY`]. No route answers it.
pub const SECRET: &str = "secret";
/// The signing key's id in [`SECRET`]: 64 hex digits (256 random bits), made by the first process that issues a
/// ticket; the text itself is the key.
pub const KEY: &str = "tickets";
/// The settings family of revoked tickets: each one's name with its expiry (ms since the Unix epoch).
pub const REVOKED: &str = "ticket_revoked";

/// The purpose the key signs these for: no other ticket under it opens an item.
const DOMAIN: &str = "areyto/ticket";
/// The key: the 64 hex digits kept in the catalog, as bytes.
type Key = [u8; 64];

/// Who a ticket was issued to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// A sign-in's session, by its id: the ticket ends with it.
    Session(String),
    /// An account by its id, whose key it was asked with.
    Person(String),
}

impl Holder {
    /// As a ticket's text says it: the kind first, so neither is taken for the other.
    fn text(&self) -> String {
        match self {
            Holder::Session(id) => format!("s:{id}"),
            Holder::Person(id) => format!("p:{id}"),
        }
    }

    fn read(text: &str) -> Option<Holder> {
        match text.split_once(':')? {
            ("s", id) => Some(Holder::Session(id.to_owned())),
            ("p", id) => Some(Holder::Person(id.to_owned())),
            _ => None,
        }
    }
}

/// What a ticket was issued for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// The item it reads.
    pub item: String,
    /// The person it was issued to.
    pub person: String,
    /// The session it was issued under, which it ends with; none for a key's.
    pub session: Option<String>,
    /// When it expires, in ms since the Unix epoch.
    pub until_ms: i64,
}

/// Issues and checks the catalog's tickets; the key is read from the catalog once and kept.
pub struct Tickets {
    signer: OnceLock<(Key, ticket::Tickets)>,
    lasts: Mutex<Duration>,
    clock: RwLock<Option<Clock>>,
}

impl core::fmt::Debug for Tickets {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tickets")
            .field("lasts", &self.lasts())
            .finish_non_exhaustive()
    }
}

impl Default for Tickets {
    fn default() -> Self {
        Tickets {
            signer: OnceLock::new(),
            lasts: Mutex::new(LASTS),
            clock: RwLock::new(None),
        }
    }
}

fn key_of(value: &Value) -> Option<Key> {
    let text = String::from_value(value).ok()?;
    secret::is_hash(&text)
        .then(|| text.into_bytes().try_into().ok())
        .flatten()
}

impl Tickets {
    /// Now, in ms since the Unix epoch: tickets are judged on each host's own clock, or the one a test set.
    fn now_ms(&self) -> i64 {
        if let Some(clock) = &*self.clock.read().unwrap_or_else(PoisonError::into_inner) {
            return clock().saturating_mul(1000);
        }
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    /// Judges tickets by `clock` (seconds since the Unix epoch) from now on: a test's, which it moves itself.
    pub fn set_clock(&self, clock: Clock) {
        *self.clock.write().unwrap_or_else(PoisonError::into_inner) = Some(clock);
    }

    /// How long a ticket lasts, before the running time of what it reads ([`crate::node::ticket_lasts`]).
    pub fn lasts(&self) -> Duration {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How long tickets issued from now on last.
    pub fn set_lasts(&self, lasts: Duration) {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner) = lasts;
    }

    /// The catalog's key and what signs with it, once read; `None` while no process has made one.
    fn read_signer(&self, store: &dyn Store) -> Result<Option<&(Key, ticket::Tickets)>, String> {
        if let Some(signer) = self.signer.get() {
            return Ok(Some(signer));
        }
        let Some(value) = store.setting(SECRET, KEY).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let key = key_of(&value).ok_or("the catalog's ticket key is not 64 hex digits")?;
        let tickets = ticket::Tickets::new(DOMAIN, &[&key]).map_err(|e| e.to_string())?;
        Ok(Some(self.signer.get_or_init(|| (key, tickets))))
    }

    /// The catalog's key, made when there is none: the first process to add one wins and every other reads it.
    fn signer(&self, store: &mut dyn Store) -> Result<&(Key, ticket::Tickets), String> {
        if let Some(signer) = self.read_signer(store)? {
            return Ok(signer);
        }
        let made = format!("{}{}", secret::identifier()?, secret::identifier()?);
        store
            .add_setting(SECRET, KEY, &Value::from(made.as_str()))
            .map_err(|e| e.to_string())?;
        self.read_signer(store)?
            .ok_or_else(|| "the catalog kept no ticket key".to_string())
    }

    /// A key of `domain`'s own, derived from the catalog's (made when there is none): HMAC-SHA256 under it of the domain
    /// alone, so whoever learns one learns neither the catalog's nor another domain's.
    ///
    /// # Errors
    ///
    /// When the catalog's key cannot be read or made.
    pub fn derived(&self, store: &mut dyn Store, domain: &str) -> Result<[u8; 32], String> {
        Ok(secret::mac(&self.signer(store)?.0, domain, &[]))
    }

    /// A new ticket for `holder` to read `item` that lasts `lasts`. The first ticket on a catalog makes its key.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes, the catalog's key cannot be read or made, or the holder's id is longer than
    /// a ticket carries.
    pub fn issue(
        &self,
        store: &mut dyn Store,
        item: &str,
        holder: &Holder,
        lasts: Duration,
    ) -> Result<String, String> {
        let (_, tickets) = self.signer(store)?;
        let lasts = i64::try_from(lasts.as_millis()).unwrap_or(i64::MAX);
        let until = self.now_ms().saturating_add(lasts);
        tickets
            .issue(&holder.text(), item, until)
            .map(|(text, _)| text)
            .map_err(|e| e.to_string())
    }

    /// Who holds `ticket` and when it expires (ms since the Unix epoch), when it is signed by the catalog's key for
    /// `item`, unexpired and not revoked by any process on the catalog.
    pub fn check(&self, store: &dyn Store, ticket: &str, item: &str) -> Option<(Holder, i64)> {
        let (_, tickets) = self.read_signer(store).ok()??;
        let read = tickets.open(ticket, item, self.now_ms())?;
        match store.setting(REVOKED, &read.name) {
            Ok(None) => Some((Holder::read(&read.holder)?, read.until_ms)),
            // A catalog that cannot say whether it was revoked opens nothing.
            Ok(Some(_)) | Err(_) => None,
        }
    }

    /// How long `ticket` has left from now; nothing once it has expired.
    pub fn left(&self, ticket: &Ticket) -> Duration {
        let left = ticket.until_ms.saturating_sub(self.now_ms());
        Duration::from_millis(u64::try_from(left).unwrap_or(0))
    }

    /// Revokes `ticket`, issued for `item`, for every process on the catalog: it opens nothing from now on. Revocations
    /// whose tickets have expired are forgotten. One that opens nothing already is ignored.
    ///
    /// # Errors
    ///
    /// When the catalog cannot be read or written.
    pub fn revoke(&self, store: &mut dyn Store, ticket: &str, item: &str) -> Result<(), String> {
        let now = self.now_ms();
        let read = self
            .read_signer(store)?
            .and_then(|(_, tickets)| tickets.open(ticket, item, now));
        for (id, value) in store.settings(REVOKED).map_err(|e| e.to_string())? {
            if i64::from_value(&value).is_ok_and(|until| until <= now) {
                store
                    .remove_setting(REVOKED, &id)
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(read) = read {
            let until = read.until_ms.to_value().map_err(|e| e.to_string())?;
            store
                .put_setting(REVOKED, &read.name, &until)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
