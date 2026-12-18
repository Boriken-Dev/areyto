//! People and rights: who a bearer key or a name and password is, and which of areyto's rights
//! they hold through catalog-wide grants.
//!
//! Keys and password accounts are coqui-access providers used as libraries; grants are
//! evaluated as one deny-overrides ACL. Nothing here shows a key, a password or a hash.

extern crate alloc;

use alloc::sync::Arc;
use core::fmt;
use std::path::Path;
use std::sync::{Mutex, PoisonError, RwLock};

use coqui_access::guatiao::library::ProviderError;
use coqui_access::{
    AccountPut, Accounts, Attempt, Authenticator, Directory, Person, Subject, Verdict,
};
use coqui_access_acl::{Acl, Context, Entry, Mode, Options, Principal};
use coqui_access_key::{KeyRecord, Keys};
use coqui_access_kit::file::{Codec, CodecError, FileTable, read_bounded, write_private};
use coqui_access_kit::{SourceError, Table};
use coqui_access_password::{AccountRecord, PasswordAccounts};
use serde::Serialize;
use serde::de::DeserializeSeed;
use serde_json::{Value, json};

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

/// Rights given to a subject across the whole catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// The grants file's bound, in bytes.
const MAX_GRANTS_BYTES: usize = 1024 * 1024;
const GRANTS_FILE: &str = "grants.json";
const KEYS_FILE: &str = "keys.json";
const PASSWORDS_FILE: &str = "passwords.json";

/// Bearer keys, password accounts and catalog-wide grants.
pub struct Access {
    keys: Keys,
    passwords: PasswordAccounts,
    grants: RwLock<Grants>,
    /// Held from the check that a name is free to the account's making, within this process.
    making: Mutex<()>,
    /// Where grants are written; `None` in memory.
    grants_file: Option<Box<Path>>,
}

/// The grants as given and as the ACL they compile to.
struct Grants {
    list: Vec<Grant>,
    acl: Acl,
}

impl fmt::Debug for Access {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Access")
            .field("stored", &self.grants_file.is_some())
            .field("grants", &self.read_grants().list.len())
            .finish_non_exhaustive()
    }
}

impl Access {
    /// Keys, password accounts and grants kept as private files in `dir` (created if missing).
    /// A fresh `dir` starts with one grant: `group:admin` → `full`.
    ///
    /// # Errors
    ///
    /// When `dir` cannot be made, or a file there cannot be read or holds what is not valid.
    pub fn open(dir: &Path) -> Result<Access, AccessError> {
        std::fs::create_dir_all(dir).map_err(|error| {
            AccessError(format!(
                "the access folder cannot be made: {}",
                error.kind()
            ))
        })?;
        let keys: Arc<dyn Table<KeyRecord>> =
            Arc::new(FileTable::new(dir.join(KEYS_FILE), "keys", Json));
        let keys = Keys::builder()
            .table(keys)
            .build()
            .map_err(|reason| table_error(KEYS_FILE, &reason))?;
        let passwords: Arc<dyn Table<AccountRecord>> =
            Arc::new(FileTable::new(dir.join(PASSWORDS_FILE), "accounts", Json));
        let passwords = PasswordAccounts::builder()
            .table(passwords)
            .build()
            .map_err(|reason| table_error(PASSWORDS_FILE, &reason))?;

        let grants_file = dir.join(GRANTS_FILE);
        let read = read_bounded(&grants_file, MAX_GRANTS_BYTES)
            .map_err(|reason| AccessError(format!("{GRANTS_FILE}: {reason}")))?;
        let grants = match read {
            Some(text) => parse_grants(&text)?,
            None => {
                let fresh = Grants::fresh();
                write_grants(&grants_file, &fresh.list)?;
                fresh
            }
        };
        Ok(Access {
            keys,
            passwords,
            grants: RwLock::new(grants),
            making: Mutex::new(()),
            grants_file: Some(grants_file.into_boxed_path()),
        })
    }

