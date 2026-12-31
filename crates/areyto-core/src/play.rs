//! The play broker: which play targets can take an item, for this person under this profile, and
//! opening one with an audit line.
//!
//! A target is offered when its `accepts` covers the item, the person holds its right on the item,
//! the person's play profile allows every need it has (and names it when it is privileged), and its
//! `fit` describes the formats the destination plays.

use alloc::sync::Arc;

use areyto_api::guatiao::library::Object;
use areyto_api::guatiao::{FromValue, Schema, Timestamp, ToValue};
use areyto_api::kinds::enricher::Applies;
use areyto_api::kinds::play_target::{
    Destination, Fit, Input, PlayRequest, RemotePlayback, Resume, TargetInfo,
};
use areyto_api::kinds::source::Entry;
use areyto_api::{
    ByteSink, ByteStream, PlayEvents, PlaySession, PlayTarget, formats, names, needs,
};

use crate::library::Library;
use crate::registry::{Providers, Registered};
use crate::store::Store;
use crate::visibility::now;
use crate::{Error, Item, Result};

/// What a person lets targets do: the needs they accept and the privileged targets they named.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PlayProfile {
    /// Its name.
    pub name: String,
    /// The needs ([`needs`]) a target may have. The default leaves out `net.raw` and `sends_content`.
    #[map(default = PlayProfile::default_needs())]
    pub needs: Vec<String>,
    /// The privileged targets, by id, this person allows.
    #[map(default)]
    pub privileged: Vec<String>,
    /// The targets, by id, this person hides.
    #[map(default)]
    pub hidden: Vec<String>,
}

impl PlayProfile {
    /// The needs the default profile accepts: drawing, sound, connecting, listening, writing files and
    /// starting processes on this node.
    pub fn default_needs() -> Vec<String> {
        [
            needs::DISPLAY,
            needs::AUDIO,
            needs::NET_CONNECT,
            needs::NET_LISTEN,
            needs::FS_WRITE,
            needs::PROCESS_SPAWN,
        ]
        .map(String::from)
        .to_vec()
    }

    /// Whether the profile lets `info` be offered: no hidden target, every need accepted, and a
    /// privileged target named.
    pub fn allows(&self, info: &TargetInfo) -> bool {
        !self.hidden.contains(&info.id)
            && info.needs.iter().all(|n| self.needs.contains(n))
            && (!info.privileged || self.privileged.contains(&info.id))
    }
}

impl Default for PlayProfile {
    fn default() -> PlayProfile {
        PlayProfile {
            name: "default".to_string(),
            needs: PlayProfile::default_needs(),
            privileged: Vec::new(),
            hidden: Vec::new(),
        }
    }
}

/// A target that can take an item, at one destination.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Offer {
    /// The target's id.
    pub target: String,
    /// What to show.
    pub title: String,
    /// [`names::mode`].
    pub mode: String,
    /// Where it plays; the implicit destination has an empty id.
    pub destination: Destination,
    /// What `fit` answered.
    pub fit: Fit,
    /// What the target does to the world, shown before a first use.
    #[map(default)]
    pub needs: Vec<String>,
    /// How it will play, or why no choice is taken.
    pub notice: Option<String>,
}

/// One opening of a target whose mode is not `render`: who sent what where, when.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct AuditLine {
    /// When.
    pub at: Timestamp,
    /// The person (`person:<id>`).
    pub person: String,
    /// The item.
    pub item: String,
    /// The target's id.
    pub target: String,
    /// Its mode.
    pub mode: String,
    /// The destination's id.
    pub destination: String,
}

