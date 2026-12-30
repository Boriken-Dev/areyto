//! Receivers fetch an address themselves. The host grants access and decides what to send them next.

#![forbid(unsafe_code)]

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, Map, Schema, ToValue, Value};

use crate::model::{Range, axis};

/// Devices a host can ask to play an address.
#[guatiao::kind(name = "cibucan_receivers")]
pub trait Receivers: Send + Sync {
    /// Who provides the devices and what options it takes.
    fn describe(&self) -> Result<ReceiversInfo, ProviderError>;
    /// Starts discovery on the first call and returns the current list without waiting on the network.
    fn found(&self) -> Result<Found, ProviderError>;
    /// Reports changes after the first call to `found`. The returned object owns the subscription.
    fn watch(
        &self,
        events: Object<dyn FoundEvents>,
    ) -> Result<Object<dyn FoundWatch>, ProviderError>;
    /// Asks a device at this address who it is. The host keeps any addresses it wants to add again.
    fn add(&self, address: &str) -> Result<Receiver, ProviderError>;
    /// Observes a device by its id without launching or stopping anything.
    fn open(
        &self,
        receiver: &str,
        events: Object<dyn RemoteEvents>,
    ) -> Result<Object<dyn Remote>, ProviderError>;
}

/// Changes to discovery.
#[guatiao::kind(object, name = "cibucan_found_events")]
pub trait FoundEvents: Send {
    /// The whole list now.
    fn changed(&mut self, found: Found) -> Result<(), ProviderError>;
}

/// Keeps a discovery subscription alive.
#[guatiao::kind(object, name = "cibucan_found_watch")]
pub trait FoundWatch: Send {
    /// Unsubscribes. Dropping the object also unsubscribes.
    fn leave(&mut self);
}

/// A session on a device. Dropping it leaves whatever is playing there.
#[guatiao::kind(object, name = "cibucan_remote")]
pub trait Remote: Send {
    /// Replaces what is playing. A refusal should also be reported in the state when its cause is known.
    fn load(&mut self, media: Media) -> Result<(), ProviderError>;
    /// Queues one item to follow. Unsupported if the device cannot do this. The host owns the rest of the queue.
    fn next(&mut self, media: Media) -> Result<(), ProviderError>;
    /// Applies a command the device can carry out now.
    fn command(&mut self, command: Command) -> Result<(), ProviderError>;
    /// The most recent state.
    fn state(&mut self) -> Result<RemoteState, ProviderError>;
    /// Releases the session, stopping playback first only when asked.
    fn leave(&mut self, stop: bool) -> Result<(), ProviderError>;
}

/// State and availability, including changes from other controllers.
#[guatiao::kind(object, name = "cibucan_remote_events")]
pub trait RemoteEvents: Send {
    /// A new state.
    fn changed(&mut self, state: RemoteState) -> Result<(), ProviderError>;
    /// The device stopped answering. Playback may continue while the provider tries again.
    fn away(&mut self, reason: &str);
    /// Observation resumed without changing what plays.
    fn back(&mut self, state: RemoteState) -> Result<(), ProviderError>;
    /// The session is over. This is its last event.
    fn gone(&mut self, reason: &str);
}

/// A provider, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ReceiversInfo {
    /// Its id, unique among a host's providers.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The schema of its options.
    pub options: Option<Value>,
}

/// A discovery snapshot.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Found {
    /// Devices heard of now.
    pub receivers: Vec<Receiver>,
    /// Whether discovery is active.
    pub looking: bool,
    /// Why discovery found nothing, when known.
    pub why: Option<FindFailure>,
}

/// Why discovery found nothing.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct FindFailure {
    /// A machine-readable cause.
    pub why: FindCause,
    /// Words for a person.
    pub reason: String,
}

/// Causes a host can distinguish during discovery.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FindCause {
    /// No network is available.
    NoNetwork,
    /// Discovery was denied.
    NotAllowed,
    /// Discovery is unavailable on this provider or system.
    NotSupported,
    /// A cause this side does not declare, kept as written; `other` where none is known.
    #[map(other)]
    Other(String),
}

/// A receiver known to the provider.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Receiver {
    /// Its id, stable across restarts and scoped to the provider.
    pub id: String,
    /// What to show.
    pub name: String,
    /// The device's model, where known.
    pub model: Option<String>,
    /// The device's shape, where known.
    pub shape: Option<Shape>,
    /// Addresses the provider may connect to.
    #[map(default)]
    pub addresses: Vec<String>,
    /// Formats it can take or is expected to take.
    #[map(default)]
    pub takes: Vec<Takes>,
    /// What is using it, where the device says. The host decides who may see it.
    pub busy_with: Option<String>,
    /// Other facts the provider knows about the device.
    #[map(default)]
    pub facts: Map,
}