    /// The same, held in memory: nothing outlives the value.
    pub fn in_memory() -> Access {
        Access {
            keys: Keys::builder()
                .build()
                .expect("an empty memory table is valid"),
            passwords: PasswordAccounts::builder()
                .build()
                .expect("an empty memory table is valid"),
            grants: RwLock::new(Grants::fresh()),
            making: Mutex::new(()),
            grants_file: None,
        }
    }

    /// Makes a bearer key for a new account `name` in `groups`; answers the key, once.
    ///
    /// # Errors
    ///
    /// When `name` is taken by a key or a password account, or the key cannot be kept.
    pub fn add_key(&self, name: &str, groups: &[&str]) -> Result<String, AccessError> {
        let _making = self.making.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_free(name)?;
        let outcome = self
            .keys
            .put(AccountPut {
                name: name.to_owned(),
                groups: Some(owned(groups)),
                ..AccountPut::default()
            })
            .map_err(|error| provider_error("bearer keys", &error))?;
        outcome
            .secret
            .ok_or_else(|| AccessError("bearer keys: no key was made".to_owned()))
    }

    /// A password account `name` in `groups`.
    ///
    /// # Errors
    ///
    /// When `name` is taken, the password is empty or too long, or the account cannot be kept.
    pub fn add_password(
        &self,
        name: &str,
        password: &str,
        groups: &[&str],
    ) -> Result<(), AccessError> {
        let _making = self.making.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_free(name)?;
        self.passwords
            .put(AccountPut {
                name: name.to_owned(),
                secret: Some(password.to_owned()),
                groups: Some(owned(groups)),
                ..AccountPut::default()
            })
            .map(drop)
            .map_err(|error| provider_error("password accounts", &error))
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

    /// Who a name and password are: `Ok(None)` when refused.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read: "could not find out", never a refusal.
    pub fn by_password(&self, name: &str, password: &str) -> Result<Option<Who>, AccessError> {
        let attempt = Attempt {
            name: Some(name.to_owned()),
            secret: Some(password.to_owned()),
            ..Attempt::default()
        };
        signed_in(&self.passwords, attempt)
            .map_err(|error| provider_error("password accounts", &error))
    }

    /// Adds a catalog-wide grant, merged into the subject's grant if it has one.
    ///
    /// # Errors
    ///
    /// An unknown right or alias, or a bad subject, naming it; or grants that cannot be kept.
    pub fn grant(&self, subject: &str, rights: &[&str]) -> Result<(), AccessError> {
        let (subject, _) = parse_subject(subject)?;
        check_rights(rights.iter().copied())?;
        let mut grants = self.grants.write().unwrap_or_else(PoisonError::into_inner);
        let mut list = grants.list.clone();
        match list.iter_mut().find(|grant| grant.subject == subject) {
            Some(grant) => {
                for right in rights {
                    if !grant.rights.iter().any(|held| held == right) {
                        grant.rights.push((*right).to_owned());
                    }
                }
            }
            None => list.push(Grant {
                subject,
                rights: owned(rights),
            }),
        }
        let compiled = Grants::compile(list)?;
        if let Some(path) = &self.grants_file {
            write_grants(path, &compiled.list)?;
        }
        *grants = compiled;
        Ok(())
    }

    /// The grants, in the order their subjects were first granted.
    pub fn grants(&self) -> Vec<Grant> {
        self.read_grants().list.clone()
    }

    /// Every right `who` holds through the grants, aliases expanded, in `rights::ALL` order.
    pub fn rights(&self, who: &Who) -> Vec<String> {
        let schema = rights::schema();
        let person = person(who);
        let context = Context::new(schema).person(&person);
        // A check that cannot be made grants nothing.
        match self.read_grants().acl.check(&context, &schema.all()) {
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
        self.read_grants()
            .acl
            .check(&context, &wanted)
            .is_ok_and(|decision| decision.allowed)
    }

    fn read_grants(&self) -> std::sync::RwLockReadGuard<'_, Grants> {
        self.grants.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Refuses a name either provider holds, so `account:<name>` names one account.
    fn check_free(&self, name: &str) -> Result<(), AccessError> {
        let keys = self
            .keys
            .accounts()
            .map_err(|error| provider_error("bearer keys", &error))?;
        let passwords = self
            .passwords
            .accounts()
            .map_err(|error| provider_error("password accounts", &error))?;
        if keys
            .iter()
            .chain(&passwords)
            .any(|account| account.name == name)
        {
            return Err(AccessError(format!("the account name `{name}` is taken")));
        }
        Ok(())
    }
}

impl Grants {
    fn fresh() -> Grants {
        Grants::compile(vec![Grant {
            subject: "group:admin".to_owned(),
            rights: vec![rights::FULL.to_owned()],
        }])
        .expect("the first grant is valid")
    }

    /// The ACL of `list`, every subject and right already checked.
    fn compile(list: Vec<Grant>) -> Result<Grants, AccessError> {
        let mut acl = Acl::new(Mode::DenyOverrides);
        for grant in &list {
            let (_, subject) = parse_subject(&grant.subject)?;
            acl = acl.entry(Entry::allow(
                Principal::from(subject),
                grant.rights.iter().cloned(),
            ));
        }
        acl.validate(rights::schema(), &Options::new())
            .map_err(|error| AccessError(format!("the grants are refused: {error}")))?;
        Ok(Grants { list, acl })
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

fn parse_grants(text: &str) -> Result<Grants, AccessError> {
    let refused = || AccessError(format!("{GRANTS_FILE} is not a valid grants file"));
    let document: Value = serde_json::from_str(text).map_err(|_| refused())?;
    let entries = document
        .get("grants")
        .and_then(Value::as_array)
        .ok_or_else(refused)?;
    let mut list = Vec::with_capacity(entries.len());
    for entry in entries {
        let subject = entry
            .get("subject")
            .and_then(Value::as_str)
            .ok_or_else(refused)?;
        let names = entry
            .get("rights")
            .and_then(Value::as_array)
            .ok_or_else(refused)?
            .iter()
            .map(|name| name.as_str().ok_or_else(refused))
            .collect::<Result<Vec<_>, _>>()?;
        let (subject, _) = parse_subject(subject)?;
        check_rights(names.iter().copied())?;
        list.push(Grant {
            subject,
            rights: owned(&names),
        });
    }
    Grants::compile(list)
}

fn write_grants(path: &Path, list: &[Grant]) -> Result<(), AccessError> {
    let grants: Vec<Value> = list
        .iter()
        .map(|grant| json!({ "subject": grant.subject, "rights": grant.rights }))
        .collect();
    let mut text = serde_json::to_string_pretty(&json!({ "grants": grants }))
        .map_err(|_| AccessError(format!("{GRANTS_FILE} cannot be written")))?;
    text.push('\n');
    write_private(path, text.as_bytes())
        .map_err(|reason| AccessError(format!("{GRANTS_FILE}: {reason}")))
}

/// Who an attempt names, through the provider that judged it.
fn signed_in<P: Authenticator + Directory>(
    provider: &P,
    attempt: Attempt,
) -> Result<Option<Who>, ProviderError> {
    let Verdict::Valid(lookup) = provider.authenticate(attempt)? else {
        return Ok(None);
    };
    Ok(provider.lookup(lookup)?.map(|person| Who {
        person: person.id,
        name: person.name,
        groups: person.groups,
    }))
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

fn table_error(file: &str, reason: &SourceError) -> AccessError {
    AccessError(format!("{file}: {reason}"))
}

/// The JSON a key or password table is kept in. Its errors never quote the document.
struct Json;

impl Codec for Json {
    fn name(&self) -> &'static str {
        "JSON"
    }

    fn write<D: Serialize + ?Sized>(&self, document: &D) -> Result<String, CodecError> {
        serde_json::to_string_pretty(document).map_err(|_| CodecError::new())
    }

    fn read<'de, S: DeserializeSeed<'de>>(
        &self,
        text: &'de str,
        seed: S,
    ) -> Result<S::Value, CodecError> {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        let read = seed
            .deserialize(&mut deserializer)
            .map_err(|_| CodecError::new())?;
        deserializer.end().map_err(|_| CodecError::new())?;
        Ok(read)
    }
}