/// Whether `accepts` covers `item` by its content type, kind, shape and format. A part is covered
/// as its whole would be: a target plays the part's slice.
pub fn accepts(accepts: &[Applies], item: &Item) -> bool {
    let names = |list: &[String], value: &str| list.is_empty() || list.iter().any(|v| v == value);
    let format = item.format.as_deref().unwrap_or("");
    accepts.is_empty()
        || accepts.iter().any(|a| {
            names(&a.content_types, &item.content_type)
                && names(&a.item_kinds, &item.item_kind)
                && names(&a.structures, &item.shape.structure)
                && names(&a.temporalities, &item.shape.temporality)
                && (a.formats.is_empty() || a.formats.iter().any(|f| formats::matches(f, format)))
        })
}

fn gate(
    target: &Registered<dyn PlayTarget, TargetInfo>,
    item: &Item,
    rights: &[String],
    profile: &PlayProfile,
) -> bool {
    accepts(&target.info.accepts, item)
        && rights.contains(&target.info.right)
        && profile.allows(&target.info)
}

/// `item` as a target's `fit` sees it: [`crate::records::item_record`] in the default library's order, as an
/// enricher's job sees it.
fn seen(store: &dyn Store, providers: &Providers, item: &Item) -> Result<areyto_api::guatiao::Map> {
    crate::records::item_record(store, providers, &Library::default(), item)?
        .to_map()
        .map_err(|e| Error::Value(e.to_string()))
}

/// The targets that can take `item` for a person holding `rights` on it, under `profile`, one offer
/// per destination it fits, and one per device a `cast` target knows that cannot take it, its `fit`
/// saying why. Each target's `fit` sees the item with its type's facts and merged record
/// ([`crate::records::item_record`], the default library's order). A target that fails to answer is
/// left out.
///
/// # Errors
///
/// When the store fails, or the item's record cannot be read or written as a map.
pub fn offers(
    store: &dyn Store,
    providers: &Providers,
    item: &Item,
    rights: &[String],
    profile: &PlayProfile,
) -> Result<Vec<Offer>> {
    let record = seen(store, providers, item)?;
    let mut offers = Vec::new();
    for target in providers
        .targets
        .iter()
        .filter(|t| gate(t, item, rights, profile))
    {
        let Ok(mut destinations) = target.provider.destinations() else {
            continue;
        };
        if destinations.is_empty() {
            destinations.push(Destination::default());
        }
        for destination in destinations {
            let Ok(fit) = target.provider.fit(&record, &destination.id) else {
                continue;
            };
            if fit.ask.is_none() && target.info.mode != names::mode::CAST {
                continue;
            }
            offers.push(Offer {
                target: target.info.id.clone(),
                title: target.info.title.clone(),
                mode: target.info.mode.clone(),
                destination,
                fit,
                needs: target.info.needs.clone(),
                notice: None,
            });
        }
    }
    Ok(offers)
}

/// What to open: a target at a destination, for a person.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Opening {
    /// The person (`person:<id>`).
    pub person: String,
    /// What they hold on the item.
    pub rights: Vec<String>,
    /// Their play profile.
    pub profile: PlayProfile,
    /// The target's id.
    pub target: String,
    /// The destination's id; empty for the implicit one.
    pub destination: String,
    /// Where the bytes are, ticketed for this item and person.
    pub input: Input,
    /// The format of the selected input.
    pub format: String,
    /// Receiver playback details.
    pub remote: Option<RemotePlayback>,
    /// Where to start.
    pub start: Option<Resume>,
    /// The target's options.
    pub options: areyto_api::guatiao::Map,
}

/// Checks the right and profile for an opening and asks the destination what it takes.
///
/// # Errors
///
/// When the target, destination or item cannot be used.
pub fn fit(
    store: &dyn Store,
    providers: &Providers,
    item: &Item,
    opening: &Opening,
) -> Result<Fit> {
    let target = providers
        .target(&opening.target)
        .ok_or_else(|| Error::NotFound(format!("play target '{}'", opening.target)))?;
    if !gate(target, item, &opening.rights, &opening.profile) {
        return Err(Error::Invalid(format!(
            "'{}' is not offered for '{}' to {}",
            target.info.id, item.id, opening.person
        )));
    }
    target
        .provider
        .fit(&seen(store, providers, item)?, &opening.destination)
        .map_err(|e| Error::Provider(e.to_string()))
}

