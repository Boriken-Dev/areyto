//! Client certificates pinned to accounts, judged by coqui-access's certificate provider under a pinning trust: who
//! issued a certificate says nothing, only that its fingerprint was pinned.
//!
//! A pin record carries the id of the account it was made for, and names that id as its owner, so an account made again
//! under the same name does not inherit it. A record that names no owner opens nothing: those kept before records named
//! one are claimed for their own account's id when the catalog's people are opened ([`Certificates::open`]). A
//! certificate nobody pinned waits, for whoever manages the catalog to see.
//!
//! Where the proxy checks certificates against an authority, one nobody pinned may still name its account: the rules
//! given ([`Access::with_certificate_match`]) turn what it says into lookups of the directory, which alone decides.

extern crate alloc;

use core::fmt;
use core::net::IpAddr;

use alloc::sync::Arc;

use coqui_access::guatiao::Status;
use coqui_access::{
    AccountInfo, AccountPut, Accounts as _, Attempt, Authenticator as _, Limit, Lookup, Verdict,
    error,
};
use coqui_access_kit::RecordLimits;
use coqui_access_kit::db::{AccessTables, DbTable};
use coqui_access_kit::matcher::{Match, Matcher};
use coqui_access_kit::table::{SourceError, Table};
use coqui_access_mtls::{
    DEFAULT_MAX_PINS, DEFAULT_MAX_RECORDS, MtlsAccounts, PeerRecord, Pin, Unaccepted,
};
use coqui_peer_tls::{Digest, PeerId};

use super::{Access, AccessError, Who, kinds, provider_error};
use crate::caller::Presented;
use crate::signins::now;

/// How long a certificate nobody pinned stays on the waiting list, in seconds: a week.
pub const WAITS: i64 = 7 * 24 * 60 * 60;

/// The bytes of an account's id or name a pin record may hold: a directory's id is a distinguished name.
const FIELD: u32 = 1024;

/// The certificate provider and the two tables it keeps in the catalog.
pub(super) struct Certificates {
    accounts: MtlsAccounts,
    table: DbTable<PeerRecord>,
    waiting: DbTable<Unaccepted>,
}

/// What a certificate says of who presented it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// It is outside its dates; no pin was looked for.
    Expired,
    /// No account there is has it pinned.
    Unpinned,
    /// The account it is pinned to.
    Account(Who),
    /// The one directory account the rules find by what it says; no account here has it pinned.
    Named(Who),
}

/// A certificate pinned to an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// The account's name.
    pub name: String,
    /// `sha256:<hex>` of the certificate.
    pub fingerprint: String,
}

/// Why a certificate was not pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinError {
    /// There is no such account.
    NoAccount(String),
    /// The text is not a certificate's SHA-256 fingerprint.
    NotAFingerprint,
    /// The pin is another account's, or the account holds as many as it may; says which.
    Refused(String),
    /// The accounts or the pins cannot be read or changed.
    Failed(AccessError),
}

impl fmt::Display for PinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAccount(name) => write!(f, "there is no account named `{name}`"),
            Self::NotAFingerprint => f.write_str("a pin is `sha256:` and 64 hexadecimal digits"),
            Self::Refused(why) => f.write_str(why),
            Self::Failed(why) => why.fmt(f),
        }
    }
}

impl core::error::Error for PinError {}

impl From<AccessError> for PinError {
    fn from(e: AccessError) -> PinError {
        PinError::Failed(e)
    }
}

fn limits() -> RecordLimits {
    RecordLimits::DEFAULT.field_bytes(Limit::at(FIELD))
}

fn table_error(e: &SourceError) -> AccessError {
    AccessError(format!("certificates: {e}"))
}

fn fingerprint_of(text: &str) -> Result<PeerId, PinError> {
    text.trim()
        .parse::<PeerId>()
        .ok()
        .filter(|id| id.digest() == Digest::Sha256)
        .ok_or(PinError::NotAFingerprint)
}

/// Every fingerprint `record` holds, canonical: a record keeps them as text, in whatever spelling it was written. Text
/// that is no SHA-256 fingerprint pins nothing.
fn fingerprints(record: &PeerRecord) -> impl Iterator<Item = String> + '_ {
    let more = record
        .pins
        .iter()
        .filter(|pin| pin.kind == Pin::FINGERPRINT)
        .map(|pin| pin.value.as_str());
    record
        .certificate
        .as_deref()
        .into_iter()
        .chain(more)
        .filter_map(|text| fingerprint_of(text).ok())
        .map(|id| id.canonical())
}

