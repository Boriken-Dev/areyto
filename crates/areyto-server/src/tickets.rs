//! Stream tickets: a stream URL carries one, so a player or a play target that holds no key can
//! read one item's bytes for a short while.
//!
//! A ticket is signed, not remembered: HMAC-SHA256 (coqui-access-kit's `secret::mac`) under a key kept in the catalog,
//! over the item, the person it was issued to and its expiry, so any process on the catalog checks any ticket. Its wire
//! form is base64url (no padding) of a version byte, the expiry (ms since the Unix epoch), 16 random bytes naming it,
//! the person's id and the MAC: opaque to clients, though not secret from whoever holds it. A revoked ticket's name is
//! kept in the catalog until it would have expired.

use core::time::Duration;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use areyto_api::guatiao::{FromValue as _, ToValue as _, Value};
use areyto_core::Store;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use coqui_access_kit::secret;

/// How long a ticket lasts unless the node says otherwise.
pub const LASTS: Duration = Duration::from_secs(60 * 60);

/// What the ticket of a sign-in with a password is signed for in place of an item: no item's id is without a `:`, so a
/// stream ticket never signs a person in and a sign-in never reads an item.
pub const SIGN_IN_PASSWORD: &str = "sign-in/password";
/// The same for a sign-in with a certificate, whose ticket names the certificate's fingerprint, a space and the person.
pub const SIGN_IN_CERTIFICATE: &str = "sign-in/certificate";

/// The settings family holding the signing key, under [`KEY`]. No route answers it.
pub const SECRET: &str = "secret";
/// The signing key's id in [`SECRET`]: 64 hex digits (256 random bits), made by the first process that issues a
/// ticket; the text itself is the key.
pub const KEY: &str = "tickets";
/// The settings family of revoked tickets: each one's name (base64url) with its expiry (ms since the Unix epoch).
pub const REVOKED: &str = "ticket_revoked";

/// What a ticket's MAC is made for: no other MAC under the key is one.
const DOMAIN: &str = "areyto/ticket";
const VERSION: u8 = 1;
const NAME: usize = 16;
const MAC: usize = secret::MAC_BYTES;
/// The key: the 64 hex digits kept in the catalog, as bytes.
type Key = [u8; 64];
/// The version, the expiry and the name, before the person's id.
const HEAD: usize = 1 + 8 + NAME;

/// What a ticket was issued for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// The item it reads.
    pub item: String,
    /// The person it was issued to.
    pub person: String,
    /// Its name: what revoking it records.
    name: [u8; NAME],
    /// When it expires, in ms since the Unix epoch.
    expires: u64,
}

/// Issues and checks the catalog's tickets; the key is read from the catalog once and kept.
#[derive(Debug)]
pub struct Tickets {
    key: OnceLock<Key>,
    lasts: Mutex<Duration>,
}

impl Default for Tickets {
    fn default() -> Self {
        Tickets {
            key: OnceLock::new(),
            lasts: Mutex::new(LASTS),
        }
    }
}

/// Now, in ms since the Unix epoch: tickets are judged on each host's own clock.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// What a ticket's MAC covers, each part length-prefixed by `secret::mac` so no two inputs sign alike.
fn parts<'a>(
    expires: &'a [u8; 8],
    name: &'a [u8],
    person: &'a str,
    item: &'a str,
) -> [&'a [u8]; 5] {
    [
        &[VERSION],
        expires,
        name,
        person.as_bytes(),
        item.as_bytes(),
    ]
}

fn key_of(value: &Value) -> Option<Key> {
    let text = String::from_value(value).ok()?;
    secret::is_hash(&text)
        .then(|| text.into_bytes().try_into().ok())
        .flatten()
}