/// What a device plays on.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Shape {
    /// A device with a screen.
    Screen,
    /// A device with a speaker.
    Speaker,
    /// Several devices acting together.
    Group,
    /// A shape this side does not declare, kept as written; `other` where none is known.
    #[map(other)]
    Other(String),
}

/// One format a device takes.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Takes {
    /// The media type handed to the device.
    pub format: String,
    /// The media type of its pieces, where known.
    pub piece_format: Option<String>,
    /// What each kind of track can hold. An empty list makes no claim.
    #[map(default)]
    pub tracks: Vec<TrackTakes>,
    /// Limits by the names the format or converter defines.
    #[map(default)]
    pub limits: Map,
    /// Whether the device can play a live item.
    #[map(default)]
    pub live: bool,
    /// Whether the device can stop at the end of a requested range.
    #[map(default)]
    pub ends_at: bool,
    /// Whether this is an estimate, such as a capability inferred from the model.
    #[map(default)]
    pub not_sure: bool,
}

/// One encoding a device takes in a track.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct TrackTakes {
    /// The kind of track, by the names its format defines.
    pub kind: String,
    /// The encoding's name, by the names its format defines.
    pub encoding: String,
    /// Limits for this encoding.
    #[map(default)]
    pub limits: Map,
}

/// An item for a device to fetch. Addresses may carry credentials.
#[derive(Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Media {
    /// The address the device fetches.
    #[schema(sensitive)]
    pub address: String,
    /// Its media type.
    pub format: String,
    /// The media type of the pieces, where known.
    pub piece_format: Option<String>,
    /// Whether the item is still being made.
    #[map(default)]
    pub live: bool,
    /// What to show as the title.
    pub title: Option<String>,
    /// A second line to show.
    pub secondary_title: Option<String>,
    /// Addresses for artwork.
    #[map(default)]
    #[schema(sensitive)]
    pub artwork: Vec<String>,
    /// A range on [`axis::TIME`], from the item's own beginning, with an exclusive end. Its start is where to begin,
    /// and is 0 when one of the two starts below says where.
    pub range: Option<Range>,
    /// Begin at this wall-clock time on a live item, in Unix milliseconds.
    pub start_unix_ms: Option<u64>,
    /// Begin this many milliseconds behind the newest point on a live item.
    pub start_behind_ms: Option<u64>,
    /// The length of a whole item in milliseconds.
    pub length_ms: Option<u64>,
    /// The host's own name for the item, which [`Playing::id`] says again while it is this item.
    pub id: Option<String>,
    /// Load it and stand paused at its start. A device may play all the same: the state says which it did.
    #[map(default)]
    pub paused: bool,
    /// Separate tracks the device can fetch.
    #[map(default)]
    #[schema(sensitive)]
    pub tracks: Vec<MediaTrack>,
}

impl Media {
    /// Checks that there is at most one start, that it suits the clock, and that the range is ordered and in time.
    pub fn validate(&self) -> Result<(), ProviderError> {
        if self
            .range
            .as_ref()
            .is_some_and(|range| range.axis != axis::TIME)
        {
            return Err(crate::error::bad_value("the range is not on the time axis"));
        }
        let starts = usize::from(self.range.as_ref().is_some_and(|range| range.start > 0))
            + usize::from(self.start_unix_ms.is_some())
            + usize::from(self.start_behind_ms.is_some());
        if starts > 1 {
            return Err(crate::error::bad_value("more than one start"));
        }
        if !self.live && (self.start_unix_ms.is_some() || self.start_behind_ms.is_some()) {
            return Err(crate::error::bad_value("a live start needs a live item"));
        }
        if let Some(range) = &self.range
            && range.end.is_some_and(|end| end <= range.start)
        {
            return Err(crate::error::bad_value("the range is empty or reversed"));
        }
        Ok(())
    }
}

impl fmt::Debug for Media {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Media").finish_non_exhaustive()
    }
}

/// An external track. Its address may carry credentials.
#[derive(Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct MediaTrack {
    /// The address the device fetches.
    #[schema(sensitive)]
    pub address: String,
    /// The kind of track.
    pub kind: String,
    /// Its media type.
    pub format: String,
    /// The track's language.
    pub language: Option<String>,
    /// What to show.
    pub title: Option<String>,
}

impl fmt::Debug for MediaTrack {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("MediaTrack").finish_non_exhaustive()
    }
}

