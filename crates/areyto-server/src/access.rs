//! People and rights: who a bearer key or a name and password is, and which of areyto's rights
//! they hold through catalog-wide grants.
//!
//! Keys, password accounts and pinned certificates are coqui-access providers used as libraries, their records kept in
//! the catalog through coqui-access-kit's tables (`coqui_access_kit::db`, one kind each, [`kinds`]) on a connection of
//! their own; an LDAP directory's accounts are the directory's ([`Access::with_directory`]). An account is one name,
//! whichever holds it: a directory account whose name a key or a password account here has is refused. Grants come
//! from `[access] grants` in areyto.cfg, else from the catalog, and are evaluated as one deny-overrides ACL. Every
//! process on a catalog sees the others' changes. Nothing here shows a key, a password or a hash.
//!
//! An account that cannot be used is closed, not absent: one whose record is damaged, one sharing an id, a key or a pin
//! with another, and a key and a password account of one name or id. [`Access::accounts`] says why.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::sync::Arc;
use core::fmt;
use std::sync::{PoisonError, RwLock};

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_core::{DbStore, People, Settings};
use coqui_access::guatiao::Status;
use coqui_access::guatiao::library::ProviderError;
use coqui_access::{
    AccountInfo, AccountPut, Accounts, Attempt, Authenticator, Directory, Lookup, Person,
    PutIntent, Subject, Verdict, error,
};
use coqui_access_acl::{Acl, Context, Entry, Mode, Options, Principal};
use coqui_access_key::{KeyRecord, Keys};
use coqui_access_kit::db::DbTable;
use coqui_access_kit::table::{Keyed, Revision, SourceError, Table};
use coqui_access_ldap::LdapAccounts;
use coqui_access_password::{AccountRecord, PasswordAccounts};

mod certificates;
mod manage;

pub use certificates::{Judged, PinError, Pinned, WAITS};
pub use manage::{ABOUT, Change};

/// areyto's rights. A right's bit is its place in [`ALL`](crate::access::rights::ALL): append new
/// rights, never reorder.
pub mod rights {
    use std::sync::OnceLock;

    use coqui_access_acl::RightsSchema;

    /// See that an item is there: it appears in lists and searches.
    pub const LIST: &str = "list";
    /// Open an item's page and its metadata.
    pub const VIEW: &str = "view";
    /// See an item marked sensitive.
    pub const VIEW_SENSITIVE: &str = "view_sensitive";
    /// Play an item on a target of one's own.
    pub const PLAY: &str = "play";
    /// Play an item on a cast receiver.
    pub const CAST: &str = "play.cast";
    /// Stream an item's bytes to a client.
    pub const STREAM: &str = "play.stream";
    /// Hand a play session to someone else.
    pub const SHARE: &str = "play.share";
    /// Replay a capture onto a network.
    pub const REPLAY: &str = "play.replay";
    /// Convert an item and write the result out.
    pub const EXPORT: &str = "export";
    /// Download an item's original bytes.
    pub const DOWNLOAD: &str = "download";
    /// Change an item's metadata.
    pub const EDIT_METADATA: &str = "edit_metadata";
    /// Change an item's labels and sensitivity.
    pub const CLASSIFY: &str = "classify";
    /// Copy items to another node.
    pub const REPLICATE: &str = "replicate";
    /// Change people, grants and the node's settings.
    pub const MANAGE: &str = "manage";
    /// Work as a node: check in, claim jobs, read their items and send back what they found.
    pub const NODE_WORK: &str = "node.work";
    /// Every right, in bit order.
    pub const ALL: [&str; 15] = [
        LIST,
        VIEW,
        VIEW_SENSITIVE,
        PLAY,
        CAST,
        STREAM,
        SHARE,
        REPLAY,
        EXPORT,
        DOWNLOAD,
        EDIT_METADATA,
        CLASSIFY,
        REPLICATE,
        MANAGE,
        NODE_WORK,
    ];
    /// The alias for [`LIST`], [`VIEW`] and [`PLAY`].
    pub const READ: &str = "read";
    /// The alias for every right.
    pub const FULL: &str = "full";

    /// The schema of [`ALL`] and the aliases, built once.
    pub fn schema() -> &'static RightsSchema {
        static SCHEMA: OnceLock<RightsSchema> = OnceLock::new();
        SCHEMA.get_or_init(|| {
            RightsSchema::builder()
                .rights(ALL)
                .alias(READ, [LIST, VIEW, PLAY])
                .alias(FULL, ALL)
                .build()
                .expect("the rights are distinct printable names")
        })
    }
}

