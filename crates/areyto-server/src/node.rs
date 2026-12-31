//! One running node: its catalog, its plugins, the providers built from them and the settings
//! records, its people and their sign-ins, its stream tickets and its events.
//!
//! The core is synchronous and its store serves one caller at a time; the API calls into a
//! [`Node`] from blocking threads.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, RwLock};

use areyto_api::guatiao::library::Object;
use areyto_api::guatiao::schema::read::SchemaRef;
use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::kinds::play_target::{Command, Destination, SessionState};
use areyto_api::names;
use areyto_api::{PlaySession, Source};
use areyto_core::library::{Library, LibrarySettings, SourceValue};
use areyto_core::play::PlayProfile;
use areyto_core::profile::ComputeProfile;
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use tokio::sync::broadcast;

use crate::access::{Access, Who, rights};
use crate::drawing::Drawing;
use crate::error::ApiError;
use crate::events::Feed;
use crate::gate::Gate;
use crate::plugins::{Assembled, PluginHost};
use crate::settings::Shape;
use crate::signins::{Clock, SignIns};
pub use crate::signins::{Proof, SIGN_IN_LASTS, SignIn};
use crate::tickets::{Holder, Ticket, Tickets};

extern crate alloc;

/// Settings families kept in the catalog.
pub mod family {
    /// A library, by id: [`areyto_core::library::Library`].
    pub const LIBRARY: &str = "library";
    /// A source, by id: [`super::SourceSetting`].
    pub const SOURCE: &str = "source";
    /// A provider's settings, by provider id: whatever its schema describes.
    pub const PROVIDER: &str = "provider";
    /// A person's play profile, by account id: [`areyto_core::play::PlayProfile`].
    pub const PLAY_PROFILE: &str = "play_profile";
    /// What a person set for themselves, by account id: a map its app reads, and nothing here does.
    pub const ACCOUNT: &str = "account";
    /// When a library was last scanned, by its id: seconds since the Unix epoch.
    pub const SCANNED: &str = "library_scanned";
    /// What the last scan of a library to end reported, by its id.
    pub const REPORT: &str = "library_report";
}

/// A refusal, said of `id`.
fn under(id: &str, e: ApiError) -> ApiError {
    match e {
        ApiError::BadRequest(why) => ApiError::BadRequest(format!("{id}: {why}")),
        other => other,
    }
}

/// A source as a library names it: which provider serves it, with what settings.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct SourceSetting {
    /// The provider's id (`areyto_source_fs`).
    #[schema(destination)]
    pub provider: String,
    /// Its settings, as its schema describes them.
    #[map(default = Map::new().into())]
    pub settings: Value,
    /// What it says of everything it holds: each item read from it, and each container all of whose items
    /// agree, carries these values in the layer `source:<id>`. None by default.
    #[map(default)]
    pub values: Vec<SourceValue>,
}

/// The providers as last built from the plugins and the settings records.
#[derive(Debug, Default)]
pub struct Built {
    /// What the plugin host assembled, with each source registered under its id.
    pub assembled: Assembled,
    /// Sources that could not be built, `<id>: <why>`.
    pub notices: Vec<String>,
    pub(crate) output_engines: crate::output::Engines,
}

impl Built {
    /// The core's providers.
    pub fn providers(&self) -> &Providers {
        &self.assembled.providers
    }
}

/// Who hears an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// Everyone listening (who holds `list`).
    Everyone,
    /// The person it concerns, and those holding `manage`.
    Owner(String),
    /// Those holding `manage`.
    Managers,
}

impl Audience {
    /// Whether `person`, holding `held`, hears it.
    pub fn hears(&self, person: &str, held: &[String]) -> bool {
        let manages = held.iter().any(|r| r == rights::MANAGE);
        match self {
            Self::Everyone => true,
            Self::Owner(owner) => manages || owner == person,
            Self::Managers => manages,
        }
    }
}

/// How many events the node holds for its listeners: one further behind hears `lagged`. A scan tells of every item
/// it made or changed at once, faster than a listener relays them.
const EVENTS_HELD: usize = 4096;

/// Event `seq`, a map, as JSON text.
fn json(seq: u64, event: &Map) -> Option<String> {
    match crate::negotiate::Format::Json.render(event) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(why) => {
            eprintln!("areyto: event {seq} has no JSON form: {why}");
            None
        }
    }
}

/// What an event says, by its `type`; [`Node::send`] numbers it with `seq`.
#[derive(Debug, Clone, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao, tag = "type")]
pub enum Happening {
    /// An item was made by a scan; `item` is its ref.
    #[map(rename = "item.added")]
    ItemAdded {
        /// The item's ref.
        item: String,
    },
    /// An item's entry changed.
    #[map(rename = "item.changed")]
    ItemChanged {
        /// The item's ref.
        item: String,
    },
    /// An item changed out of the listener's view: an `item.changed` as one who no longer sees the item hears it,
    /// with nothing but its ref. The relay sends it in place of an `item.changed`; never sent through [`Node::send`].
    #[map(rename = "item.left")]
    ItemLeft {
        /// The item's ref.
        item: String,
    },
    /// A task finished, `done` or `failed`.
    #[map(rename = "task.done")]
    TaskDone {
        /// The task's id.
        task: String,
        /// `done` or `failed`.
        state: String,
    },
    /// A play session's state changed, its reason scrubbed of tickets.
    #[map(rename = "play.state")]
    PlayState {
        /// The session's id.
        session: String,
        /// The item's ref.
        item: String,
        /// The state.
        state: Box<SessionState>,
        /// How long ago, in milliseconds, its position was so.
        age_ms: Option<u64>,
    },
    /// A play session's progress, in the target's units.
    #[map(rename = "play.progress")]
    PlayProgress {
        /// The session's id.
        session: String,
        /// The item's ref.
        item: String,
        /// How much is done.
        done: u64,
        /// Of how much.
        of: u64,
    },
    /// A play session ended.
    #[map(rename = "play.ended")]
    PlayEnded {
        /// The session's id.
        session: String,
        /// The item's ref.
        item: String,
    },
    /// A play session failed, its reason scrubbed of tickets.
    #[map(rename = "play.failed")]
    PlayFailed {
        /// The session's id.
        session: String,
        /// The item's ref.
        item: String,
        /// Why.
        reason: String,
    },
    /// The client fell behind and missed this many events; never kept or numbered.
    #[map(rename = "lagged")]
    Lagged {
        /// How many.
        missed: u64,
    },
}

