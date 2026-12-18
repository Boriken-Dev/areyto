//! Stream tickets: a stream URL carries one, so a player or a play target that holds no key can
//! read one item's bytes for a short while.
//!
//! A ticket is 32 random bytes in hex, bound to one item and the person it was issued to; only
//! its SHA-256 is kept.

use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use sha2::{Digest, Sha256};

/// How long a ticket lasts unless the node says otherwise.
pub const LASTS: Duration = Duration::from_secs(60 * 60);

/// What a ticket was issued for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// The item it reads.
    pub item: String,
    /// The person it was issued to.
    pub person: String,
    expires: Instant,
}

/// The tickets issued and not yet expired.
#[derive(Debug)]
pub struct Tickets {
    issued: Mutex<HashMap<[u8; 32], Ticket>>,
    lasts: Mutex<Duration>,
}

impl Default for Tickets {
    fn default() -> Self {
        Tickets {
            issued: Mutex::new(HashMap::new()),
            lasts: Mutex::new(LASTS),
        }
    }
}

/// `bytes` random bytes from the system, in hex: tickets, session and task ids.
///
/// # Errors
///
/// When the system gives no random bytes.
pub fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0_u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("no random bytes: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn digest(ticket: &str) -> [u8; 32] {
    Sha256::digest(ticket.as_bytes()).into()
}

impl Tickets {
    /// How long tickets issued from now on last.
    pub fn set_lasts(&self, lasts: Duration) {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner) = lasts;
    }

    /// A new ticket for `person` to read `item`, and how long it lasts.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn issue(&self, item: &str, person: &str) -> Result<(String, Duration), String> {
        let ticket = random_hex(32)?;
        let lasts = *self.lasts.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let mut issued = self.issued.lock().unwrap_or_else(PoisonError::into_inner);
        issued.retain(|_, t| t.expires > now);
        issued.insert(
            digest(&ticket),
            Ticket {
                item: item.to_string(),
                person: person.to_string(),
                expires: now + lasts,
            },
        );
        Ok((ticket, lasts))
    }

    /// Forgets `ticket`: it opens nothing from now on.
    pub fn revoke(&self, ticket: &str) {
        let mut issued = self.issued.lock().unwrap_or_else(PoisonError::into_inner);
        issued.remove(&digest(ticket));
    }

    /// The ticket's grant when it is known, unexpired and issued for `item`.
    pub fn check(&self, ticket: &str, item: &str) -> Option<Ticket> {
        let issued = self.issued.lock().unwrap_or_else(PoisonError::into_inner);
        issued
            .get(&digest(ticket))
            .filter(|t| t.expires > Instant::now() && t.item == item)
            .cloned()
    }
}
