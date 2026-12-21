//! People and rights: who a bearer key or a name and password is, and which of areyto's rights
//! they hold through catalog-wide grants.
//!
//! Keys, password accounts and pinned certificates are coqui-access providers used as libraries, their records kept in
//! the catalog (one kind each, [`kinds`]); an LDAP directory's accounts are the directory's
//! ([`Access::with_directory`]). An account is one name, whichever holds it: a directory account whose name a key or a
//! password account here has is refused. Grants come from `[access] grants` in areyto.cfg, else
//! from the catalog, and are evaluated as one deny-overrides ACL. Every process on a catalog sees
//! the others' changes. Nothing here shows a key, a password or a hash.

extern crate alloc;

use alloc::sync::Arc;
use core::cell::RefCell;
use core::fmt;
use core::marker::PhantomData;
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_core::store::{AccessChange, AccessRecords};
use areyto_core::{DbStore, Settings};
use coqui_access::guatiao::Status;
use coqui_access::guatiao::library::ProviderError;
use coqui_access::{
    AccountPut, Accounts, Attempt, Authenticator, Directory, Lookup, Person, Subject, Verdict,
};
use coqui_access_acl::{Acl, Context, Entry, Mode, Options, Principal};
use coqui_access_key::{KeyRecord, Keys};
use coqui_access_kit::table::{Keyed, Revision, Snapshot, SourceError, Table, Update, UpdateOne};
use coqui_access_ldap::LdapAccounts;
use coqui_access_password::{AccountRecord, PasswordAccounts};

mod certificates;

pub use certificates::{Judged, PinError, Pinned, WAITS};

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

/// The kinds of record kept in the catalog's people's records
/// ([`DbStore::access_records`](areyto_core::DbStore::access_records)).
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
}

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

/// Why people or grants could not be read or changed. Never holds a key, a password or a hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessError(pub String);

impl fmt::Display for AccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl core::error::Error for AccessError {}

/// The catalog connection the tables and grants share: [`Access`] is used from many threads.
type Shared = Arc<Mutex<DbStore>>;

/// Bearer keys, password accounts, a directory's accounts, pinned certificates and catalog-wide grants.
pub struct Access {
    keys: Keys,
    passwords: PasswordAccounts,
    key_table: Arc<CatalogTable<KeyRecord>>,
    password_table: Arc<CatalogTable<AccountRecord>>,
    certificates: certificates::Certificates,
    directory: Option<LdapAccounts>,
    grants: Grants,
}

/// Where the grants come from.
enum Grants {
    /// `[access] grants`, compiled once.
    Configured(Arc<Compiled>),
    /// The catalog's, compiled again when their revision moves.
    Catalog {
        store: Shared,
        compiled: RwLock<Option<(u64, Arc<Compiled>)>>,
    },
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

/// What this thread is doing to an account through a provider's `put`, which makes the account when it is missing
/// and replaces it when it is there: the table holds the put to the intent inside its transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Intent {
    /// A new account: refused when any kind holds the name.
    Make,
    /// Another secret for an account there is: refused when this kind does not hold the name.
    Rotate,
}

thread_local! {
    /// The account this thread is changing, the intent, and whether a table refused it.
    static CHANGING: RefCell<Option<(String, Intent, bool)>> = const { RefCell::new(None) };
}

