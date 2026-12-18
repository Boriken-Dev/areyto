//! `areyto_play_target`: somewhere an item can be played to.
//!
//! One kind covers drawing in the app (`render`), sending to a receiver (`cast`), replaying onto a network
//! (`replay`), streaming to a tool, a person or an endpoint (`stream`) and writing out (`export`). The core filters
//! targets by what they accept, their fit, their availability, the person's right and the person's profile, plans a
//! conversion when the fit is not direct, and opens a session.

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, List, Map, Schema, ToValue, Value};

use crate::facets::Selector;
use crate::kinds::enricher::Applies;
use crate::models::ItemRef;

/// Somewhere to play.
#[guatiao::kind(name = "areyto_play_target")]
pub trait PlayTarget: Send + Sync {
    /// Its mode, what it accepts, what it needs and the right it requires.
    fn describe(&self) -> Result<TargetInfo, ProviderError>;

    /// The places it can play to now: receivers found, interfaces present. Empty: one implicit place.
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError>;

    /// Whether the item, as its record describes it, plays at `destination` as it is or after a conversion.
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError>;

    /// Starts playing. Events arrive on `events` until the session ends.
    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError>;
}

/// A session a play target opened.
#[guatiao::kind(object, name = "areyto_play_session")]
pub trait PlaySession: Send {
    /// Where it is.
    fn state(&mut self) -> Result<SessionState, ProviderError>;

    /// Does `command`; `unsupported` for one its mode has not got.
    fn command(&mut self, command: Command) -> Result<(), ProviderError>;

    /// Draws into the app's texture `target` (output `texture`). `false`: it cannot.
    fn attach(&mut self, target: u64) -> Result<bool, ProviderError> {
        let _ = target;
        Ok(false)
    }

    /// Stops drawing into the texture.
    fn detach(&mut self) -> Result<bool, ProviderError> {
        Ok(true)
    }

    /// Redraws: the app's surface changed.
    fn refresh(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }

    /// Renders the unit `unit` at `width` by `height` into `dst` as BGRX rows, top down (output `pages`); answers the
    /// bytes written.
    fn render_page(
        &mut self,
        unit: u32,
        width: u32,
        height: u32,
        dst: &mut [u8],
    ) -> Result<i64, ProviderError> {
        let _ = (unit, width, height, dst);
        Err(crate::error::unsupported("render_page"))
    }

    /// `count` rows from `offset` (output `records`): packets, log lines, samples.
    fn rows(&mut self, offset: u64, count: u32) -> Result<List, ProviderError> {
        let _ = (offset, count);
        Err(crate::error::unsupported("rows"))
    }
}

/// What a session tells the core, handed in by the core.
#[guatiao::kind(object, name = "areyto_play_events")]
pub trait PlayEvents: Send {
    /// The session's state changed.
    fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError>;

    /// How far it is: `done` of `of`, in the unit of its structure (milliseconds, units, bytes); `of` is 0 when
    /// unknown.
    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError>;

    /// It ended.
    fn ended(&mut self) -> Result<(), ProviderError>;

    /// It failed, for `reason`.
    fn failed(&mut self, reason: &str) -> Result<(), ProviderError>;
}

/// A play target, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct TargetInfo {
    /// Its id.
    pub id: String,
    /// What to show.
    pub title: String,
    /// [`names::mode`](crate::names::mode).
    pub mode: String,
    /// [`names::runs_in`](crate::names::runs_in).
    pub runs_in: String,
    /// The items it plays; empty for any.
    #[map(default)]
    pub accepts: Vec<Accepts>,
    /// What a render target draws into: [`names::output`](crate::names::output).
    pub output: Option<String>,
    /// What it does to the world: [`needs`](crate::needs), a closed list.
    #[map(default)]
    pub needs: Vec<String>,
    /// The right a person must hold: [`names::right`](crate::names::right).
    pub right: String,
    /// Refused unless the person's profile names it and the operator granted what it needs.
    #[map(default)]
    pub privileged: bool,
    /// The schema of its options: timing, loop, rewrites.
    pub options: Option<Value>,
    /// The platforms it runs on: `android`, `linux`, `windows`; empty for all.
    #[map(default)]
    pub platforms: Vec<String>,
}

/// The items a play target accepts: an [`Applies`], by name here as the design reads it.
pub type Accepts = Applies;

/// A place to play to.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Destination {
    /// Its id, stable while it exists.
    pub id: String,
    /// What to show.
    pub name: String,
    /// [`names::destination`](crate::names::destination).
    pub kind: String,
    /// What it takes: a receiver's formats, an interface's link type and whether it is isolated.
    #[map(default)]
    pub detail: Map,
}

/// Whether an item plays at a destination.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Fit {
    /// As it is.
    pub direct: bool,
    /// The format it would play after a conversion; absent and not direct: it does not play here.
    pub needs_format: Option<String>,
    /// Why not, in plain words.
    pub reason: Option<String>,
}

/// What to play, where.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PlayRequest {
    /// The item.
    pub item: ItemRef,
    /// A destination's id; `""` for the implicit one.
    pub destination: String,
    /// Where the bytes are.
    pub input: Input,
    /// Their format.
    pub format: String,
    /// The slice of the item, for a derived part.
    pub selector: Option<Selector>,
    /// Where to start.
    pub start: Option<Resume>,
    /// Its options, checked against the target's schema.
    #[map(default)]
    pub options: Map,
}

/// Where a session reads the bytes: a URL the core issued for this item, this chain and this person.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Input {
    /// The ticketed URL.
    pub url: String,
    /// When the ticket expires, in seconds from now.
    pub expires_s: Option<u64>,
}

/// Where to start playing.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Resume {
    /// A time on the item's clock.
    pub ms: Option<u64>,
    /// A unit of a sequence.
    pub unit: Option<u32>,
}

/// A session's state.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct SessionState {
    /// [`names::state`](crate::names::state).
    pub state: String,
    /// Where it is on the item's clock.
    pub position_ms: Option<u64>,
    /// How long the item is.
    pub duration_ms: Option<u64>,
    /// The unit shown, in a sequence.
    pub unit: Option<u32>,
    /// The playback rate.
    pub rate: Option<f64>,
    /// What went wrong, when it failed.
    pub reason: Option<String>,
}

impl SessionState {
    /// The state `state` with nothing else known.
    pub fn new(state: &str) -> SessionState {
        SessionState {
            state: state.to_string(),
            ..SessionState::default()
        }
    }
}

/// A command to a session.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Command {
    /// [`names::command`](crate::names::command).
    pub name: String,
    /// Its argument: milliseconds for `seek`, a unit for `goto`, a rate for `rate`.
    pub value: Option<Value>,
}

impl Command {
    /// The command `name` with no argument.
    pub fn new(name: &str) -> Command {
        Command {
            name: name.to_string(),
            value: None,
        }
    }
}