impl Certificates {
    /// The pins in `tables`, every record that names no owner first claimed for its own account's id: from then on a
    /// record that names none opens nothing. Claiming again, here or in another process at once, changes nothing.
    pub(super) fn open(tables: &AccessTables) -> Result<Certificates, AccessError> {
        let table = tables.table::<PeerRecord>(kinds::CERTIFICATE);
        let waiting = tables.table::<Unaccepted>(kinds::CERTIFICATE_WAITING);
        let accounts = MtlsAccounts::builder()
            .table(Arc::new(table.clone()) as Arc<dyn Table<PeerRecord>>)
            .waiting(Arc::new(waiting.clone()) as Arc<dyn Table<Unaccepted>>)
            .record_limits(limits())
            .owned_only(true)
            .build()
            .map_err(|e| table_error(&e))?;
        let certificates = Certificates {
            accounts,
            table,
            waiting,
        };
        certificates.claim()?;
        Ok(certificates)
    }

    /// Names each record's own account id as its owner where it names none.
    fn claim(&self) -> Result<(), AccessError> {
        let held = self
            .accounts
            .accounts()
            .map_err(|e| provider_error("certificates", &e))?;
        for account in held {
            if account.owner.is_some() || account.unreadable == Some(true) {
                continue;
            }
            let claimed = self.accounts.put(AccountPut {
                name: account.name,
                owner: Some(account.id),
                claim: true,
                ..AccountPut::default()
            });
            match claimed {
                // Gone meanwhile, or claimed by another process starting at once.
                Err(e) if e.status == Status::GUATIAO_ERR_NOT_FOUND || error::is_others(&e) => {}
                Err(e) => return Err(provider_error("certificates", &e)),
                Ok(_) => {}
            }
        }
        Ok(())
    }

    /// The pin records that cannot be used: damaged, or sharing an id or a pin with another.
    pub(super) fn closed(&self) -> Result<Vec<AccountInfo>, AccessError> {
        let held = self
            .accounts
            .accounts()
            .map_err(|e| provider_error("certificates", &e))?;
        Ok(held
            .into_iter()
            .filter(|account| account.unreadable == Some(true))
            .collect())
    }

    /// Removes every pin of the account `name`.
    pub(super) fn forget(&self, name: &str) -> Result<bool, AccessError> {
        self.table.remove(name).map_err(|e| table_error(&e))
    }

    fn records(&self) -> Result<Vec<PeerRecord>, AccessError> {
        self.table
            .load()
            .map(|kept| kept.records)
            .map_err(|e| table_error(&e))
    }

    /// Takes the certificate with this fingerprint off the waiting list.
    fn waits_no_more(&self, fingerprint: &str) -> Result<(), AccessError> {
        self.waiting
            .remove_where(&mut |entry| entry.fingerprint.canonical() == fingerprint)
            .map(drop)
            .map_err(|e| table_error(&e))
    }

    /// Drops what has waited longer than [`WAITS`]: the list holds few places, and gives none up by itself.
    fn tidy(&self) -> Result<(), AccessError> {
        let since = now() - WAITS;
        let old = |entry: &Unaccepted| entry.seen_unix < since;
        let kept = self.waiting.load().map_err(|e| table_error(&e))?;
        if kept.records.iter().any(old) {
            self.waiting
                .remove_where(&mut |entry| old(entry))
                .map_err(|e| table_error(&e))?;
        }
        Ok(())
    }
}

impl Access {
    /// The same, matching a certificate nobody pinned to one of the directory's accounts by `matcher`'s rules, when a
    /// trusted proxy says it checked it against an authority.
    #[must_use]
    pub fn with_certificate_match(mut self, matcher: Matcher) -> Access {
        self.matcher = Some(matcher);
        self
    }

    /// Whether certificates nobody pinned are matched to the directory's accounts.
    pub fn matches_certificates(&self) -> bool {
        self.matcher.is_some() && self.directory.is_some()
    }