/// The kinds of record kept in the catalog's people's records (`coqui_access_kit::db`, through
/// [`DbStore::into_people`](areyto_core::DbStore::into_people)).
pub mod kinds {
    /// Bearer keys (`coqui_access_key::KeyRecord`), by account name.
    pub const KEY: &str = "key";
    /// Password accounts (`coqui_access_password::AccountRecord`), by account name.
    pub const PASSWORD: &str = "password";
    /// The certificates pinned to accounts (`coqui_access_mtls::PeerRecord`), by account name.
    pub const CERTIFICATE: &str = "certificate";
    /// The certificates presented that nobody pinned (`coqui_access_mtls::Unaccepted`), by fingerprint.
    pub const CERTIFICATE_WAITING: &str = "certificate_waiting";
    /// Grants ([`Grant`](super::Grant)), by subject; unused while areyto.cfg sets them.
    pub const GRANT: &str = "grant";
    /// Each account's sign-in generation, by its name trimmed and lower-cased ([`Access::generation`](super::Access::generation)).
    pub const GENERATION: &str = "generation";
    /// The sign-in tries counted for every process sharing the catalog (`coqui_access_kit::throttle::Tries`), where
    /// its database lets several share it ([`Access::tries`](super::Access::tries)).
    pub const TRIES: &str = "throttle";
    /// Sign-ins (`coqui_access_kit::session::SessionRecord`), by session id, each its account's
    /// ([`crate::signins`]).
    pub const SIGN_IN: &str = "sign_in";
    /// What areyto keeps beside each sign-in ([`Note`](crate::signins::Note)), by session id.
    pub const SIGN_IN_NOTE: &str = "sign_in_note";
}

/// An account in the catalog as whoever manages it sees it ([`Access::accounts`]).
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Account {
    /// Its name; for one that cannot be used, the name its record is kept under.
    pub name: String,
    /// What the record is: `key`, `password`, or `certificate` for the pins of an account.
    pub kind: String,
    /// The groups it is in; none for one whose record cannot be used.
    pub groups: Vec<String>,
    /// Refused until it is enabled again.
    pub disabled: bool,
    /// Why it cannot be used, in words that hold no secret; absent for one that can.
    pub unreadable_reason: Option<String>,
}

/// Why an account cannot be used where its provider gives no reason: its record does not read at all.
const DAMAGED: &str = "its record cannot be read";

/// Who signed in, as the account provider knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// The account's stable id: what a `person:` grant names.
    pub person: String,
    /// The account's name: what an `account:` grant names.
    pub name: String,
    /// The account's groups: what a `group:` grant names (compared lowercase).
    pub groups: Vec<String>,
}

/// Rights given to a subject across the whole catalog: an entry of `[access] grants` in areyto.cfg,
/// or a record in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct Grant {
    /// `group:<g>`, `person:<id>`, `account:<name>`, or `any` (anyone signed in).
    pub subject: String,
    /// Right and alias names, as given.
    pub rights: Vec<String>,
}

impl Keyed for Grant {
    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.subject)
    }

    /// The account a `person:` or `account:` grant names, so it goes with the account; a group's and `any` are
    /// nobody's.
    fn account(&self) -> Option<Cow<'_, str>> {
        self.subject
            .strip_prefix("person:")
            .or_else(|| self.subject.strip_prefix("account:"))
            .map(Cow::Borrowed)
    }
}

/// An account's sign-in generation, by its name trimmed and lower-cased: sign-ins and known devices' marks made under
/// another are nobody's.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Generation {
    name: String,
    generation: i64,
}

impl Keyed for Generation {
    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.name)
    }

    /// The account's own, so it goes with the account.
    fn account(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(&self.name))
    }
}

impl Generation {
    /// A first generation no earlier one under the name can have been made at, but by chance.
    fn first(name: String) -> Result<Generation, AccessError> {
        let mut bytes = [0_u8; 4];
        getrandom::fill(&mut bytes).map_err(|e| AccessError(format!("no random bytes: {e}")))?;
        Ok(Generation {
            name,
            generation: i64::from(u32::from_be_bytes(bytes)),
        })
    }

    fn value(&self) -> u64 {
        self.generation.unsigned_abs()
    }
}

/// An account's name as its generation is kept under, and as a known device's mark compares it.
fn generation_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Why people or grants could not be read or changed. Never holds a key, a password or a hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessError(pub String);

impl fmt::Display for AccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl core::error::Error for AccessError {}

/// Bearer keys, password accounts, a directory's accounts, pinned certificates and catalog-wide grants.
pub struct Access {
    keys: Keys,
    passwords: PasswordAccounts,
    key_table: DbTable<KeyRecord>,
    password_table: DbTable<AccountRecord>,
    certificates: certificates::Certificates,
    directory: Option<LdapAccounts>,
    /// The rules matching a certificate nobody pinned to one of the directory's accounts.
    matcher: Option<coqui_access_kit::matcher::Matcher>,
    grant_table: DbTable<Grant>,
    grants: Grants,
    generations: DbTable<Generation>,
    /// Where processes sharing the catalog count sign-in tries together; `None` where the database has one.
    tries: Option<DbTable<coqui_access_kit::throttle::Tries>>,
    // Last: every table above holds its connection, which this keeps open.
    people: People,
}

/// Where the grants come from.
enum Grants {
    /// `[access] grants`, compiled once.
    Configured(Arc<Compiled>),
    /// The catalog's, compiled again when their revision moves.
    Catalog(RwLock<Option<(Revision, Arc<Compiled>)>>),
}

/// The grants as given and as the ACL they compile to.
struct Compiled {
    list: Vec<Grant>,
    acl: Acl,
}

impl fmt::Debug for Access {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Access")
            .field("grants_configured", &self.grants_configured())
            .finish_non_exhaustive()
    }
}