/// An event on the event stream: its JSON text, rendered once with its `seq`, and who hears it.
#[derive(Debug, Clone)]
pub struct Event {
    /// Its place in the node's events, from 1; a gap means events were missed. Events shared through a listening
    /// database carry their id there, which grows but skips the ids of events a client does not hear.
    pub seq: u64,
    /// Who hears it.
    pub audience: Audience,
    /// The event with its `seq`, as JSON text.
    pub text: String,
    /// The id of the item an `item.added` or `item.changed` is about: one out of a listener's view is not sent to
    /// them as it is.
    pub item: Option<String>,
    /// For an `item.changed`, what a listener who does not see the item hears instead: `item.left`, with the same
    /// `seq`, as JSON text.
    pub left: Option<String>,
}

/// A task, as `GET /api/v1/tasks/{id}` answers it.
#[derive(Debug, Clone, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Task {
    /// Its id.
    pub task: String,
    /// What it does (`scan`).
    pub kind: String,
    /// `running`, `done` or `failed`.
    pub state: String,
    /// What it was started with (`library`).
    #[map(flatten)]
    pub about: Map,
    /// When `done`, what it reports.
    pub report: Option<Value>,
    /// When `failed`, why.
    pub error: Option<String>,
}

/// A play session kept open, with the person who started it and the ticket its target reads with.
#[derive(Debug)]
pub struct Kept {
    /// The account that started it.
    pub owner: String,
    /// The item's id.
    pub item: String,
    /// The target that plays it.
    pub target: String,
    /// Where it plays, as the target named it then.
    pub destination: Destination,
    /// Access granted for the inputs, released when the session stops.
    pub grants: Arc<PlayGrants>,
    /// The target's session.
    pub session: Object<dyn PlaySession>,
}

/// Tickets issued for one play session. They are revoked together, including scoped listing addresses.
#[derive(Default)]
pub struct PlayGrants {
    node: alloc::sync::Weak<Node>,
    tickets: Mutex<Vec<(String, String)>>,
}

impl core::fmt::Debug for PlayGrants {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PlayGrants").finish_non_exhaustive()
    }
}

impl PlayGrants {
    pub(crate) fn new(node: &Arc<Node>) -> Self {
        Self {
            node: Arc::downgrade(node),
            tickets: Mutex::default(),
        }
    }

    pub(crate) fn keep(&self, scope: &str, ticket: &str) {
        unpoisoned(self.tickets.lock()).push((scope.to_string(), ticket.to_string()));
    }

    pub(crate) fn scrub(&self, text: &str) -> String {
        unpoisoned(self.tickets.lock())
            .iter()
            .fold(crate::api::scrub(text), |safe, (_, ticket)| {
                safe.replace(ticket, "…")
            })
    }

    pub(crate) fn revoke(&self, node: &Node) {
        let tickets = core::mem::take(&mut *unpoisoned(self.tickets.lock()));
        for (scope, ticket) in tickets {
            node.revoke_ticket(&ticket, &scope);
        }
    }
}

impl Drop for PlayGrants {
    fn drop(&mut self) {
        if let Some(node) = self.node.upgrade() {
            self.revoke(&node);
        }
    }
}

/// The provider and source settings records the providers were built from.
type Settings = (Vec<(String, Value)>, Vec<(String, Value)>);

/// The finished tasks a node remembers, beside those running.
pub const TASKS_KEPT: usize = 256;

/// `url`'s scheme, host and port, lowercase, the scheme's own port left out.
fn origin_of(url: &str) -> Option<String> {
    let url: axum::http::Uri = url.parse().ok()?;
    let (scheme, host) = (url.scheme_str()?, url.host()?);
    let port = match (scheme, url.port_u16()) {
        (_, None) | ("https", Some(443)) | ("http", Some(80)) => String::new(),
        (_, Some(port)) => format!(":{port}"),
    };
    Some(format!("{scheme}://{host}{port}").to_ascii_lowercase())
}

/// How long a stream ticket lasts: the item's running time twice over and `base` more (the node's ticket length,
/// [`crate::tickets::LASTS`], an hour, unless set; `base` alone for an item with no running time), so one play fits,
/// pauses included; never past the latest its sign-in can last.
pub fn ticket_lasts(
    base: Duration,
    running: Option<Duration>,
    sign_in: Option<&SignIn>,
    now: i64,
) -> Duration {
    let lasts = running.map_or(base, |running| {
        running.saturating_mul(2).saturating_add(base)
    });
    match sign_in.and_then(|sign_in| sign_in.until) {
        Some(until) => lasts.min(Duration::from_secs(
            u64::try_from(until.saturating_sub(now)).unwrap_or(0),
        )),
        None => lasts,
    }
}