impl Tickets {
    /// How long tickets issued from now on last.
    pub fn set_lasts(&self, lasts: Duration) {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner) = lasts;
    }

    /// The catalog's key, once read; `None` while no process has made one.
    fn read_key(&self, store: &dyn Store) -> Result<Option<Key>, String> {
        if let Some(key) = self.key.get() {
            return Ok(Some(*key));
        }
        let Some(value) = store.setting(SECRET, KEY).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let key = key_of(&value).ok_or("the catalog's ticket key is not 64 hex digits")?;
        Ok(Some(*self.key.get_or_init(|| key)))
    }

    /// The catalog's key, made when there is none: the first process to add one wins and every other reads it.
    fn key(&self, store: &mut dyn Store) -> Result<Key, String> {
        if let Some(key) = self.read_key(store)? {
            return Ok(key);
        }
        let made = format!("{}{}", secret::identifier()?, secret::identifier()?);
        store
            .add_setting(SECRET, KEY, &Value::from(made.as_str()))
            .map_err(|e| e.to_string())?;
        self.read_key(store)?
            .ok_or_else(|| "the catalog kept no ticket key".to_string())
    }

    /// A key of `domain`'s own, derived from the catalog's (made when there is none): HMAC-SHA256 under it of the domain
    /// alone, so whoever learns one learns neither the catalog's nor another domain's.
    ///
    /// # Errors
    ///
    /// When the catalog's key cannot be read or made.
    pub fn derived(&self, store: &mut dyn Store, domain: &str) -> Result<[u8; 32], String> {
        Ok(coqui_access_kit::secret::mac(
            &self.key(store)?,
            domain,
            &[],
        ))
    }

    /// A new ticket for `person` to read `item`, and how long it lasts. The first ticket on a catalog makes its key.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes, or the catalog's key cannot be read or made.
    pub fn issue(
        &self,
        store: &mut dyn Store,
        item: &str,
        person: &str,
    ) -> Result<(String, Duration), String> {
        let lasts = *self.lasts.lock().unwrap_or_else(PoisonError::into_inner);
        self.issue_lasting(store, item, person, lasts)
    }

    /// A new ticket for `person` to read `item` that lasts `lasts`, whatever [`Tickets::set_lasts`] said.
    ///
    /// # Errors
    ///
    /// As [`Tickets::issue`].
    pub fn issue_lasting(
        &self,
        store: &mut dyn Store,
        item: &str,
        person: &str,
        lasts: Duration,
    ) -> Result<(String, Duration), String> {
        let key = self.key(store)?;
        let mut name = [0_u8; NAME];
        getrandom::fill(&mut name).map_err(|e| format!("no random bytes: {e}"))?;
        let expires = now_ms().saturating_add(u64::try_from(lasts.as_millis()).unwrap_or(u64::MAX));
        let mut wire = Vec::with_capacity(HEAD + person.len() + MAC);
        wire.push(VERSION);
        wire.extend_from_slice(&expires.to_be_bytes());
        wire.extend_from_slice(&name);
        wire.extend_from_slice(person.as_bytes());
        let expiry = expires.to_be_bytes();
        wire.extend_from_slice(&secret::mac(
            &key,
            DOMAIN,
            &parts(&expiry, &name, person, item),
        ));
        Ok((URL_SAFE_NO_PAD.encode(wire), lasts))
    }

    /// What `ticket` says, when it is well formed and signed by `key` for `item`; expiry not judged.
    fn read(key: &Key, ticket: &str, item: &str) -> Option<Ticket> {
        let wire = URL_SAFE_NO_PAD.decode(ticket).ok()?;
        if wire.len() < HEAD + MAC || wire.first() != Some(&VERSION) {
            return None;
        }
        let (body, given) = wire.split_at(wire.len() - MAC);
        let expiry: [u8; 8] = body.get(1..9)?.try_into().ok()?;
        let expires = u64::from_be_bytes(expiry);
        let name: [u8; NAME] = body.get(9..HEAD)?.try_into().ok()?;
        let person = core::str::from_utf8(body.get(HEAD..)?).ok()?;
        let signed = parts(&expiry, &name, person, item);
        if !secret::verify_mac(key, DOMAIN, &signed, given) {
            return None;
        }
        Some(Ticket {
            item: item.to_string(),
            person: person.to_string(),
            name,
            expires,
        })
    }

    /// The ticket's grant when it is signed by the catalog's key for `item`, unexpired and not revoked by any
    /// process on the catalog.
    pub fn check(&self, store: &dyn Store, ticket: &str, item: &str) -> Option<Ticket> {
        let key = self.read_key(store).ok()??;
        let read = Tickets::read(&key, ticket, item)?;
        if read.expires <= now_ms() {
            return None;
        }
        match store.setting(REVOKED, &URL_SAFE_NO_PAD.encode(read.name)) {
            Ok(None) => Some(read),
            // A catalog that cannot say whether it was revoked opens nothing.
            Ok(Some(_)) | Err(_) => None,
        }
    }

    /// How long `ticket` has left from now; nothing once it has expired.
    pub fn left(ticket: &Ticket) -> Duration {
        Duration::from_millis(ticket.expires.saturating_sub(now_ms()))
    }

    /// Revokes `ticket` for every process on the catalog: it opens nothing from now on. Revocations whose tickets
    /// have expired are forgotten. Text not shaped like a ticket is ignored.
    ///
    /// # Errors
    ///
    /// When the catalog cannot be read or written.
    pub fn revoke(&self, store: &mut dyn Store, ticket: &str) -> Result<(), String> {
        // The item is not on the wire, so the signature cannot be checked here: the name is what is revoked.
        let Some((name, expires)) = URL_SAFE_NO_PAD
            .decode(ticket)
            .ok()
            .filter(|wire| wire.len() >= HEAD + MAC && wire.first() == Some(&VERSION))
            .and_then(|wire| {
                let expires = u64::from_be_bytes(wire.get(1..9)?.try_into().ok()?);
                Some((URL_SAFE_NO_PAD.encode(wire.get(9..HEAD)?), expires))
            })
        else {
            return Ok(());
        };
        let now = now_ms();
        for (id, value) in store.settings(REVOKED).map_err(|e| e.to_string())? {
            if i64::from_value(&value).is_ok_and(|until| u64::try_from(until).unwrap_or(0) <= now) {
                store
                    .remove_setting(REVOKED, &id)
                    .map_err(|e| e.to_string())?;
            }
        }
        if expires > now {
            let until = i64::try_from(expires).unwrap_or(i64::MAX);
            let until = until.to_value().map_err(|e| e.to_string())?;
            store
                .put_setting(REVOKED, &name, &until)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