impl Access {
    /// Keys, password accounts and grants in the catalog `store` is connected to, through that connection alone
    /// ([`DbStore::into_people`]). `configured` is `[access] grants` from areyto.cfg: when given, the grants are those
    /// and cannot be changed here; else they are the catalog's, which start, once per catalog, with `group:admin` →
    /// `full`.
    ///
    /// # Errors
    ///
    /// When the records cannot be read or hold what is not valid, or `configured` names an unknown right or subject.
    pub fn open(store: DbStore, configured: Option<&[Grant]>) -> Result<Access, AccessError> {
        let shared = store.listens();
        let people = store.into_people();
        let tables = people.tables();
        // One name is one account across keys and passwords.
        let key_table = tables
            .table::<KeyRecord>(kinds::KEY)
            .apart_from(&[kinds::PASSWORD]);
        let keys = Keys::builder()
            .table(Arc::new(key_table.clone()))
            .build()
            .map_err(|reason| AccessError(format!("bearer keys: {reason}")))?;
        let password_table = tables
            .table::<AccountRecord>(kinds::PASSWORD)
            .apart_from(&[kinds::KEY]);
        let passwords = PasswordAccounts::builder()
            .table(Arc::new(password_table.clone()))
            .build()
            .map_err(|reason| AccessError(format!("password accounts: {reason}")))?;
        let certificates = certificates::Certificates::open(tables)?;
        let grant_table = tables.table::<Grant>(kinds::GRANT);
        let grants = match configured {
            Some(list) => Grants::Configured(Arc::new(Compiled::compile(list.to_vec())?)),
            None => {
                seed_grants(&grant_table)?;
                Grants::Catalog(RwLock::new(None))
            }
        };
        Ok(Access {
            keys,
            passwords,
            key_table,
            password_table,
            certificates,
            directory: None,
            matcher: None,
            grant_table,
            grants,
            generations: tables.table(kinds::GENERATION),
            tries: shared.then(|| tables.table(kinds::TRIES)),
            people,
        })
    }

    /// The same, asking `directory` about the names no key or password account here has.
    #[must_use]
    pub fn with_directory(mut self, directory: LdapAccounts) -> Access {
        self.directory = Some(directory);
        self
    }

    /// The same, in a catalog of its own in memory: nothing outlives the value.
    ///
    /// # Panics
    ///
    /// When the database cannot start in memory.
    pub fn in_memory() -> Access {
        let store = DbStore::in_memory(Settings::default()).expect("the database starts in memory");
        Access::open(store, None).expect("an empty catalog's records are valid")
    }

    /// Makes a bearer key for a new account `name` in `groups`; answers the key, once.
    ///
    /// # Errors
    ///
    /// When `name` is taken by a key or a password account, here or in another process on the catalog, or the key
    /// cannot be kept.
    pub fn add_key(&self, name: &str, groups: &[&str]) -> Result<String, AccessError> {
        let outcome = self
            .keys
            .put(AccountPut {
                name: name.to_owned(),
                groups: Some(owned(groups)),
                intent: Some(PutIntent::Create),
                ..AccountPut::default()
            })
            .map_err(|error| made(name, "bearer keys", &error))?;
        outcome
            .secret
            .ok_or_else(|| AccessError("bearer keys: no key was made".to_owned()))
    }

    /// A password account `name` in `groups`.
    ///
    /// # Errors
    ///
    /// When `name` is taken (as [`Access::add_key`]), the password is empty or too long, or the account cannot be
    /// kept.
    pub fn add_password(
        &self,
        name: &str,
        password: &str,
        groups: &[&str],
    ) -> Result<(), AccessError> {
        self.passwords
            .put(AccountPut {
                name: name.to_owned(),
                secret: Some(password.to_owned()),
                groups: Some(owned(groups)),
                intent: Some(PutIntent::Create),
                ..AccountPut::default()
            })
            .map(drop)
            .map_err(|error| made(name, "password accounts", &error))
    }

    /// Removes the account `name`, a key's or a password account's, with everything of it: its key or password, the
    /// certificates pinned to it and the grants naming it; whether there was one. Every process on the catalog refuses
    /// its sign-ins from their next request, and one made again under the name holds nothing of it.
    ///
    /// # Errors
    ///
    /// When the records cannot be changed.
    pub fn remove(&self, name: &str) -> Result<bool, AccessError> {
        let key = held(&self.key_table, name, "bearer keys")?;
        let password = held(&self.password_table, name, "password accounts")?;
        match key.or(password) {
            Some(id) => self.remove_account(name, &id).map(|()| true),
            None => Ok(false),
        }
    }

    /// Removes the bearer key of the account `name`, and with it the account, as [`Access::remove`]; whether it had
    /// one. Every process on the catalog refuses the key from its next sign-in. A password account sharing the name,
    /// which closes both, goes with it.
    ///
    /// # Errors
    ///
    /// When the keys cannot be changed.
    pub fn remove_key(&self, name: &str) -> Result<bool, AccessError> {
        match held(&self.key_table, name, "bearer keys")? {
            Some(id) => self.remove_account(name, &id).map(|()| true),
            None => Ok(false),
        }
    }