/// What the throttle's key is derived for ([`Tickets::derived`]).
const THROTTLE_KEY: &str = "areyto/throttle";
/// What the key of known devices' marks is derived for.
const DEVICES_KEY: &str = "areyto/devices";

/// A running node.
#[derive(Debug)]
pub struct Node {
    store: Mutex<DbStore>,
    host: PluginHost,
    started: std::time::Instant,
    launch: OnceLock<crate::launch::Launch>,
    built: RwLock<Arc<Built>>,
    built_from: Mutex<Option<Settings>>,
    /// Who may do what.
    pub access: Arc<Access>,
    /// The sign-ins, sessions in the catalog.
    pub sign_ins: SignIns,
    /// Stream tickets.
    pub tickets: Tickets,
    events: broadcast::Sender<Arc<Event>>,
    seq: AtomicU64,
    sessions: Mutex<BTreeMap<String, Kept>>,
    tasks: Mutex<VecDeque<Task>>,
    scanning: Mutex<Option<DbStore>>,
    rebuilding: Mutex<()>,
    base: OnceLock<String>,
    served: OnceLock<String>,
    public: OnceLock<String>,
    compute: Mutex<ComputeProfile>,
    identity: Mutex<(areyto_core::nodes::Node, Duration)>,
    leader: Mutex<Option<std::time::Instant>>,
    roles: Mutex<Vec<String>>,
    feed: OnceLock<Feed>,
    gate: RwLock<Arc<Gate>>,
    artwork: OnceLock<PathBuf>,
    pub(crate) outputs: OnceLock<Arc<crate::output::State>>,
    pub(crate) named_outputs: Mutex<crate::api::outputs::NamedCache>,
    drawing: Arc<Drawing>,
    slices: Drawing,
}

fn unpoisoned<T>(r: Result<T, PoisonError<T>>) -> T {
    r.unwrap_or_else(PoisonError::into_inner)
}

impl Node {
    /// Turns at making pictures.
    pub(crate) fn drawing(&self) -> &Drawing {
        &self.drawing
    }

    /// The one turn at making the picture of a slice: an item may have many, and they leave the converter's other places
    /// to who is watching.
    pub(crate) fn slices(&self) -> &Drawing {
        &self.slices
    }

    /// A node over `store`, `host`'s plugins and `access`; providers are built at once.
    pub fn new(store: DbStore, host: PluginHost, access: Access) -> Node {
        let (events, _) = broadcast::channel(EVENTS_HELD);
        let access = Arc::new(access);
        let node = Node {
            sign_ins: SignIns::new(Arc::clone(&access)),
            store: Mutex::new(store),
            host,
            started: std::time::Instant::now(),
            launch: OnceLock::new(),
            built: RwLock::new(Arc::new(Built::default())),
            built_from: Mutex::new(None),
            access,
            tickets: Tickets::default(),
            events,
            seq: AtomicU64::new(0),
            sessions: Mutex::new(BTreeMap::new()),
            tasks: Mutex::new(VecDeque::new()),
            scanning: Mutex::new(None),
            drawing: Arc::new(Drawing::of_this_machine()),
            slices: Drawing::new(1),
            rebuilding: Mutex::new(()),
            base: OnceLock::new(),
            served: OnceLock::new(),
            public: OnceLock::new(),
            compute: Mutex::new(ComputeProfile::default()),
            identity: Mutex::new((
                areyto_core::nodes::Node {
                    id: areyto_core::jobs::LOCAL.to_string(),
                    ..areyto_core::nodes::Node::default()
                },
                areyto_core::jobs::LEASE,
            )),
            leader: Mutex::new(None),
            roles: Mutex::new(crate::roles::ALL.iter().map(ToString::to_string).collect()),
            feed: OnceLock::new(),
            gate: RwLock::new(Arc::new(Gate::default())),
            artwork: OnceLock::new(),
            outputs: OnceLock::new(),
            named_outputs: Mutex::default(),
        };
        // A catalog whose records cannot be read builds nothing; every route then says why.
        let _ = node.rebuild();
        node
    }

    /// Keeps items' pictures, as the API makes them, under `dir`; the first call wins. A node without one makes each
    /// picture again on every request and tries a thumbnail its type cannot make again.
    pub fn set_artwork_dir(&self, dir: &Path) {
        let _ = self.artwork.set(dir.to_path_buf());
    }

    /// Where items' pictures are kept, when set.
    pub fn artwork_dir(&self) -> Option<PathBuf> {
        self.artwork.get().cloned()
    }

    /// Keeps provider working data and pieces below `state`, using the configured making and cache bounds.
    ///
    /// # Errors
    ///
    /// When an existing cache directory cannot be read.
    pub fn set_output_dir(
        &self,
        state: &Path,
        settings: &crate::config::Convert,
    ) -> std::io::Result<()> {
        if self.outputs.get().is_none() {
            let output = crate::output::State::new(state, settings)?;
            output.makings.set_clock(self.sign_ins.clock());
            if self.outputs.set(Arc::new(output)).is_ok() {
                // Again, now that the engines' answers have a use; records that cannot be read keep the providers last
                // built, and every route says why.
                let _ = self.build(false, false);
            }
        }
        Ok(())
    }

    /// How many pieces' makings are currently active.
    pub fn running_makings(&self) -> usize {
        self.outputs
            .get()
            .map_or(0, |output| output.makings.running())
    }

