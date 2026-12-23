//! Whether an entry is in view, for everyone: `shown` (every entry unless someone says otherwise), `hidden`,
//! `temporary`, or a word a later build knows ([`names::visibility`](areyto_api::names::visibility)). Only `shown`
//! is in view; an entry out of view takes everything in it or cut from it out of view too, at any depth, and showing
//! it again brings back what was not itself out of view. A person's own hiding ([`UserState::hidden`](crate::state::UserState::hidden)) does the
//! same in that person's view only. What a query answers leaves both out unless it asks for them ([`crate::query`]).
//!
//! It is tidiness, not access: an entry opened by its id answers as the rights allow, with its visibility. Nothing
//! here deletes or changes a file.

use areyto_api::guatiao::Timestamp;
use areyto_api::names::visibility as word;

pub use crate::model::Visibility;
use crate::store::Store;
use crate::{Error, Result};

/// The visibility `by` asks for at `at`: `word`, and for `temporary` an optional end.
///
/// # Errors
///
/// [`Error::Invalid`] for a word this build does not know, and for an end with any word but `temporary`.
pub fn asked(word: &str, until: Option<Timestamp>, by: &str, at: Timestamp) -> Result<Visibility> {
    if !word::ALL.contains(&word) {
        return Err(Error::Invalid(format!(
            "'{word}' is not a visibility: one of {}",
            word::ALL.join(", ")
        )));
    }
    if until.is_some() && word != word::TEMPORARY {
        return Err(Error::Invalid(format!(
            "an end is for a '{}' visibility, not '{word}'",
            word::TEMPORARY
        )));
    }
    Ok(Visibility {
        word: word.to_string(),
        by: Some(by.to_string()),
        at: Some(at),
        until,
    })
}

/// Sets `visibility` on each of `items` in one write, all or none: the store keeps it over every rescan, pairing and
/// change of the file, until it is set again.
///
/// # Errors
///
/// [`Error::NotFound`] naming the first of `items` the catalog has not got, nothing set; when the store fails, nothing
/// set either.
pub fn set(store: &mut dyn Store, items: &[String], visibility: &Visibility) -> Result<()> {
    store.set_visibility(items, visibility)
}

/// What [`sweep`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Swept {
    /// The temporary entries with nothing of their own a source holds, forgotten with all that was said of them.
    pub forgotten: Vec<String>,
    /// The temporary entries kept, hidden: those with a file of their own, and those other entries are in.
    pub hidden: Vec<String>,
}

/// Ends every `temporary` visibility whose end is at `now` or before. An entry with no source entry of its own (a part,
/// whose bytes are its whole's, or one a person or a provider made) is forgotten, unless entries other than its
/// parts are in it; any other is kept, `hidden`, by whoever made it temporary. Run by the node holding the leader
/// lease.
///
/// # Errors
///
/// When the store fails.
pub fn sweep(store: &mut dyn Store, now: Timestamp) -> Result<Swept> {
    let mut swept = Swept::default();
    for item in store.temporary_ended(now)? {
        let was = item.visibility.clone();
        let own_file = item.part_of.is_none() && item.source.is_some();
        let holds_others = store.members(&item.id)?.iter().any(|m| m.part_of.is_none());
        if own_file || holds_others {
            let hidden = Visibility {
                word: word::HIDDEN.to_string(),
                at: Some(now),
                until: None,
                ..was
            };
            store.set_visibility(core::slice::from_ref(&item.id), &hidden)?;
            swept.hidden.push(item.id);
        } else {
            store.remove_item(&item.id)?;
            swept.forgotten.push(item.id);
        }
    }
    Ok(swept)
}

/// Now, to the second, as a visibility is stamped.
///
/// # Errors
///
/// [`Error::Value`] for a clock past what a timestamp holds.
pub fn now() -> Result<Timestamp> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    Timestamp::from_unix(seconds, 0).map_err(|e| Error::Value(format!("the clock: {e:?}")))
}