    /// Every record of the account `name` whose id is `id`, of every kind at once, then the grants naming it kept
    /// before records said whose they are.
    fn remove_account(&self, name: &str, id: &str) -> Result<(), AccessError> {
        self.people
            .tables()
            .remove_account(&[name, id])
            .map_err(|e| AccessError(format!("the accounts: {e}")))?;
        for subject in [format!("account:{name}"), format!("person:{id}")] {
            self.grant_table
                .remove(&subject)
                .map_err(|e| AccessError(format!("grants: {e}")))?;
        }
        // Kept under the name as a mark compares it, which may not be the name as the account has it.
        self.generations
            .remove(&generation_key(name))
            .map_err(|e| AccessError(format!("sign-in generations: {e}")))?;
        Ok(())
    }

    /// The sign-in generation of the account `name`: `None` while none was made ([`Access::generation_made`]).
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    pub fn generation(&self, name: &str) -> Result<Option<u64>, AccessError> {
        self.generations
            .get(&generation_key(name))
            .map(|held| held.as_ref().map(Generation::value))
            .map_err(|e| AccessError(format!("sign-in generations: {e}")))
    }

    /// The same, made when there is none: a random first one, so an account made again under an old name matches no
    /// sign-in or mark of the old one's.
    ///
    /// # Errors
    ///
    /// When it cannot be read or kept.
    pub fn generation_made(&self, name: &str) -> Result<u64, AccessError> {
        if let Some(held) = self.generation(name)? {
            return Ok(held);
        }
        match self
            .generations
            .put_new(Generation::first(generation_key(name))?)
        {
            Ok(()) | Err(SourceError::Taken) => {}
            Err(e) => return Err(AccessError(format!("sign-in generations: {e}"))),
        }
        self.generation(name)?
            .ok_or_else(|| AccessError("sign-in generations: none was kept".to_owned()))
    }

    /// Ends every sign-in of the account `name` and makes every mark of a device it signed in from nobody's, for every
    /// process on the catalog: its generation rises. What a password change and signing out everywhere do; its keys
    /// are untouched.
    ///
    /// # Errors
    ///
    /// When the generation cannot be kept.
    pub fn end_sign_ins(&self, name: &str) -> Result<(), AccessError> {
        let key = generation_key(name);
        let raised = self.generations.update_one(&key, &mut |held| {
            Ok(Some(match held {
                Some(held) => Generation {
                    name: held.name.clone(),
                    generation: held.generation.wrapping_add(1),
                },
                None => {
                    Generation::first(key.clone()).map_err(|e| SourceError::unavailable(e.0))?
                }
            }))
        });
        match raised {
            Ok(()) => Ok(()),
            // Over one that cannot be read: a new first generation stands for it.
            Err(SourceError::Unreadable) => self
                .generations
                .replace(Generation::first(key)?)
                .map_err(|e| AccessError(format!("sign-in generations: {e}"))),
            Err(e) => Err(AccessError(format!("sign-in generations: {e}"))),
        }
    }

    /// The tables of the catalog's sign-ins and of what is kept beside them ([`crate::signins::SignIns`]).
    pub fn sign_in_tables(
        &self,
    ) -> (
        DbTable<coqui_access_kit::session::SessionRecord>,
        DbTable<crate::signins::Note>,
    ) {
        let tables = self.people.tables();
        (
            tables.table(kinds::SIGN_IN),
            tables.table(kinds::SIGN_IN_NOTE),
        )
    }

    /// Whether `person`, an account's id, is the directory's: a directory's id is a distinguished name, which no id
    /// made here is.
    pub fn of_directory(person: &str) -> bool {
        person.contains('=')
    }

    /// The table sign-in tries are counted on by every process sharing the catalog; `None` where its database lets
    /// one process alone open it, which then counts them itself.
    pub fn tries(&self) -> Option<Arc<dyn Table<coqui_access_kit::throttle::Tries>>> {
        self.tries
            .clone()
            .map(|table| Arc::new(table) as Arc<dyn Table<coqui_access_kit::throttle::Tries>>)
    }

    /// Gives the account `name` a new bearer key, its id and groups kept; answers the key, once, or `None` when the
    /// account has no key (a password account included). Every process on the catalog refuses the old key from its
    /// next sign-in.
    ///
    /// # Errors
    ///
    /// When the keys cannot be read or changed.
    pub fn rotate_key(&self, name: &str) -> Result<Option<String>, AccessError> {
        // A put that says nothing but the name gives an account there is another key.
        let outcome = match self.keys.put(AccountPut {
            name: name.to_owned(),
            intent: Some(PutIntent::Change),
            ..AccountPut::default()
        }) {
            Err(error) if error.status == Status::GUATIAO_ERR_NOT_FOUND => return Ok(None),
            outcome => outcome.map_err(|error| provider_error("bearer keys", &error))?,
        };
        outcome
            .secret
            .map(Some)
            .ok_or_else(|| AccessError("bearer keys: no key was made".to_owned()))
    }