    /// The directory's account the rules find for a certificate nobody pinned: none for one no authority checked, or
    /// one that names several accounts, or one that may not sign in here.
    fn named(&self, presented: &Presented) -> Result<Option<Who>, AccessError> {
        let (Some(matcher), Some(directory)) = (&self.matcher, &self.directory) else {
            return Ok(None);
        };
        let Some(der) = presented.chain.first().filter(|_| presented.verified) else {
            return Ok(None);
        };
        let lookup = Lookup {
            by: "claims".to_owned(),
            claims: coqui_access_claims::of_certificate(der),
            ..Lookup::default()
        };
        let matched = matcher
            .resolve(&lookup, directory)
            .map_err(|e| provider_error("the directory", &e))?;
        for note in &matched.notes {
            eprintln!("areyto: `certificate_match`: {note}");
        }
        match matched.result {
            // Judged as any sign-in of the account is, so what closes the account to a password closes it here.
            Match::Found(person) => self.by_person(&person.id),
            Match::Ambiguous => {
                eprintln!(
                    "areyto: a certificate is refused: it names several of the directory's accounts"
                );
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Who a certificate a trusted proxy forwarded from `address` is pinned to, or else names
    /// ([`Access::with_certificate_match`]). One that is nobody's waits ([`Access::waiting`]); while a pin that cannot
    /// be read is held, which may be this one's, it is refused as unpinned.
    ///
    /// # Errors
    ///
    /// When the accounts or the pins cannot be read: "could not find out", never a refusal.
    pub fn by_certificate(
        &self,
        presented: &Presented,
        address: Option<IpAddr>,
    ) -> Result<Judged, AccessError> {
        if presented.expired(now()) {
            return Ok(Judged::Expired);
        }
        self.certificates.tidy()?;
        let attempt = Attempt {
            certificate: Some(presented.fingerprint()),
            peer: address.map(|address| address.to_string()),
            secure: Some(true),
            ..Attempt::default()
        };
        let verdict = match self.certificates.accounts.authenticate(attempt) {
            Ok(verdict) => verdict,
            Err(e) => {
                return super::refused_if_unread(
                    &self.certificates.table,
                    &self.certificates.accounts,
                    None,
                    "certificates",
                    &e,
                )
                .map(|_| Judged::Unpinned);
            }
        };
        let Verdict::Valid(Lookup {
            value: person,
            owner,
            ..
        }) = verdict
        else {
            return Ok(match self.named(presented)? {
                Some(who) => {
                    self.certificates.waits_no_more(&presented.fingerprint())?;
                    Judged::Named(who)
                }
                None => Judged::Unpinned,
            });
        };
        // The pin's account, by its id, and the pin its own: one removed and made again since is another.
        Ok(match self.by_person(&person)? {
            Some(who) if owner.as_deref() == Some(who.person.as_str()) => Judged::Account(who),
            _ => Judged::Unpinned,
        })
    }

    /// Whether `person` (an account's id) has the certificate with this fingerprint pinned: not while a pin that
    /// cannot be read is held, which may be this one.
    ///
    /// # Errors
    ///
    /// When the pins cannot be read.
    pub fn holds_certificate(&self, person: &str, fingerprint: &str) -> Result<bool, AccessError> {
        use coqui_access::Directory as _;
        match self.certificates.accounts.lookup(Lookup {
            by: "certificate".to_owned(),
            value: fingerprint.to_owned(),
            ..Lookup::default()
        }) {
            Ok(held) => {
                Ok(held
                    .is_some_and(|held| held.id == person && held.owner.as_deref() == Some(person)))
            }
            Err(e) => super::refused_if_unread(
                &self.certificates.table,
                &self.certificates.accounts,
                None,
                "certificates",
                &e,
            )
            .map(|_| false),
        }
    }

    /// Pins the certificate with this fingerprint to the account `name`, whatever kind of account it is; pinning it
    /// again changes nothing.
    ///
    /// # Errors
    ///
    /// [`PinError`].
    pub fn pin(&self, name: &str, fingerprint: &str) -> Result<Pinned, PinError> {
        let who = self
            .by_name(name)?
            .ok_or_else(|| PinError::NoAccount(name.to_owned()))?;
        self.pin_to(&who, fingerprint)
    }

    /// Pins the certificate with this fingerprint to `who`, an account just judged.
    ///
    /// # Errors
    ///
    /// [`PinError`].
    pub fn pin_to(&self, who: &Who, fingerprint: &str) -> Result<Pinned, PinError> {
        let id = fingerprint_of(fingerprint)?;
        let fingerprint = id.canonical();
        if !limits().allows_field(&who.person) || !limits().allows_field(&who.name) {
            return Err(PinError::Refused(
                "the account's id or name is too long to pin a certificate to".to_owned(),
            ));
        }
        let mut refused = None;
        let mut key = who.name.clone();
        let made = self.certificates.table.update(&mut |records| {
            let mut refuse = |why: String| {
                refused = Some(why.clone());
                Err(SourceError::invalid(why))
            };
            if records.iter().any(|r| {
                r.id != who.person
                    && r.name != who.name
                    && fingerprints(r).any(|f| f == fingerprint)
            }) {
                return refuse("that certificate is pinned to another account".to_owned());
            }
            if let Some(record) = records.iter().find(|r| r.id == who.person) {
                key.clone_from(&record.name);
                let held: Vec<_> = fingerprints(record).collect();
                if !held.contains(&fingerprint) && held.len() >= DEFAULT_MAX_PINS {
                    return refuse(format!(
                        "an account holds at most {DEFAULT_MAX_PINS} certificates; remove one first"
                    ));
                }
                return Ok(None);
            }
            if records.len() >= DEFAULT_MAX_RECORDS {
                return refuse("there is no room for another account's certificates".to_owned());
            }
            // A record under this name with another id is a gone account's: this one takes its place.
            let mut record = PeerRecord::new(&who.person, &who.name, &id);
            record.made_unix = Some(now());
            record.owner = Some(who.person.clone());
            Ok(Some(record))
        });
        if let Some(why) = refused {
            return Err(PinError::Refused(why));
        }
        made.map_err(|e| table_error(&e))?;
        // Adds the pin to a record that lacks it, and takes the certificate off the waiting list.
        self.certificates
            .accounts
            .put(AccountPut {
                name: key,
                secret: Some(fingerprint.clone()),
                owner: Some(who.person.clone()),
                ..AccountPut::default()
            })
            .map_err(|e| {
                let why = provider_error("certificates", &e);
                if e.status == Status::GUATIAO_ERR_BAD_VALUE {
                    PinError::Refused(why.0)
                } else {
                    PinError::Failed(why)
                }
            })?;
        Ok(Pinned {
            name: who.name.clone(),
            fingerprint,
        })
    }

    /// Removes one pin of the account `name`, or every one when `fingerprint` is `None`; whether there was one.
    /// Sign-ins made with a removed certificate end.
    ///
    /// # Errors
    ///
    /// [`PinError::NotAFingerprint`], or [`PinError::Failed`].
    pub fn unpin(&self, name: &str, fingerprint: Option<&str>) -> Result<bool, PinError> {
        let Some(text) = fingerprint else {
            return Ok(self.certificates.forget(name)?);
        };
        let fingerprint = fingerprint_of(text)?.canonical();
        let records = self.certificates.records()?;
        let Some(record) = records.iter().find(|r| r.name == name) else {
            return Ok(false);
        };
        let held: Vec<_> = fingerprints(record).collect();
        if !held.contains(&fingerprint) {
            return Ok(false);
        }
        if held.len() == 1 && record.pins.iter().all(|pin| pin.kind == Pin::FINGERPRINT) {
            return Ok(self.certificates.forget(name)?);
        }
        self.certificates
            .accounts
            .put(AccountPut {
                name: name.to_owned(),
                secret: Some(format!("remove:{fingerprint}")),
                ..AccountPut::default()
            })
            .map_err(|e| provider_error("certificates", &e))?;
        Ok(true)
    }

    /// Removes one of `person`'s (an account's id) own pins; whether they had it.
    ///
    /// # Errors
    ///
    /// As [`Access::unpin`].
    pub fn unpin_own(&self, person: &str, fingerprint: &str) -> Result<bool, PinError> {
        let records = self.certificates.records()?;
        match records.iter().find(|r| r.id == person) {
            Some(record) => self.unpin(&record.name, Some(fingerprint)),
            None => Ok(false),
        }
    }

    /// The certificates pinned, by account name: `name`'s, or everyone's.
    ///
    /// # Errors
    ///
    /// When the pins cannot be read.
    pub fn pins(&self, name: Option<&str>) -> Result<Vec<Pinned>, AccessError> {
        Ok(self
            .certificates
            .records()?
            .iter()
            .filter(|record| name.is_none_or(|name| record.name == name))
            .flat_map(|record| {
                fingerprints(record).map(|fingerprint| Pinned {
                    name: record.name.clone(),
                    fingerprint,
                })
            })
            .collect())
    }

    /// The fingerprints pinned to `person`, an account's id.
    ///
    /// # Errors
    ///
    /// When the pins cannot be read.
    pub fn pins_of(&self, person: &str) -> Result<Vec<String>, AccessError> {
        Ok(self
            .certificates
            .records()?
            .iter()
            .filter(|record| record.id == person)
            .flat_map(fingerprints)
            .collect())
    }

    /// The certificates presented in the last week ([`WAITS`]) that nobody pinned. The list is short and holds one
    /// certificate per address: who is on it proves nothing, and who is missing may not have fitted.
    ///
    /// # Errors
    ///
    /// When the list cannot be read.
    pub fn waiting(&self) -> Result<Vec<coqui_access::Waiting>, AccessError> {
        self.certificates.tidy()?;
        self.certificates
            .accounts
            .waiting()
            .map_err(|e| provider_error("certificates", &e))
    }
}