/// Opens the selected input and audits openings whose mode is not `render`.
///
/// # Errors
///
/// When the gate refuses the opening, the store fails, or the provider refuses the request.
pub fn open(
    store: &mut dyn Store,
    providers: &Providers,
    item: &Item,
    opening: Opening,
    events: Object<dyn PlayEvents>,
) -> Result<Object<dyn PlaySession>> {
    prepare_open(store, providers, item, opening)?.open(events)
}

/// An audited opening. The caller can release its catalog lock before invoking the provider.
pub struct Prepared {
    provider: Arc<dyn PlayTarget>,
    request: PlayRequest,
}

impl core::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Prepared").finish_non_exhaustive()
    }
}

impl Prepared {
    /// Calls the target with the selected input.
    ///
    /// # Errors
    ///
    /// When the provider refuses the request.
    pub fn open(self, events: Object<dyn PlayEvents>) -> Result<Object<dyn PlaySession>> {
        self.provider
            .open(self.request, events)
            .map_err(|e| Error::Provider(e.to_string()))
    }
}

/// Checks and audits an opening before the target is asked to load its input.
///
/// # Errors
///
/// When the target or its fit cannot be used, or the audit cannot be written.
pub fn prepare_open(
    store: &mut dyn Store,
    providers: &Providers,
    item: &Item,
    opening: Opening,
) -> Result<Prepared> {
    let fit = fit(store, providers, item, &opening)?;
    if fit.ask.is_none() {
        return Err(Error::Invalid(
            fit.reason
                .unwrap_or_else(|| "the item does not play there".to_string()),
        ));
    }
    let target = providers
        .target(&opening.target)
        .expect("fit checked the target");
    if target.info.mode != names::mode::RENDER {
        store.put_audit(&AuditLine {
            at: now()?,
            person: opening.person.clone(),
            item: item.id.clone(),
            target: target.info.id.clone(),
            mode: target.info.mode.clone(),
            destination: opening.destination.clone(),
        })?;
    }
    let mut reference = item.reference();
    reference.title = item.title.clone();
    let request = PlayRequest {
        item: reference,
        destination: opening.destination,
        input: opening.input,
        format: opening.format,
        selector: item.part_of.as_ref().map(|p| p.selector.clone()),
        start: opening.start,
        remote: opening.remote,
        options: opening.options,
    };
    Ok(Prepared {
        provider: Arc::clone(&target.provider),
        request,
    })
}

/// The bytes of `item`: a whole's from its source, a part's as its whole's type cuts them with
/// [`select`](areyto_api::ContentType::select).
///
/// # Errors
///
/// `NotFound` when the item has no bytes, or its source, whole or type is gone; `Invalid` when the
/// whole's type cuts no slices (the part then plays only at a target that bounds it); `Provider`
/// when a provider fails.
pub fn bytes(
    store: &dyn Store,
    providers: &Providers,
    item: &Item,
) -> Result<Object<dyn ByteStream>> {
    let reference = item
        .source
        .as_ref()
        .ok_or_else(|| Error::NotFound(format!("the bytes of '{}'", item.id)))?;
    let source = providers
        .source(&reference.source)
        .ok_or_else(|| Error::NotFound(format!("source '{}'", reference.source)))?;
    let stream = source
        .provider
        .open(&reference.key, 0)
        .map_err(|e| Error::Provider(e.to_string()))?;
    let Some(part) = &item.part_of else {
        return Ok(stream);
    };
    let parent = item.parent.as_deref().unwrap_or_default();
    let whole = store
        .item(parent)?
        .ok_or_else(|| Error::NotFound(format!("the whole '{parent}' of '{}'", item.id)))?;
    let kind = providers
        .content_type(&whole.content_type)
        .ok_or_else(|| Error::NotFound(format!("content type '{}'", whole.content_type)))?;
    kind.provider
        .select(whole.item_kind.clone(), stream, part.selector.clone())
        .map_err(|e| {
            if areyto_api::error::is_unsupported(&e) {
                Error::Invalid(format!(
                    "'{}' cuts no slices of '{}': {e}",
                    whole.content_type, whole.id
                ))
            } else {
                Error::Provider(e.to_string())
            }
        })
}