    /// The key and password accounts of the catalog, and the certificate pins that cannot be used, by name; a
    /// directory's accounts are the directory's and are not listed. One that cannot be used says why.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read.
    pub fn accounts(&self) -> Result<Vec<Account>, AccessError> {
        let keys = accounts_of(&self.keys, "bearer keys")?;
        let passwords = accounts_of(&self.passwords, "password accounts")?;
        let mut listed = Vec::new();
        for (kind, own, other) in [
            (kinds::KEY, &keys, &passwords),
            (kinds::PASSWORD, &passwords, &keys),
        ] {
            listed.extend(own.iter().map(|held| {
                let why = shared(&held.name, &held.id, other)
                    .map(str::to_owned)
                    .or_else(|| why_unreadable(held));
                account(kind, held, why)
            }));
        }
        listed.extend(
            self.certificates
                .closed()?
                .iter()
                .map(|held| account(kinds::CERTIFICATE, held, why_unreadable(held))),
        );
        listed.sort_by(|a, b| (&a.name, &a.kind).cmp(&(&b.name, &b.kind)));
        Ok(listed)
    }

    /// Who a bearer key is: `Ok(None)` for a key no provider knows or one refused (disabled,
    /// expired), and while a key that cannot be read is held, which may be this one.
    ///
    /// # Errors
    ///
    /// When the keys cannot be read: "could not find out", never a refusal.
    pub fn by_key(&self, key: &str) -> Result<Option<Who>, AccessError> {
        let attempt = Attempt {
            secret: Some(key.to_owned()),
            ..Attempt::default()
        };
        match signed_in(&self.keys, attempt) {
            Ok(Some(who)) => self.unless_shared(who, &self.passwords, "password accounts"),
            Ok(None) => Ok(None),
            Err(error) => {
                refused_if_unread(&self.key_table, &self.keys, None, "bearer keys", &error)
            }
        }
    }

    /// Who a name and password are: `Ok(None)` when refused. A password account here answers for its name; any other
    /// name is the directory's to judge, where a wrong password may count toward that account's lockout.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read: "could not find out", never a refusal.
    pub fn by_password(&self, name: &str, password: &str) -> Result<Option<Who>, AccessError> {
        let attempt = || Attempt {
            name: Some(name.to_owned()),
            secret: Some(password.to_owned()),
            ..Attempt::default()
        };
        // An account here that cannot be read is there, and refused: the directory never answers for its name.
        let own = |error| {
            refused_if_unread(
                &self.password_table,
                &self.passwords,
                Some(name),
                "password accounts",
                &error,
            )
        };
        let verdict = match self.passwords.authenticate(attempt()) {
            Ok(verdict) => verdict,
            Err(error) => return own(error),
        };
        match verdict {
            Verdict::Valid(lookup) => match self.passwords.lookup(lookup) {
                Ok(Some(found)) => self.unless_shared(who(found), &self.keys, "bearer keys"),
                Ok(None) => Ok(None),
                Err(error) => own(error),
            },
            Verdict::Invalid => Ok(None),
            Verdict::Unknown => {
                let Some(directory) = &self.directory else {
                    return Ok(None);
                };
                if self.held_here(name)? {
                    return Ok(None);
                }
                let found = signed_in(directory, attempt())
                    .map_err(|error| provider_error("the directory", &error))?;
                self.only_theirs(found)
            }
        }
    }

    /// Whether a key or a password account in the catalog has `name`, disabled ones and those that cannot be read
    /// included.
    fn held_here(&self, name: &str) -> Result<bool, AccessError> {
        Ok(holds(&self.password_table, name)? || holds(&self.key_table, name)?)
    }

    /// `found` in the directory, unless an account here has the name the directory gives it: two people would hold
    /// one name's grants.
    fn only_theirs(&self, found: Option<Who>) -> Result<Option<Who>, AccessError> {
        match found {
            Some(who) if self.held_here(&who.name)? => {
                eprintln!(
                    "areyto: the directory's account `{}` is refused: an account here has that name",
                    who.name.escape_debug()
                );
                Ok(None)
            }
            found => Ok(found),
        }
    }

    /// The password or key account in the catalog whose `by` (`id` or `name`) is `value`, enabled.
    fn own(&self, by: &str, value: &str) -> Result<Found, AccessError> {
        let lookup = || Lookup {
            by: by.to_owned(),
            value: value.to_owned(),
            ..Lookup::default()
        };
        let passwords = found(
            self.passwords.lookup(lookup()),
            &self.password_table,
            &self.passwords,
            (by, value),
            "password accounts",
        )?;
        if let Found::Account(who) = passwords {
            return Ok(match self.unless_shared(who, &self.keys, "bearer keys")? {
                Some(who) => Found::Account(who),
                None => Found::Unreadable,
            });
        }
        match found(
            self.keys.lookup(lookup()),
            &self.key_table,
            &self.keys,
            (by, value),
            "bearer keys",
        )? {
            Found::Account(who) => Ok(
                match self.unless_shared(who, &self.passwords, "password accounts")? {
                    Some(who) => Found::Account(who),
                    None => Found::Unreadable,
                },
            ),
            Found::Nobody => Ok(passwords),
            keys => Ok(keys),
        }
    }

    /// `who`, an account of one kind, unless one of `other`'s has its name or its id: both are closed, since one name
    /// is one account and its grants would be two people's.
    fn unless_shared(
        &self,
        who: Who,
        other: &dyn Accounts,
        what: &str,
    ) -> Result<Option<Who>, AccessError> {
        match shared(&who.name, &who.person, &accounts_of(other, what)?) {
            Some(why) => {
                eprintln!(
                    "areyto: the account `{}` is refused: {why}",
                    who.name.escape_debug()
                );
                Ok(None)
            }
            None => Ok(Some(who)),
        }
    }