/// What a host can ask a remote to do.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue)]
#[map(tag = "command", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Command {
    /// Resume.
    Play,
    /// Pause.
    Pause,
    /// Go to the requested point on the item's clock.
    Seek {
        /// Milliseconds from the item's beginning.
        ms: u64,
    },
    /// Go to the newest point on a live item's clock.
    LiveEdge,
    /// Change the level.
    Volume {
        /// The level in thousandths, 0 through 1000.
        level: u32,
    },
    /// Change whether the device is muted.
    Mute {
        /// Whether to mute.
        muted: bool,
    },
    /// Select a track by kind and id.
    Track {
        /// The kind of track.
        kind: String,
        /// A track from the state, or none to turn off that kind.
        id: Option<String>,
    },
    /// End playback.
    Stop,
}

impl Command {
    /// The corresponding action in a remote's capabilities.
    pub const fn action(&self) -> Action {
        match self {
            Self::Play => Action::Play,
            Self::Pause => Action::Pause,
            Self::Seek { .. } => Action::Seek,
            Self::LiveEdge => Action::LiveEdge,
            Self::Volume { .. } => Action::Volume,
            Self::Mute { .. } => Action::Mute,
            Self::Track { .. } => Action::Track,
            Self::Stop => Action::Stop,
        }
    }
}

/// A command available now.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Action {
    /// Resume.
    Play,
    /// Pause.
    Pause,
    /// Go to a position.
    Seek,
    /// Go to live.
    LiveEdge,
    /// Set the level.
    Volume,
    /// Mute or unmute.
    Mute,
    /// Select a track.
    Track,
    /// End playback.
    Stop,
    /// A command this side does not declare, kept as written; `other` where none is known.
    #[map(other)]
    Other(String),
}

/// What is playing and what the device will do now.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct RemoteState {
    /// The playback phase.
    pub phase: Phase,
    /// Position on the item's clock, when it has one.
    pub at_ms: Option<u64>,
    /// Unix milliseconds at which the position was observed.
    pub at_unix_ms: Option<u64>,
    /// The length of a whole item in milliseconds.
    pub length_ms: Option<u64>,
    /// The currently seekable bounds on the item's clock.
    pub live_range: Option<Range>,
    /// Whether the beginning of `live_range` moves on with its end, which it does not for a recording still being
    /// made. None where not known.
    pub live_moves: Option<bool>,
    /// Milliseconds between the shown point and the newest playable point.
    pub behind_ms: Option<u64>,
    /// The wall-clock time of the shown point, in Unix milliseconds.
    pub shown_unix_ms: Option<u64>,
    /// Playback speed in thousandths, 1000 for normal.
    pub speed: Option<u32>,
    /// Device level in thousandths.
    pub volume: Option<u32>,
    /// Whether the device is muted.
    pub muted: Option<bool>,
    /// What is playing. Contains no fetch addresses.
    pub media: Option<Playing>,
    /// Whether the item or its last change came from another controller.
    #[map(default)]
    pub by_others: bool,
    /// Commands available in this state.
    #[map(default)]
    pub can: Vec<Action>,
    /// Why playback failed, when known.
    pub failed: Option<Failure>,
    /// Selectable tracks.
    #[map(default)]
    pub tracks: Vec<RemoteTrack>,
}

/// The part of an item a controller can show without its addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Playing {
    /// The [`Media::id`] the item was loaded with. None for an item somebody else loaded, or where not known.
    pub id: Option<String>,
    /// The item's title.
    pub title: Option<String>,
    /// The media type, when known.
    pub format: Option<String>,
    /// Whether the item is live.
    #[map(default)]
    pub live: bool,
}

/// A selectable track in the current item.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct RemoteTrack {
    /// The device's id for this track.
    pub id: String,
    /// The kind of track.
    pub kind: String,
    /// The track's language.
    pub language: Option<String>,
    /// What to show.
    pub title: Option<String>,
    /// Whether this track is selected.
    #[map(default)]
    pub chosen: bool,
}

/// Where playback is now.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Phase {
    /// No item is playing.
    #[default]
    Idle,
    /// Preparing the item.
    Loading,
    /// Playing.
    Playing,
    /// Waiting for more of the item.
    Waiting,
    /// Paused.
    Paused,
    /// The item played to its end.
    Ended,
    /// The item could not play.
    Failed,
    /// A phase this side does not declare, kept as written; `other` where none is known.
    #[map(other)]
    Other(String),
}

/// A playback failure a host can act on.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Failure {
    /// Its machine-readable cause.
    pub why: FailureCause,
    /// Words for a person, without the address.
    pub reason: String,
    /// The media type the device refused, when known.
    pub format: Option<String>,
}

/// Why playback failed. Only `Format` says to try the next format.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FailureCause {
    /// The device could not reach the item.
    NotReached,
    /// A certificate could not be accepted.
    Certificate,
    /// The device refused the format.
    Format,
    /// The device refused to play the item.
    Refused,
    /// The device went away.
    Gone,
    /// A cause this side does not declare, kept as written; `other` where none is known.
    #[map(other)]
    Other(String),
}