    /// Whether the loaded engines have described their edges.
    pub fn engines_ready(&self) -> bool {
        self.built().output_engines.ready()
    }

    /// The catalog, for one caller at a time.
    pub fn store(&self) -> MutexGuard<'_, DbStore> {
        unpoisoned(self.store.lock())
    }

    /// The plugin host.
    pub fn host(&self) -> &PluginHost {
        &self.host
    }

    /// The providers as last built.
    pub fn built(&self) -> Arc<Built> {
        Arc::clone(&self.built.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Builds the providers again from the plugins and the settings records: after a source's or
    /// a provider's settings change. One rebuild runs at a time, so the last settings written win.
    ///
    /// # Errors
    ///
    /// When the records cannot be read; the providers last built stay.
    pub fn rebuild(&self) -> Result<(), ApiError> {
        self.build(false, true).map(drop)
    }

    /// Builds the providers again when the settings records differ from those they were last built from: another
    /// process on the catalog changed them. Whether it built.
    ///
    /// # Errors
    ///
    /// When the records cannot be read; the providers last built stay.
    pub fn refresh(&self) -> Result<bool, ApiError> {
        self.build(true, true)
    }

    fn build(&self, only_when_changed: bool, log_notice: bool) -> Result<bool, ApiError> {
        let _one = unpoisoned(self.rebuilding.lock());
        let read = {
            let store = self.store();
            (
                store.settings(family::PROVIDER)?,
                store.settings(family::SOURCE)?,
            )
        };
        let mut from = unpoisoned(self.built_from.lock());
        if only_when_changed && from.as_ref() == Some(&read) {
            return Ok(false);
        }
        *from = Some(read.clone());
        drop(from);
        let (provider_settings, sources) = read;
        let settings: BTreeMap<String, Value> = provider_settings.into_iter().collect();
        let mut built = Built {
            assembled: self.host.assemble(&settings),
            notices: Vec::new(),
            output_engines: Default::default(),
        };
        for (id, value) in sources {
            let added = SourceSetting::from_value(&value)
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    let source = self
                        .host
                        .build::<dyn Source>(&s.provider, Some(&s.settings))
                        .map_err(|e| e.to_string())?;
                    let providers = &mut built.assembled.providers;
                    providers
                        .add_source(&id, source)
                        .map_err(|e| e.to_string())?;
                    if !s.values.is_empty() {
                        providers.said.insert(id.clone(), s.values);
                    }
                    Ok(())
                });
            if let Err(why) = added {
                built.notices.push(format!("{id}: {why}"));
            }
        }
        // The providers' own tables, brought to what they declare before anything writes their rows.
        let declared =
            areyto_core::records::register(&mut *self.store(), &built.assembled.providers)?;
        built.notices.extend(declared.into_iter().map(|n| n.text));
        let before = self.built();
        // A person plays through the web role; a job asks its forms through the worker's.
        if self.outputs.get().is_some_and(|state| state.enabled) {
            built
                .output_engines
                .ask(&built.assembled.engines, &before.output_engines);
        }
        if built.assembled.outlets.is_empty() {
            for (info, _) in &built.assembled.outputs {
                if info.pieces {
                    let notice = format!(
                        "no outlet loaded: {} ({}) cannot be played in pieces",
                        info.title, info.id
                    );
                    if log_notice {
                        eprintln!("areyto: {notice}");
                    }
                    built.notices.push(notice);
                }
            }
        }
        let built = Arc::new(built);
        *unpoisoned(self.built.write()) = Arc::clone(&built);
        unpoisoned(self.named_outputs.lock()).invalidate(None);
        areyto_core::jobs::reconsider(&mut *self.store(), built.providers())?;
        Ok(true)
    }

    /// Refuses `settings` for provider `id` when a key is one its schema does not name.
    fn check_keys(&self, id: &str, settings: &Value) -> Result<(), ApiError> {
        let map = Map::try_from(settings.clone())
            .map_err(|_| ApiError::BadRequest("settings must be a map".to_string()))?;
        let (schema, _) = self
            .host
            .provider_schema(id)
            .ok_or_else(|| ApiError::NotFound(format!("provider {id}")))?;
        let Some(schema) = schema.as_ref().and_then(SchemaRef::new) else {
            return Ok(());
        };
        let known: Vec<&str> = schema.fields().map(|field| field.key()).collect();
        match map.keys().find(|key| !known.contains(key)) {
            Some(unknown) => Err(ApiError::BadRequest(format!(
                "{id}: unknown key `{unknown}`; it takes {}",
                known.join(", ")
            ))),
            None => Ok(()),
        }
    }

    /// Provider `id`'s settings, `null` when none are kept, their secrets hidden ([`HIDDEN`](crate::settings::HIDDEN)).
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn shown_provider(&self, id: &str) -> Result<Value, ApiError> {
        let Some(stored) = self.store().setting(family::PROVIDER, id)? else {
            return Ok(Value::null());
        };
        let schema = self.host.provider_schema(id).and_then(|(schema, _)| schema);
        Shape::of(schema.as_ref())?.shown(&stored)
    }

    /// Every source's setting by its id, its secrets hidden as [`Node::shown_provider`]'s.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn shown_sources(&self) -> Result<BTreeMap<String, Value>, ApiError> {
        let stored = self.store().settings(family::SOURCE)?;
        stored
            .into_iter()
            .map(|(id, setting)| {
                let shown = self.source_shape(&setting)?.shown(&setting)?;
                Ok((id, shown))
            })
            .collect()
    }

    /// The schema of a source's setting, with its provider's own for what sets that up.
    fn source_shape(&self, setting: &Value) -> Result<Shape, ApiError> {
        let schema = <&Map>::try_from(setting)
            .ok()
            .and_then(|map| map.get("provider"))
            .and_then(|id| String::from_value(id).ok())
            .and_then(|id| self.host.provider_schema(&id))
            .and_then(|(schema, _)| schema);
        Shape::of_source(schema.as_ref())
    }

    /// A provider's settings as they are to be kept: the secrets `given` leaves hidden put back, every field as its
    /// schema says, and the provider built from them once.
    ///
    /// # Errors
    ///
    /// [`ApiError::NotFound`] for an unknown provider, [`ApiError::BadRequest`] naming the key, the secrets to type
    /// again, or why it would not build.
    pub fn kept_provider(&self, id: &str, given: &Value) -> Result<Value, ApiError> {
        self.check_keys(id, given)?;
        let stored = self.store().setting(family::PROVIDER, id)?;
        let schema = self.host.provider_schema(id).and_then(|(schema, _)| schema);
        let kept = Shape::of(schema.as_ref())?
            .kept(given, stored.as_ref())
            .map_err(|e| under(id, e))?;
        match self.host.refused(id, &kept) {
            Some(notice) => Err(ApiError::BadRequest(notice)),
            None => Ok(kept),
        }
    }

    /// Source `id`'s setting as it is to be kept, as [`Node::kept_provider`]'s: its provider exists and serves
    /// sources. Another provider than the stored one's takes none of its secrets.
    ///
    /// # Errors
    ///
    /// [`ApiError::BadRequest`] naming the provider, the key or the secrets to type again.
    pub fn kept_source(&self, id: &str, given: &SourceSetting) -> Result<SourceSetting, ApiError> {
        self.check_keys(&given.provider, &given.settings)
            .map_err(|e| match e {
                ApiError::NotFound(_) => {
                    ApiError::BadRequest(format!("no provider {}", given.provider))
                }
                other => other,
            })?;
        let failed = |e: String| ApiError::Internal(format!("source {id}: {e}"));
        let stored = self.store().setting(family::SOURCE, id)?;
        let given = given.to_value().map_err(|e| failed(e.to_string()))?;
        let kept = self
            .source_shape(&given)?
            .kept(&given, stored.as_ref())
            .map_err(|e| under(id, e))?;
        let kept = SourceSetting::from_value(&kept).map_err(|e| failed(e.to_string()))?;
        self.host
            .build::<dyn Source>(&kept.provider, Some(&kept.settings))
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        Ok(kept)
    }

    /// Checks a library: every source and content type it names exists, and it is not scanned all the time.
    ///
    /// # Errors
    ///
    /// [`ApiError::BadRequest`] naming the first unknown one, or the least time between scans.
    pub fn check_library(&self, library: &Library) -> Result<(), ApiError> {
        let least = LibrarySettings::LEAST_SCAN_EVERY_S;
        if (1..least).contains(&library.settings.scan_every_s) {
            return Err(ApiError::BadRequest(format!(
                "`scan_every_s` is {least} or more, or 0 for never"
            )));
        }
        let built = self.built();
        let providers = built.providers();
        if let Some(missing) = library
            .sources
            .iter()
            .find(|s| providers.source(s).is_none())
        {
            return Err(ApiError::BadRequest(format!("no source `{missing}`")));
        }
        if let Some(missing) = library
            .content_types
            .iter()
            .find(|t| providers.content_type(t).is_none())
        {
            return Err(ApiError::BadRequest(format!("no content type `{missing}`")));
        }
        Ok(())
    }

    /// The libraries that name source `id`.
    ///
    /// # Errors
    ///
    /// When the records cannot be read.
    pub fn libraries_using(&self, id: &str) -> Result<Vec<String>, ApiError> {
        Ok(self
            .store()
            .settings(family::LIBRARY)?
            .iter()
            .filter_map(|(library, v)| {
                Library::from_value(v)
                    .ok()
                    .filter(|l| l.sources.iter().any(|s| s == id))
                    .map(|_| library.clone())
            })
            .collect())
    }

    /// A library from the settings records.
    ///
    /// # Errors
    ///
    /// [`ApiError::NotFound`], or a record that no longer reads.
    pub fn library(&self, id: &str) -> Result<Library, ApiError> {
        let value = self
            .store()
            .setting(family::LIBRARY, id)?
            .ok_or_else(|| ApiError::NotFound(format!("library {id}")))?;
        Library::from_value(&value).map_err(|e| ApiError::Internal(e.to_string()))
    }

    /// The play profile of `who`: their own record, else the default.
    pub fn play_profile(&self, who: &Who) -> PlayProfile {
        self.store()
            .setting(family::PLAY_PROFILE, &who.person)
            .ok()
            .flatten()
            .and_then(|v| PlayProfile::from_value(&v).ok())
            .unwrap_or_default()
    }

    /// Sends `event` to the clients in `audience`, numbered with its `seq`. With a shared feed
    /// ([`Node::share_events`]) it is kept in the catalog for every process to deliver, numbered there; else
    /// delivered here, numbered from 1.
    pub fn send(&self, audience: Audience, event: &Happening) {
        if let Some(feed) = self.feed.get() {
            if let Happening::ItemAdded { item } | Happening::ItemChanged { item } = event
                && let Ok(id) = crate::api::item_id(item)
            {
                unpoisoned(self.named_outputs.lock()).invalidate(Some(&id));
            }
            if let Err(why) = feed.publish(&audience, event) {
                eprintln!("areyto: an event was not kept: {why}");
            }
            return;
        }
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        match event.to_value() {
            Ok(event) => self.deliver(seq, audience, event),
            Err(why) => eprintln!("areyto: an event has no value: {why}"),
        }
    }

    /// Hands `event`, a map, to this process's listeners with `seq` set in it, rendered as JSON once for all of them.
    pub(crate) fn deliver(&self, seq: u64, audience: Audience, event: Value) {
        let Ok(mut event) = Map::try_from(event) else {
            eprintln!("areyto: event {seq} is not a map");
            return;
        };
        event.set("seq", seq);
        let kind = event.get("type").and_then(|t| <&str>::try_from(t).ok());
        let changed = kind == Some("item.changed");
        let item_ref = match kind {
            Some("item.added" | "item.changed") => event
                .get("item")
                .and_then(|r| <&str>::try_from(r).ok())
                .map(str::to_string),
            _ => None,
        };
        let item = item_ref
            .as_deref()
            .and_then(|r| crate::api::item_id(r).ok());
        if let Some(item) = item.as_deref() {
            unpoisoned(self.named_outputs.lock()).invalidate(Some(item));
        }
        let Some(text) = json(seq, &event) else {
            return;
        };
        let left = item_ref
            .filter(|_| changed && item.is_some())
            .and_then(|item| {
                let mut left = Map::try_from(Happening::ItemLeft { item }.to_value().ok()?).ok()?;
                left.set("seq", seq);
                json(seq, &left)
            });
        let _ = self.events.send(Arc::new(Event {
            seq,
            audience,
            text,
            item,
            left,
        }));
    }

    /// Sends every event from now on through `feed`, the catalog's, rather than to this process alone; once.
    pub fn share_events(&self, feed: Feed) {
        let _ = self.feed.set(feed);
    }

    /// The roles this process serves ([`crate::roles`]).
    pub fn roles(&self) -> Vec<String> {
        unpoisoned(self.roles.lock()).clone()
    }

    /// Sets the roles, from `areyto.cfg`'s `[server] roles`.
    pub fn set_roles(&self, roles: &[String]) {
        *unpoisoned(self.roles.lock()) = roles.to_vec();
    }

    /// Whether this process runs jobs: a scan here runs the jobs it queues only when it does.
    pub fn works(&self) -> bool {
        crate::roles::has(&self.roles(), crate::roles::WORKER)
    }

    /// A ticket for `person` to read `item`, which runs `running` when it has a running time, and how long it lasts
    /// ([`ticket_lasts`]), signed with the catalog's key. One issued under a sign-in names its session and ends with it.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`] when the key cannot be read or made, or no random bytes come.
    pub fn issue_ticket(
        &self,
        item: &str,
        person: &str,
        sign_in: Option<&SignIn>,
        running: Option<Duration>,
    ) -> Result<(String, Duration), ApiError> {
        let lasts = ticket_lasts(self.tickets.lasts(), running, sign_in, self.now());
        let holder = match sign_in {
            Some(sign_in) => Holder::Session(sign_in.session.clone()),
            None => Holder::Person(person.to_owned()),
        };
        self.tickets
            .issue(&mut *self.store(), item, &holder, lasts)
            .map(|ticket| (ticket, lasts))
            .map_err(ApiError::Internal)
    }

    /// The ticket's grant when it reads `item`, unexpired and unrevoked ([`Tickets::check`]), and who holds it still
    /// stands: its session, a read under it counting as the session's use, or the account whose key it was asked with.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when its session cannot be read, [`ApiError::Internal`] when the accounts cannot.
    pub fn check_ticket(&self, ticket: &str, item: &str) -> Result<Option<Ticket>, ApiError> {
        let Some((holder, until_ms)) = self.tickets.check(&*self.store(), ticket, item) else {
            return Ok(None);
        };
        let of = |person: String, session| Ticket {
            item: item.to_owned(),
            person,
            session,
            until_ms,
        };
        let session = match holder {
            Holder::Person(person) => {
                let stands = self
                    .access
                    .by_person(&person)
                    .map_err(|e| ApiError::Internal(e.to_string()))?;
                return Ok(stands.map(|_| of(person, None)));
            }
            Holder::Session(session) => session,
        };
        // The ticket was signed by the node for this session: its id is the node's word, not the request's.
        let Some((standing, note)) = self.sign_ins.standing(&session)? else {
            return Ok(None);
        };
        if self.sign_ins.sign_in(&standing, note.as_ref()).is_none() {
            return Ok(None);
        }
        self.sign_ins.used(&standing, None);
        Ok(Some(of(standing.person().to_owned(), Some(session))))
    }

    /// Now, by the clock sign-ins and tickets are judged by.
    pub fn now(&self) -> i64 {
        (self.sign_ins.clock())()
    }

    /// Judges sign-ins, tickets and who still watches a conversion by `clock` from now on: a test's, which it moves itself.
    pub fn set_clock(&self, clock: Clock) {
        self.tickets.set_clock(Arc::clone(&clock));
        if let Some(output) = self.outputs.get() {
            output.makings.set_clock(Arc::clone(&clock));
        }
        self.sign_ins.set_clock(clock);
    }

    /// Who requests come from and how they may sign in ([`Gate::default`] unless set).
    pub fn gate(&self) -> Arc<Gate> {
        Arc::clone(&*unpoisoned(self.gate.read()))
    }

    /// Sets [`Node::gate`], its throttle and known devices keyed by keys derived from the catalog's ([`Gate::over`]),
    /// and its tries counted on the catalog where several processes share it.
    ///
    /// # Errors
    ///
    /// When the catalog's key cannot be read or made.
    pub fn set_gate(&self, gate: Gate) -> Result<(), String> {
        let (names, devices) = {
            let mut store = self.store();
            (
                self.tickets.derived(&mut *store, THROTTLE_KEY)?,
                self.tickets.derived(&mut *store, DEVICES_KEY)?,
            )
        };
        let gate = gate.over(&names, &devices, self.access.tries())?;
        *unpoisoned(self.gate.write()) = Arc::new(gate);
        Ok(())
    }

    /// Revokes `ticket`, issued for `item`, for every process on the catalog; a failure is logged.
    pub fn revoke_ticket(&self, ticket: &str, item: &str) {
        if let Err(why) = self.tickets.revoke(&mut *self.store(), ticket, item) {
            eprintln!("areyto: a ticket was not revoked: {why}");
        }
    }

    /// The URL this node reaches itself at (`http://host:port`): its play targets' inputs.
    pub fn base(&self) -> &str {
        self.base.get().map_or("", String::as_str)
    }

    /// Sets [`Node::base`], once; later calls change nothing.
    pub fn set_base(&self, base: &str) {
        let _ = self.base.set(base.trim_end_matches('/').to_string());
    }

    /// The URL clients reach this node at, which the stream URLs it hands out start with:
    /// `server.public_url`, else [`Node::set_served`]'s, else [`Node::base`].
    pub fn public_base(&self) -> &str {
        self.public
            .get()
            .or_else(|| self.served.get())
            .map_or_else(|| self.base(), String::as_str)
    }

    /// The origin (`https://media.example.org`) of `server.public_url`, as a browser writes it; `None` when none is set.
    pub fn public_origin(&self) -> Option<String> {
        origin_of(self.public.get()?)
    }

    /// Sets the listener's URL, once, for a node that reaches itself elsewhere (one whose listener speaks TLS).
    pub fn set_served(&self, url: &str) {
        let _ = self.served.set(url.trim_end_matches('/').to_string());
    }

    /// Sets [`Node::public_base`], once; later calls change nothing.
    pub fn set_public_url(&self, url: &str) {
        let _ = self.public.set(url.trim_end_matches('/').to_string());
    }

    /// The compute profile scans and jobs run under.
    pub fn compute(&self) -> ComputeProfile {
        unpoisoned(self.compute.lock()).clone()
    }

    /// This node as the catalog knows it, and how long its claims last.
    pub fn identity(&self) -> (areyto_core::nodes::Node, Duration) {
        unpoisoned(self.identity.lock()).clone()
    }

    /// How long ago this process started serving the catalog.
    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    /// Keeps what this process was started with; the first given stays.
    pub fn set_launch(&self, launch: crate::launch::Launch) {
        let _ = self.launch.set(launch);
    }

    /// What this process was started with, when it said.
    pub fn launch(&self) -> Option<&crate::launch::Launch> {
        self.launch.get()
    }

    /// Sets this node's identity and lease, from `areyto.cfg`'s `[node]`.
    pub fn set_identity(&self, node: areyto_core::nodes::Node, lease: Duration) {
        *unpoisoned(self.identity.lock()) = (node, lease);
    }

    /// A scheduler for this node: its compute profile, identity and lease.
    pub fn scheduler(&self) -> areyto_core::jobs::Scheduler {
        let (node, lease) = self.identity();
        let mut scheduler = areyto_core::jobs::Scheduler::new(self.compute());
        scheduler.node = node;
        scheduler.lease = lease;
        scheduler.forms = Arc::new(self.forms());
        scheduler
    }

    /// Who makes the forms jobs ask, with the providers as last built.
    pub(crate) fn forms(&self) -> crate::api::NodeForms {
        crate::api::NodeForms::new(
            self.built(),
            self.outputs.get().cloned(),
            Arc::clone(&self.drawing),
        )
    }

    /// The lookups this node runs: as its node id, with its lease.
    pub fn lookups(&self) -> areyto_core::lookup::Lookups {
        let (node, lease) = self.identity();
        areyto_core::lookup::Lookups {
            node: node.id,
            lease,
            ..areyto_core::lookup::Lookups::default()
        }
    }

    /// Every library of the catalog; one whose record does not read is left out.
    pub fn all_libraries(&self) -> Result<Vec<Library>, ApiError> {
        Ok(self
            .store()
            .settings(family::LIBRARY)?
            .into_iter()
            .filter_map(|(_, v)| Library::from_value(&v).ok())
            .collect())
    }

    /// Whether this node holds the catalog's `leader` lease: until the moment its last renewal vouches for,
    /// so a renewal that stalls never leaves two nodes believing they lead.
    pub fn is_leader(&self) -> bool {
        unpoisoned(self.leader.lock()).is_some_and(|until| std::time::Instant::now() < until)
    }

    /// Records that this node holds the `leader` lease until `until`, or that it does not.
    pub fn set_leader(&self, until: Option<std::time::Instant>) {
        *unpoisoned(self.leader.lock()) = until;
    }

    /// The catalog, when no one else holds it now.
    pub fn try_store(&self) -> Option<MutexGuard<'_, DbStore>> {
        match self.store.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// Sets the compute profile: this host's devices from `areyto.cfg`.
    pub fn set_compute(&self, compute: ComputeProfile) {
        *unpoisoned(self.compute.lock()) = compute;
    }

    /// A new id for a session or a task: 16 random bytes in hex.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn new_id(&self) -> Result<String, ApiError> {
        coqui_access_kit::secret::identifier().map_err(ApiError::Internal)
    }

    /// Keeps a session open under `id`.
    pub fn keep_session(&self, id: &str, kept: Kept) {
        unpoisoned(self.sessions.lock()).insert(id.to_string(), kept);
    }

    /// The sessions `person` may see (their own; every one with `manage`), as `say` answers each from its id, what is
    /// kept of it and its state (`None` when it would not say). One that has ended or failed is answered once, then
    /// forgotten and its ticket revoked.
    pub fn session_states<R>(
        &self,
        person: &str,
        manages: bool,
        mut say: impl FnMut(&str, &Kept, Option<SessionState>) -> R,
    ) -> Vec<R> {
        let mut sessions = unpoisoned(self.sessions.lock());
        let mut out = Vec::new();
        let mut finished = Vec::new();
        for (id, kept) in sessions.iter_mut() {
            if !manages && kept.owner != person {
                continue;
            }
            let state = PlaySession::state(&mut *kept.session).ok();
            if state
                .as_ref()
                .is_some_and(|s| s.state == names::state::ENDED || s.state == names::state::FAILED)
            {
                finished.push(id.clone());
            }
            out.push(say(id, kept, state));
        }
        let ended: Vec<Kept> = finished
            .iter()
            .filter_map(|id| sessions.remove(id))
            .collect();
        drop(sessions);
        for kept in ended {
            kept.grants.revoke(self);
        }
        out
    }

    /// Runs `use_it` on session `id` when `person` may see it (their own; any with `manage`), holding the sessions
    /// while it runs; `None` when there is no such session for them.
    pub fn with_session<R>(
        &self,
        id: &str,
        person: &str,
        manages: bool,
        use_it: impl FnOnce(&mut dyn PlaySession) -> R,
    ) -> Option<R> {
        let mut sessions = unpoisoned(self.sessions.lock());
        let kept = sessions.get_mut(id)?;
        if !manages && kept.owner != person {
            return None;
        }
        Some(use_it(&mut *kept.session))
    }

    /// Stops session `id` when `person` may (their own; any with `manage`): the target is told
    /// to cancel, the session dropped and its ticket revoked. Whether there was one to stop.
    pub fn stop_session(&self, id: &str, person: &str, manages: bool) -> bool {
        let kept = {
            let mut sessions = unpoisoned(self.sessions.lock());
            match sessions.get(id) {
                Some(kept) if manages || kept.owner == person => sessions.remove(id),
                _ => None,
            }
        };
        let Some(mut kept) = kept else {
            return false;
        };
        // A target without `cancel` ends when its session is dropped.
        let _ = PlaySession::command(&mut *kept.session, Command::new(names::command::CANCEL));
        kept.grants.revoke(self);
        true
    }

    /// Records task `id` of `kind` as `running`, started with `about` (`{library}`).
    pub fn task_started(&self, id: &str, kind: &str, about: Map) {
        let task = Task {
            task: id.to_string(),
            kind: kind.to_string(),
            state: "running".to_string(),
            about,
            report: None,
            error: None,
        };
        let mut tasks = unpoisoned(self.tasks.lock());
        tasks.push_back(task);
        while tasks.len() > TASKS_KEPT {
            let Some(at) = tasks.iter().position(|t| t.state != "running") else {
                break;
            };
            tasks.remove(at);
        }
    }

    /// Records task `id` as finished: `done` with its `report`, or `failed` with `error`; sends
    /// `task.done` to those holding `manage`.
    pub fn task_finished(&self, id: &str, outcome: Result<Value, String>) {
        let state = {
            let mut tasks = unpoisoned(self.tasks.lock());
            let Some(task) = tasks.iter_mut().find(|t| t.task == id) else {
                return;
            };
            match outcome {
                Ok(report) => {
                    task.state = "done".to_string();
                    task.report = Some(report);
                }
                Err(error) => {
                    task.state = "failed".to_string();
                    task.error = Some(error);
                }
            }
            task.state.clone()
        };
        self.send(
            Audience::Managers,
            &Happening::TaskDone {
                task: id.to_string(),
                state,
            },
        );
    }

    /// Task `id` as last recorded.
    pub fn task(&self, id: &str) -> Option<Task> {
        unpoisoned(self.tasks.lock())
            .iter()
            .find(|t| t.task == id)
            .cloned()
    }

    /// Whether a scan of `library` was started here and has not ended, waiting for its turn included.
    pub fn scan_running(&self, library: &str) -> bool {
        unpoisoned(self.tasks.lock()).iter().any(|t| {
            t.kind == "scan"
                && t.state == "running"
                && t.about
                    .get("library")
                    .and_then(|v| <&str>::try_from(v).ok())
                    == Some(library)
        })
    }

    /// Holds scans to one at a time, with the connection they write through when they have one of their own
    /// ([`Node::set_scan_store`]).
    pub fn scanning(&self) -> MutexGuard<'_, Option<DbStore>> {
        unpoisoned(self.scanning.lock())
    }

    /// Gives scans `store`, a connection of their own to this node's catalog: requests are then answered while one
    /// runs. Without it a scan holds the node's one connection ([`Node::store`]) until it ends.
    pub fn set_scan_store(&self, store: DbStore) {
        *self.scanning() = Some(store);
    }

    /// A receiver for the events sent from now on.
    pub fn listen(&self) -> broadcast::Receiver<Arc<Event>> {
        self.events.subscribe()
    }
}