    /// The directory's account whose `by` is `value`.
    fn theirs(&self, by: &str, value: &str) -> Result<Option<Who>, AccessError> {
        let Some(directory) = &self.directory else {
            return Ok(None);
        };
        directory
            .lookup(Lookup {
                by: by.to_owned(),
                value: value.to_owned(),
                ..Lookup::default()
            })
            .map(|found| found.map(who))
            .map_err(|error| provider_error("the directory", &error))
    }

    /// The account `name`, whatever kind it is: `Ok(None)` when there is none, or it is disabled.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read, the account `name` here among them: it is there, and is nobody's to judge.
    pub fn by_name(&self, name: &str) -> Result<Option<Who>, AccessError> {
        match self.own("name", name)? {
            Found::Account(who) => Ok(Some(who)),
            Found::Unreadable => Err(AccessError(format!(
                "the account `{}` cannot be used",
                name.escape_debug()
            ))),
            Found::Nobody => self.only_theirs(self.theirs("name", name)?),
        }
    }

    /// Who the account with id `person` is now, a password or key account here or one of the directory's: `Ok(None)`
    /// once it is removed or disabled. A sign-in is judged as its account stands at each request, its groups included.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read: "could not find out", never a refusal.
    pub fn by_person(&self, person: &str) -> Result<Option<Who>, AccessError> {
        if !Access::of_directory(person) {
            return Ok(match self.own("id", person)? {
                Found::Account(who) => Some(who),
                // It may be the one that cannot be used: refused, until it can be.
                Found::Unreadable => {
                    eprintln!("areyto: a sign-in is refused: an account here cannot be used");
                    None
                }
                Found::Nobody => None,
            });
        }
        let Some(found) = self.theirs("id", person)? else {
            return Ok(None);
        };
        // Looked up by its name too, since that is the lookup `user_filter` narrows.
        let found = self
            .theirs("name", &found.name)?
            .filter(|named| named.person == found.person);
        self.only_theirs(found)
    }

    /// Whether the grants are areyto.cfg's `[access] grants`, which [`Access::grant`] does not change.
    pub fn grants_configured(&self) -> bool {
        matches!(self.grants, Grants::Configured(_))
    }

    /// Adds a catalog-wide grant, merged into the subject's grant if it has one.
    ///
    /// # Errors
    ///
    /// When areyto.cfg sets the grants; an unknown right or alias, or a bad subject, naming it; or grants that
    /// cannot be kept.
    pub fn grant(&self, subject: &str, rights: &[&str]) -> Result<(), AccessError> {
        let (subject, _) = parse_subject(subject)?;
        check_rights(rights.iter().copied())?;
        if self.grants_configured() {
            return Err(AccessError(
                "the grants are set by `[access] grants` in areyto.cfg; change them there"
                    .to_owned(),
            ));
        }
        let mut refused = None;
        self.grant_table
            .update(&mut |held| {
                let mut list = held.to_vec();
                let merged = match list.iter_mut().find(|grant| grant.subject == subject) {
                    Some(grant) => {
                        for right in rights {
                            if !grant.rights.iter().any(|kept| kept == right) {
                                grant.rights.push((*right).to_owned());
                            }
                        }
                        grant.clone()
                    }
                    None => {
                        let grant = Grant {
                            subject: subject.clone(),
                            rights: owned(rights),
                        };
                        list.push(grant.clone());
                        grant
                    }
                };
                if let Err(why) = Compiled::compile(list) {
                    refused = Some(why);
                    return Err(SourceError::invalid("the grants are refused"));
                }
                Ok(Some(merged))
            })
            .map_err(|e| {
                refused
                    .take()
                    .unwrap_or_else(|| AccessError(format!("grants: {e}")))
            })
    }

    /// The grants: areyto.cfg's in its order, else the catalog's by subject. None when they cannot be read.
    pub fn grants(&self) -> Vec<Grant> {
        self.compiled()
            .map(|compiled| compiled.list.clone())
            .unwrap_or_default()
    }