/// Copies `stream` into `sink`, then stores it; a failure drops what was written.
fn copy(stream: &mut dyn ByteStream, sink: &mut dyn ByteSink) -> Result<Entry> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let written = (|| loop {
        let n = stream.read(&mut buffer)?;
        let Ok(n @ 1..) = usize::try_from(n) else {
            return sink.finish();
        };
        sink.write(&buffer[..n.min(buffer.len())])?;
    })();
    written.map_err(|e| {
        let _ = sink.abort();
        Error::Provider(e.to_string())
    })
}

/// Exports `item` (a part as its slice) to `key` in the source `source`, for `person` holding
/// `rights` on it, and audits it.
///
/// # Errors
///
/// `Invalid` without the `export` right; as [`bytes`]; `NotFound` for an unknown source;
/// `Provider` when the source refuses to create or write; when the store fails.
pub fn export(
    store: &mut dyn Store,
    providers: &Providers,
    item: &Item,
    person: &str,
    rights: &[String],
    source: &str,
    key: &str,
) -> Result<Entry> {
    if !rights.iter().any(|r| r == names::right::EXPORT) {
        return Err(Error::Invalid(format!(
            "{person} may not export '{}'",
            item.id
        )));
    }
    let to = providers
        .source(source)
        .ok_or_else(|| Error::NotFound(format!("source '{source}'")))?;
    let mut stream = bytes(store, providers, item)?;
    let size = ByteStream::size(&mut *stream).unwrap_or(-1);
    let mut sink = to
        .provider
        .create(key, size)
        .map_err(|e| Error::Provider(e.to_string()))?;
    store.put_audit(&AuditLine {
        at: now()?,
        person: person.to_string(),
        item: item.id.clone(),
        target: EXPORT_TO_SOURCE.to_string(),
        mode: names::mode::EXPORT.to_string(),
        destination: format!("{source}:{key}"),
    })?;
    copy(&mut *stream, &mut *sink)
}

/// The audit's target for an export the core writes into a source.
pub const EXPORT_TO_SOURCE: &str = "core.export";

/// One unit or member of `item` ([`ContentType::unit`](areyto_api::ContentType::unit)), read from `stream`, its bytes
/// ([`bytes`]), by its content type. It takes no store: a page is drawn for as long as it takes, and nobody waits.
///
/// # Errors
///
/// `NotFound` when the item's type is gone or has no such unit or member; `Invalid` when the type
/// answers no units of it (its reason kept) or refuses what was asked; `Provider` when it fails.
pub fn unit(
    providers: &Providers,
    item: &Item,
    mut stream: Object<dyn ByteStream>,
    ask: areyto_api::kinds::content_type::UnitAsk,
) -> Result<areyto_api::kinds::content_type::Unit> {
    use areyto_api::guatiao::Status;
    let kind = providers
        .content_type(&item.content_type)
        .ok_or_else(|| Error::NotFound(format!("content type '{}'", item.content_type)))?;
    kind.provider
        .unit(item.item_kind.clone(), &mut *stream, ask)
        .map_err(|e| {
            if e.status == Status::GUATIAO_ERR_NOT_FOUND {
                Error::NotFound(e.to_string())
            } else if [
                Status::GUATIAO_ERR_UNSUPPORTED,
                Status::GUATIAO_ERR_BAD_VALUE,
                Status::GUATIAO_ERR_REFUSED,
            ]
            .contains(&e.status)
            {
                Error::Invalid(e.to_string())
            } else {
                Error::Provider(e.to_string())
            }
        })
}