impl Access {
    /// Keys, password accounts and grants in the catalog `store` is connected to, through that connection alone.
    /// `configured` is `[access] grants` from areyto.cfg: when given, the grants are those and cannot be changed
    /// here; else they are the catalog's, which start, once per catalog, with `group:admin` → `full`.
    ///
    /// # Errors
    ///
    /// When the records cannot be read or hold what is not valid, or `configured` names an unknown right or subject.
    pub fn open(store: DbStore, configured: Option<&[Grant]>) -> Result<Access, AccessError> {
        let store: Shared = Arc::new(Mutex::new(store));
        let key_table = Arc::new(CatalogTable::new(&store, kinds::KEY, &[kinds::PASSWORD]));
        let keys_table: Arc<dyn Table<KeyRecord>> = Arc::clone(&key_table) as _;
        let keys = Keys::builder()
            .table(keys_table)
            .build()
            .map_err(|reason| AccessError(format!("bearer keys: {reason}")))?;
        let password_table = Arc::new(CatalogTable::new(&store, kinds::PASSWORD, &[kinds::KEY]));
        let passwords_table: Arc<dyn Table<AccountRecord>> = Arc::clone(&password_table) as _;
        let passwords = PasswordAccounts::builder()
            .table(passwords_table)
            .build()
            .map_err(|reason| AccessError(format!("password accounts: {reason}")))?;
        let certificates = certificates::Certificates::open(&store)?;
        let grants = match configured {
            Some(list) => Grants::Configured(Arc::new(Compiled::compile(list.to_vec())?)),
            None => {
                seed_grants(&store)?;
                Grants::Catalog {
                    store,
                    compiled: RwLock::new(None),
                }
            }
        };
        Ok(Access {
            keys,
            passwords,
            key_table,
            password_table,
            certificates,
            directory: None,
            grants,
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
        let outcome = making(name, || {
            self.keys.put(AccountPut {
                name: name.to_owned(),
                groups: Some(owned(groups)),
                ..AccountPut::default()
            })
        })?
        .map_err(|error| provider_error("bearer keys", &error))?;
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
        making(name, || {
            self.passwords.put(AccountPut {
                name: name.to_owned(),
                secret: Some(password.to_owned()),
                groups: Some(owned(groups)),
                ..AccountPut::default()
            })
        })?
        .map(drop)
        .map_err(|error| provider_error("password accounts", &error))
    }

    /// Removes the account `name`, a key's or a password account's, and the certificates pinned to it; whether there
    /// was one. Every process on the catalog refuses it from its next sign-in.
    ///
    /// # Errors
    ///
    /// When the records cannot be changed.
    pub fn remove(&self, name: &str) -> Result<bool, AccessError> {
        let key = self
            .key_table
            .remove(name)
            .map_err(|reason| AccessError(format!("bearer keys: {reason}")))?;
        let password = self
            .password_table
            .remove(name)
            .map_err(|reason| AccessError(format!("password accounts: {reason}")))?;
        if key || password {
            self.certificates.forget(name)?;
        }
        Ok(key || password)
    }

    /// Removes the bearer key of the account `name`, and with it the account and its pinned certificates; whether it
    /// had one. A password account of that name is left alone. Every process on the catalog refuses the key from its
    /// next sign-in.
    ///
    /// # Errors
    ///
    /// When the keys cannot be changed.
    pub fn remove_key(&self, name: &str) -> Result<bool, AccessError> {
        match self.keys.remove(name.to_owned()) {
            Ok(()) => {
                self.certificates.forget(name)?;
                Ok(true)
            }
            Err(error) if error.status == Status::GUATIAO_ERR_NOT_FOUND => Ok(false),
            Err(error) => Err(provider_error("bearer keys", &error)),
        }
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
        let (outcome, missing) = changing(name, Intent::Rotate, || {
            self.keys.put(AccountPut {
                name: name.to_owned(),
                ..AccountPut::default()
            })
        });
        if missing {
            return Ok(None);
        }
        let outcome = outcome.map_err(|error| provider_error("bearer keys", &error))?;
        outcome
            .secret
            .map(Some)
            .ok_or_else(|| AccessError("bearer keys: no key was made".to_owned()))
    }

    /// Who a bearer key is: `Ok(None)` for a key no provider knows or one refused (disabled,
    /// expired).
    ///
    /// # Errors
    ///
    /// When the keys cannot be read: "could not find out", never a refusal.
    pub fn by_key(&self, key: &str) -> Result<Option<Who>, AccessError> {
        let attempt = Attempt {
            secret: Some(key.to_owned()),
            ..Attempt::default()
        };
        signed_in(&self.keys, attempt).map_err(|error| provider_error("bearer keys", &error))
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
        let own = |error| provider_error("password accounts", &error);
        match self.passwords.authenticate(attempt()).map_err(own)? {
            Verdict::Valid(lookup) => Ok(self.passwords.lookup(lookup).map_err(own)?.map(who)),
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

    /// Whether a key or a password account in the catalog has `name`, disabled ones included.
    fn held_here(&self, name: &str) -> Result<bool, AccessError> {
        let unread = |e| AccessError(format!("the accounts: {e}"));
        Ok(self.password_table.get(name).map_err(unread)?.is_some()
            || self.key_table.get(name).map_err(unread)?.is_some())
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
    fn own(&self, by: &str, value: &str) -> Result<Option<Who>, AccessError> {
        let lookup = || Lookup {
            by: by.to_owned(),
            value: value.to_owned(),
            ..Lookup::default()
        };
        if let Some(person) = self
            .passwords
            .lookup(lookup())
            .map_err(|error| provider_error("password accounts", &error))?
        {
            return Ok(Some(who(person)));
        }
        self.keys
            .lookup(lookup())
            .map(|found| found.map(who))
            .map_err(|error| provider_error("bearer keys", &error))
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
    /// When the accounts cannot be read.
    pub fn by_name(&self, name: &str) -> Result<Option<Who>, AccessError> {
        match self.own("name", name)? {
            Some(who) => Ok(Some(who)),
            None => self.only_theirs(self.theirs("name", name)?),
        }
    }

    /// Who the account with id `person` is now, a password or key account here or one of the directory's: `Ok(None)`
    /// once it is removed or disabled. A sign-in is judged as its account stands at each request, its groups included.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read: "could not find out", never a refusal.
    pub fn by_person(&self, person: &str) -> Result<Option<Who>, AccessError> {
        if let Some(who) = self.own("id", person)? {
            return Ok(Some(who));
        }
        // A directory's id is a distinguished name, which no id made here is.
        if !person.contains('=') {
            return Ok(None);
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
        let Grants::Catalog { store, .. } = &self.grants else {
            return Err(AccessError(
                "the grants are set by `[access] grants` in areyto.cfg; change them there"
                    .to_owned(),
            ));
        };
        lock(store).update_access(&[kinds::GRANT], |read| {
            let mut list = decode_grants(&read[0])?;
            let merged = match list.iter_mut().find(|grant| grant.subject == subject) {
                Some(grant) => {
                    for right in rights {
                        if !grant.rights.iter().any(|held| held == right) {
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
            Compiled::compile(list)?;
            Ok((vec![put_grant(&merged)?], ()))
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
        let schema = rights::schema();
        let Ok(wanted) = schema.rights([right]) else {
            return false;
        };
        if wanted.is_empty() {
            return false;
        }
        let person = person(who);
        let context = Context::new(schema).person(&person);
        self.compiled().is_ok_and(|compiled| {
            compiled
                .acl
                .check(&context, &wanted)
                .is_ok_and(|decision| decision.allowed)
        })
    }

    /// The current grants: the catalog's are read again only when their revision moved.
    fn compiled(&self) -> Result<Arc<Compiled>, AccessError> {
        let (store, compiled) = match &self.grants {
            Grants::Configured(compiled) => return Ok(Arc::clone(compiled)),
            Grants::Catalog { store, compiled } => (store, compiled),
        };
        let store = lock(store);
        let revision = store
            .access_revision(kinds::GRANT)
            .map_err(|e| AccessError(format!("grants: {e}")))?;
        if let Some((at, kept)) = &*compiled.read().unwrap_or_else(PoisonError::into_inner)
            && *at == revision
        {
            return Ok(Arc::clone(kept));
        }
        let read = store
            .access_records(kinds::GRANT)
            .map_err(|e| AccessError(format!("grants: {e}")))?;
        drop(store);
        let fresh = Arc::new(Compiled::compile(decode_grants(&read)?)?);
        *compiled.write().unwrap_or_else(PoisonError::into_inner) =
            Some((read.revision, Arc::clone(&fresh)));
        Ok(fresh)
    }
}

/// Runs `make` as the making of account `name`: a table that finds `name` taken, by any account of any kind,
/// refuses it in the same transaction that would write it.
fn making<R>(name: &str, make: impl FnOnce() -> R) -> Result<R, AccessError> {
    let (made, taken) = changing(name, Intent::Make, make);
    if taken {
        return Err(AccessError(format!("the account name `{name}` is taken")));
    }
    Ok(made)
}

/// Runs `put` as `intent` on account `name`; whether a table refused it for that intent, in the transaction that
/// would have written it.
fn changing<R>(name: &str, intent: Intent, put: impl FnOnce() -> R) -> (R, bool) {
    CHANGING.with(|changing| *changing.borrow_mut() = Some((name.to_owned(), intent, false)));
    let done = put();
    let refused = CHANGING
        .with(|changing| changing.borrow_mut().take())
        .is_some_and(|(_, _, refused)| refused);
    (done, refused)
}

/// The first grant of a catalog, `group:admin` → `full`, written only while its grants were never written: of
/// processes opening a fresh catalog at once, one writes it.
fn seed_grants(store: &Shared) -> Result<(), AccessError> {
    let first = Grant {
        subject: "group:admin".to_owned(),
        rights: vec![rights::FULL.to_owned()],
    };
    lock(store).update_access(&[kinds::GRANT], |read| {
        let changes = if read[0].revision == 0 {
            vec![put_grant(&first)?]
        } else {
            Vec::new()
        };
        Ok((changes, ()))
    })
}

fn put_grant(grant: &Grant) -> Result<AccessChange, AccessError> {
    Ok(AccessChange::Put {
        kind: kinds::GRANT.to_owned(),
        key: grant.subject.clone(),
        record: grant
            .to_value()
            .map_err(|_| AccessError("a grant cannot be kept".to_owned()))?,
    })
}

fn decode_grants(read: &AccessRecords) -> Result<Vec<Grant>, AccessError> {
    read.records
        .iter()
        .map(|kept| {
            Grant::from_value(&kept.record)
                .map_err(|_| AccessError(format!("the grant of `{}` is not valid", kept.key)))
        })
        .collect()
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

fn lock(store: &Shared) -> MutexGuard<'_, DbStore> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A coqui-access table over one kind of the catalog's people's records, each a Guatiao value. Asking for changes
/// reads the kind's revision alone; every change is one write transaction that reads the records it decides from
/// under the catalog's lock, so it is atomic across every process on the catalog.
struct CatalogTable<T> {
    store: Shared,
    kind: &'static str,
    /// Kinds whose keys this kind's must not take: a name is one account across keys and passwords.
    others: &'static [&'static str],
    _records: PhantomData<fn() -> T>,
}

/// Why a table's change stopped: the catalog, or the table's own refusal.
enum Stopped {
    Store(areyto_core::Error),
    Refused(SourceError),
}

impl From<areyto_core::Error> for Stopped {
    fn from(e: areyto_core::Error) -> Stopped {
        Stopped::Store(e)
    }
}

impl From<SourceError> for Stopped {
    fn from(e: SourceError) -> Stopped {
        Stopped::Refused(e)
    }
}

impl From<Stopped> for SourceError {
    fn from(stopped: Stopped) -> SourceError {
        match stopped {
            Stopped::Store(e) => unavailable(&e),
            Stopped::Refused(e) => e,
        }
    }
}

fn unavailable(e: &areyto_core::Error) -> SourceError {
    SourceError::unavailable(format!("the catalog: {e}"))
}

impl<T: Keyed + ToValue + FromValue> CatalogTable<T> {
    fn new(store: &Shared, kind: &'static str, others: &'static [&'static str]) -> Self {
        Self {
            store: Arc::clone(store),
            kind,
            others,
            _records: PhantomData,
        }
    }

    fn kinds(&self) -> Vec<&'static str> {
        let mut kinds = vec![self.kind];
        kinds.extend_from_slice(self.others);
        kinds
    }

    fn records(read: &AccessRecords) -> Result<Vec<T>, SourceError> {
        read.records
            .iter()
            .map(|kept| {
                T::from_value(&kept.record)
                    .map_err(|_| SourceError::invalid("a record in the catalog is invalid"))
            })
            .collect()
    }

    /// The put of `record`, refused when its key is another kind's, when this thread is making that account and it
    /// is there already, or when this thread is rotating that account's secret and this kind does not hold it.
    fn put(&self, read: &[AccessRecords], record: &T) -> Result<AccessChange, SourceError> {
        let key = record.key().into_owned();
        let held = |kinds: &[AccessRecords]| {
            kinds
                .iter()
                .any(|kind| kind.records.iter().any(|kept| kept.key == key))
        };
        let intent = CHANGING.with(|changing| {
            changing
                .borrow()
                .as_ref()
                .filter(|(name, _, _)| *name == key)
                .map(|(_, intent, _)| *intent)
        });
        let refusal = match intent {
            Some(Intent::Rotate) if !held(&read[..1]) => {
                Some(format!("there is no account `{key}` here"))
            }
            Some(Intent::Make) if held(&read[..1]) => {
                Some(format!("the account name `{key}` is taken"))
            }
            _ if held(&read[1..]) => Some(format!("the account name `{key}` is taken")),
            _ => None,
        };
        if let Some(refusal) = refusal {
            if intent.is_some() {
                CHANGING.with(|changing| {
                    if let Some((_, _, refused)) = changing.borrow_mut().as_mut() {
                        *refused = true;
                    }
                });
            }
            return Err(SourceError::invalid(refusal));
        }
        Ok(AccessChange::Put {
            kind: self.kind.to_owned(),
            key,
            record: record
                .to_value()
                .map_err(|_| SourceError::invalid("a record cannot be kept"))?,
        })
    }

    fn remove_change(&self, key: String) -> AccessChange {
        AccessChange::Remove {
            kind: self.kind.to_owned(),
            key,
        }
    }

    fn change<R>(
        &self,
        kinds: &[&str],
        decide: impl FnOnce(&[AccessRecords]) -> Result<(Vec<AccessChange>, R), Stopped>,
    ) -> Result<R, SourceError> {
        lock(&self.store)
            .update_access(kinds, decide)
            .map_err(SourceError::from)
    }
}

impl<T> Table<T> for CatalogTable<T>
where
    T: Keyed + Clone + Send + ToValue + FromValue,
{
    fn load(&self) -> Result<Snapshot<T>, SourceError> {
        let read = lock(&self.store)
            .access_records(self.kind)
            .map_err(|e| unavailable(&e))?;
        Ok(Snapshot::new(
            Revision::new(read.revision),
            Self::records(&read)?,
        ))
    }

    fn changes_since(&self, since: Revision) -> Result<Option<Snapshot<T>>, SourceError> {
        let store = lock(&self.store);
        if store
            .access_revision(self.kind)
            .map_err(|e| unavailable(&e))?
            == since.get()
        {
            return Ok(None);
        }
        let read = store
            .access_records(self.kind)
            .map_err(|e| unavailable(&e))?;
        Ok(Some(Snapshot::new(
            Revision::new(read.revision),
            Self::records(&read)?,
        )))
    }

    fn put(&self, record: T) -> Result<(), SourceError> {
        let mut record = Some(record);
        self.update(&mut |_| Ok(record.take()))
    }

    fn update(&self, make: &mut Update<'_, T>) -> Result<(), SourceError> {
        self.change(&self.kinds(), |read| {
            let own = Self::records(&read[0])?;
            let Some(record) = make(&own)? else {
                return Ok((Vec::new(), ()));
            };
            Ok((vec![self.put(read, &record)?], ()))
        })
    }

    fn get(&self, key: &str) -> Result<Option<T>, SourceError> {
        lock(&self.store)
            .access_record(self.kind, key)
            .map_err(|e| unavailable(&e))?
            .map(|value| {
                T::from_value(&value)
                    .map_err(|_| SourceError::invalid("a record in the catalog is invalid"))
            })
            .transpose()
    }

    fn update_one(&self, key: &str, make: &mut UpdateOne<'_, T>) -> Result<(), SourceError> {
        self.change(&self.kinds(), |read| {
            let own = Self::records(&read[0])?;
            let current = own.iter().find(|record| record.key() == key);
            let Some(record) = make(current)? else {
                return Ok((Vec::new(), ()));
            };
            Ok((vec![self.put(read, &record)?], ()))
        })
    }

    fn remove(&self, key: &str) -> Result<bool, SourceError> {
        self.change(&[self.kind], |read| {
            let there = read[0].records.iter().any(|kept| kept.key == key);
            let changes = if there {
                vec![self.remove_change(key.to_owned())]
            } else {
                Vec::new()
            };
            Ok((changes, there))
        })
    }

    fn remove_where(&self, condition: &mut dyn FnMut(&T) -> bool) -> Result<usize, SourceError> {
        self.change(&[self.kind], |read| {
            let changes: Vec<AccessChange> = Self::records(&read[0])?
                .into_iter()
                .filter(|record| condition(record))
                .map(|record| self.remove_change(record.key().into_owned()))
                .collect();
            let removed = changes.len();
            Ok((changes, removed))
        })
    }
}