    /// Every right `who` holds through the grants, aliases expanded, in `rights::ALL` order.
    pub fn rights(&self, who: &Who) -> Vec<String> {
        let schema = rights::schema();
        let person = person(who);
        let context = Context::new(schema).person(&person);
        // A check that cannot be made, or grants that cannot be read, grant nothing.
        let Ok(compiled) = self.compiled() else {
            return Vec::new();
        };
        match compiled.acl.check(&context, &schema.all()) {
            Ok(decision) => schema
                .names(&decision.granted)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Whether `who` holds `right` (a right or an alias: every right it stands for). An unknown
    /// name is never held.
    pub fn allows(&self, who: &Who, right: &str) -> bool {
        self.compiled()
            .is_ok_and(|compiled| allowed(&compiled, who, right))
    }

    /// The current grants: the catalog's are read again only when their revision moved.
    fn compiled(&self) -> Result<Arc<Compiled>, AccessError> {
        let compiled = match &self.grants {
            Grants::Configured(compiled) => return Ok(Arc::clone(compiled)),
            Grants::Catalog(compiled) => compiled,
        };
        let unread = |e: SourceError| AccessError(format!("grants: {e}"));
        let kept = compiled
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let read = match &kept {
            Some((at, kept)) => match self.grant_table.changes_since(*at).map_err(unread)? {
                None => return Ok(Arc::clone(kept)),
                Some(read) => read,
            },
            None => self.grant_table.load().map_err(unread)?,
        };
        // A grant that cannot be read may be one that denies: none is judged without it.
        if let Some(key) = read.unreadable.first() {
            return Err(AccessError(format!("the grant of `{key}` cannot be read")));
        }
        let fresh = Arc::new(Compiled::compile(read.records)?);
        *compiled.write().unwrap_or_else(PoisonError::into_inner) =
            Some((read.revision, Arc::clone(&fresh)));
        Ok(fresh)
    }
}

/// Whether `compiled` gives `who` every right `right` stands for; an unknown name is never held.
fn allowed(compiled: &Compiled, who: &Who, right: &str) -> bool {
    let schema = rights::schema();
    let Ok(wanted) = schema.rights([right]) else {
        return false;
    };
    if wanted.is_empty() {
        return false;
    }
    let person = person(who);
    let context = Context::new(schema).person(&person);
    compiled
        .acl
        .check(&context, &wanted)
        .is_ok_and(|decision| decision.allowed)
}

/// The first grant of a catalog, `group:admin` → `full`, written only while its grants were never written: of
/// processes opening a fresh catalog at once, one writes it.
fn seed_grants(table: &DbTable<Grant>) -> Result<(), AccessError> {
    let unwritten = |e: SourceError| AccessError(format!("grants: {e}"));
    if table.load().map_err(unwritten)?.revision != Revision::default() {
        return Ok(());
    }
    match table.put_new(Grant {
        subject: "group:admin".to_owned(),
        rights: vec![rights::FULL.to_owned()],
    }) {
        Ok(()) | Err(SourceError::Taken) => Ok(()),
        Err(e) => Err(unwritten(e)),
    }
}

/// The id of the account `name` in `table`: `None` when it holds no such account, the name itself for one held that
/// cannot be read (its id is not known; its records are kept under the name).
fn held<T>(table: &DbTable<T>, name: &str, what: &str) -> Result<Option<String>, AccessError>
where
    T: Identified + Keyed + ToValue + FromValue + Clone + Send,
{
    match table.get(name) {
        Ok(found) => Ok(found.map(|record| record.id().to_owned())),
        Err(SourceError::Unreadable) => Ok(Some(name.to_owned())),
        Err(e) => Err(AccessError(format!("{what}: {e}"))),
    }
}

/// Whether `table` holds `name`, a record that cannot be read included.
fn holds<T>(table: &DbTable<T>, name: &str) -> Result<bool, AccessError>
where
    T: Keyed + ToValue + FromValue + Clone + Send,
{
    match table.get(name) {
        Ok(found) => Ok(found.is_some()),
        Err(SourceError::Unreadable) => Ok(true),
        Err(e) => Err(AccessError(format!("the accounts: {e}"))),
    }
}

/// The accounts a provider holds, those it cannot use included.
fn accounts_of(provider: &dyn Accounts, what: &str) -> Result<Vec<AccountInfo>, AccessError> {
    provider
        .accounts()
        .map_err(|error| provider_error(what, &error))
}

/// What the account `name` with id `id`, of one kind, has in common with one of `other`, the other kind's.
fn shared(name: &str, id: &str, other: &[AccountInfo]) -> Option<&'static str> {
    if other.iter().any(|held| held.name == name) {
        Some("a key account and a password account have this name")
    } else if other
        .iter()
        .any(|held| held.unreadable != Some(true) && held.id == id)
    {
        Some("a key account and a password account have this id")
    } else {
        None
    }
}

fn why_unreadable(held: &AccountInfo) -> Option<String> {
    (held.unreadable == Some(true)).then(|| {
        held.unreadable_reason
            .clone()
            .unwrap_or_else(|| DAMAGED.to_owned())
    })
}

fn account(kind: &str, held: &AccountInfo, unreadable_reason: Option<String>) -> Account {
    Account {
        name: held.name.clone(),
        kind: kind.to_owned(),
        groups: held.groups.clone(),
        disabled: held.disabled == Some(true),
        unreadable_reason,
    }
}

/// What a lookup of an account here found.
enum Found {
    Account(Who),
    /// None that can be read, and one that cannot may be it.
    Unreadable,
    Nobody,
}

/// What a provider's lookup by `asked` (`name` or `id`, and the value) over `table` answered.
fn found<T>(
    answered: Result<Option<Person>, ProviderError>,
    table: &DbTable<T>,
    provider: &dyn Accounts,
    asked: (&str, &str),
    what: &str,
) -> Result<Found, AccessError>
where
    T: Keyed + ToValue + FromValue + Clone + Send,
{
    match answered {
        Ok(Some(person)) => Ok(Found::Account(who(person))),
        Ok(None) => Ok(Found::Nobody),
        Err(error) => {
            let (by, value) = asked;
            let key = (by == "name").then_some(value);
            if unread(table, provider, key)? {
                Ok(Found::Unreadable)
            } else {
                Err(provider_error(what, &error))
            }
        }
    }
}

/// Whether a record cannot be used, the one under `key` or any when `None`: one `table` cannot read, or one `provider`
/// read and set aside. Their failing to answer is "could not find out".
fn unread<T>(
    table: &DbTable<T>,
    provider: &dyn Accounts,
    key: Option<&str>,
) -> Result<bool, AccessError>
where
    T: Keyed + ToValue + FromValue + Clone + Send,
{
    let failed = |e: SourceError| AccessError(format!("the accounts: {e}"));
    let unreadable = match key {
        Some(key) => match table.get(key) {
            Err(SourceError::Unreadable) => true,
            Ok(_) => false,
            Err(e) => return Err(failed(e)),
        },
        None => !table.load().map_err(failed)?.unreadable.is_empty(),
    };
    Ok(unreadable
        || accounts_of(provider, "the accounts")?
            .iter()
            .any(|held| held.unreadable == Some(true) && key.is_none_or(|key| held.name == key)))
}

/// A sign-in's failure in `provider` over `table`: a refusal, logged, when it holds a record it cannot use that may be
/// the one asked for (under `key`, or any when `None`); else "could not find out".
fn refused_if_unread<T>(
    table: &DbTable<T>,
    provider: &dyn Accounts,
    key: Option<&str>,
    what: &str,
    error: &ProviderError,
) -> Result<Option<Who>, AccessError>
where
    T: Keyed + ToValue + FromValue + Clone + Send,
{
    if unread(table, provider, key)? {
        eprintln!("areyto: a sign-in is refused: {what} hold a record that cannot be used");
        Ok(None)
    } else {
        Err(provider_error(what, error))
    }
}

/// A record of an account, by its id.
trait Identified {
    fn id(&self) -> &str;
}

impl Identified for KeyRecord {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Identified for AccountRecord {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A provider's refusal to make the account `name`, "taken" when another account holds it.
fn made(name: &str, what: &str, error: &ProviderError) -> AccessError {
    if error::is_taken(error) {
        AccessError(format!("the account name `{name}` is taken"))
    } else {
        provider_error(what, error)
    }
}

impl From<areyto_core::Error> for AccessError {
    fn from(e: areyto_core::Error) -> AccessError {
        AccessError(format!("the catalog: {e}"))
    }
}

/// Checks `[access] grants` as areyto.cfg gives them.
///
/// # Errors
///
/// The first unknown right or alias, bad subject or grant naming no right, by name.
pub fn check_grants(grants: &[Grant]) -> Result<(), String> {
    Compiled::compile(grants.to_vec())
        .map(drop)
        .map_err(|e| e.0)
}

impl Compiled {
    /// The ACL of `list`, every subject and right checked first.
    fn compile(list: Vec<Grant>) -> Result<Compiled, AccessError> {
        let mut acl = Acl::new(Mode::DenyOverrides);
        for grant in &list {
            let (_, subject) = parse_subject(&grant.subject)?;
            check_rights(grant.rights.iter().map(String::as_str))?;
            acl = acl.entry(Entry::allow(
                Principal::from(subject),
                grant.rights.iter().cloned(),
            ));
        }
        acl.validate(rights::schema(), &Options::new())
            .map_err(|error| AccessError(format!("the grants are refused: {error}")))?;
        Ok(Compiled { list, acl })
    }
}

/// A subject's canonical text and its coqui form; `any` is anyone signed in.
fn parse_subject(text: &str) -> Result<(String, Subject), AccessError> {
    let subject = if text == "any" {
        Subject::AnySignedIn
    } else {
        text.parse::<Subject>().map_err(|_| {
            AccessError(format!(
                "`{text}` is not a subject: group:<name>, person:<id>, account:<name> or any"
            ))
        })?
    };
    let canonical = match subject {
        Subject::AnySignedIn => "any".to_owned(),
        ref named => named.to_string(),
    };
    Ok((canonical, subject))
}

/// Refuses no rights at all, or a name the schema lacks, naming it.
fn check_rights<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<(), AccessError> {
    let schema = rights::schema();
    let mut any = false;
    for name in names {
        if schema.rights([name]).is_err() {
            return Err(AccessError(format!("`{name}` is not a right or an alias")));
        }
        any = true;
    }
    if any {
        Ok(())
    } else {
        Err(AccessError("a grant names at least one right".to_owned()))
    }
}

/// Who an attempt names, through the provider that judged it.
fn signed_in<P: Authenticator + Directory>(
    provider: &P,
    attempt: Attempt,
) -> Result<Option<Who>, ProviderError> {
    let Verdict::Valid(lookup) = provider.authenticate(attempt)? else {
        return Ok(None);
    };
    Ok(provider.lookup(lookup)?.map(who))
}

fn who(person: Person) -> Who {
    Who {
        person: person.id,
        name: person.name,
        groups: person.groups,
    }
}

fn person(who: &Who) -> Person {
    Person {
        id: who.person.clone(),
        name: who.name.clone(),
        groups: who.groups.clone(),
        ..Person::default()
    }
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn provider_error(what: &str, error: &ProviderError) -> AccessError {
    AccessError(format!("{what}: {error}"))
}
