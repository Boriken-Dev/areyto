//! What an administrator changes: an account kept here, and the grants.

use coqui_access::{AccountPut, Accounts as _, PutIntent};
use coqui_access_kit::table::Table as _;

use super::{
    Access, AccessError, Compiled, Grant, Who, allowed, check_rights, held, kinds, owned,
    parse_subject, provider_error, rights,
};

/// What each right of [`rights::ALL`] allows, in the same order.
pub const ABOUT: [&str; 15] = [
    "See that an item is there, in lists and searches",
    "Open an item's page and its details",
    "See an item marked sensitive",
    "Play an item on a device of one's own",
    "Play an item on a cast receiver",
    "Stream an item's bytes",
    "Hand a play session to someone else",
    "Replay a capture onto a network",
    "Convert an item and save the result",
    "Download an item's original file",
    "Change an item's details",
    "Change an item's labels and how sensitive it is",
    "Copy items to another node",
    "Change people, rights and the server's settings",
    "Work for this server as a node",
];

/// What to change of an account; what is not said stays.
#[derive(Debug, Default)]
pub struct Change<'a> {
    /// The groups it is in from now.
    pub groups: Option<&'a [String]>,
    /// Whether it is refused.
    pub disabled: Option<bool>,
    /// Its new password; a password account's alone.
    pub password: Option<&'a str>,
}

impl Access {
    /// The kind ([`kinds::KEY`] or [`kinds::PASSWORD`]) and id of the account `name` kept here; `None` when there is
    /// none.
    ///
    /// # Errors
    ///
    /// When the accounts cannot be read.
    pub fn account_kept(&self, name: &str) -> Result<Option<(&'static str, String)>, AccessError> {
        if let Some(id) = held(&self.key_table, name, "bearer keys")? {
            return Ok(Some((kinds::KEY, id)));
        }
        Ok(held(&self.password_table, name, "password accounts")?.map(|id| (kinds::PASSWORD, id)))
    }

    /// Changes the account `name`; whether there was one. A new password ends its sign-ins.
    ///
    /// # Errors
    ///
    /// A password for an account that signs in with a key, one its provider refuses, or records that cannot be kept.
    pub fn change(&self, name: &str, change: &Change<'_>) -> Result<bool, AccessError> {
        let Some((kind, _)) = self.account_kept(name)? else {
            return Ok(false);
        };
        if change.password.is_some() && kind == kinds::KEY {
            return Err(AccessError(
                "this account signs in with a key: make it a new one instead".to_owned(),
            ));
        }
        // A key's put that says nothing but the name makes it another key.
        if change.groups.is_none() && change.disabled.is_none() && change.password.is_none() {
            return Ok(true);
        }
        let put = AccountPut {
            name: name.to_owned(),
            secret: change.password.map(str::to_owned),
            groups: change.groups.map(<[String]>::to_vec),
            disabled: change.disabled,
            intent: Some(PutIntent::Change),
            ..AccountPut::default()
        };
        if kind == kinds::KEY {
            self.keys
                .put(put)
                .map_err(|e| provider_error("bearer keys", &e))?;
        } else {
            self.passwords
                .put(put)
                .map_err(|e| provider_error("password accounts", &e))?;
        }
        if change.password.is_some() {
            self.end_sign_ins(name)?;
        }
        Ok(true)
    }

    /// Makes `rights` the grant of `subject`, in place of what it had; none takes its grant away.
    ///
    /// # Errors
    ///
    /// As [`Access::grant`].
    pub fn set_grant(&self, subject: &str, rights: &[&str]) -> Result<(), AccessError> {
        let (subject, _) = parse_subject(subject)?;
        if self.grants_configured() {
            return Err(AccessError(
                "the grants are set by `[access] grants` in areyto.cfg; change them there"
                    .to_owned(),
            ));
        }
        let failed = |e| AccessError(format!("grants: {e}"));
        if rights.is_empty() {
            return self.grant_table.remove(&subject).map(drop).map_err(failed);
        }
        check_rights(rights.iter().copied())?;
        self.grant_table
            .put(Grant {
                subject,
                rights: owned(rights),
            })
            .map_err(failed)
    }

    /// Whether `who` would hold `right` once `subject`'s grant is `rights`, none for no grant.
    ///
    /// # Errors
    ///
    /// A bad subject or right, or grants that cannot be read.
    pub fn allows_with(
        &self,
        who: &Who,
        right: &str,
        subject: &str,
        rights: &[&str],
    ) -> Result<bool, AccessError> {
        let (subject, _) = parse_subject(subject)?;
        let mut list = self.compiled()?.list.clone();
        list.retain(|grant| grant.subject != subject);
        if !rights.is_empty() {
            list.push(Grant {
                subject,
                rights: owned(rights),
            });
        }
        Ok(allowed(&Compiled::compile(list)?, who, right))
    }

    /// Every right, with what it allows.
    pub fn rights_said() -> impl Iterator<Item = (&'static str, &'static str)> {
        rights::ALL.into_iter().zip(ABOUT)
    }
}
