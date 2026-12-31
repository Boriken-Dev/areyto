//! What one person has done with one item.

use core::time::Duration;

use areyto_api::guatiao::{FromValue, Schema, Timestamp, ToValue};

/// How long after it was last heard of a sitting still goes on: a later write begins another.
pub const SITTING: Duration = Duration::from_secs(30 * 60);

/// One sitting of a person with an item, in the log of what they played: written with their place
/// ([`Store::set_place`](crate::Store::set_place)), kept [`Settings::keep_plays_days`](crate::Settings) days.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Play {
    /// Its number, given by the database.
    #[map(default)]
    pub id: i64,
    /// The person (`person:<id>`).
    pub person: String,
    /// The item.
    pub item: String,
    /// When it began.
    pub began: Timestamp,
    /// When it was last heard of.
    pub heard: Timestamp,
    /// How far it was then, in milliseconds.
    pub position_ms: Option<u64>,
    /// How far it was then, as a sequence's unit.
    pub unit: Option<u32>,
    /// Whether it reached the end.
    #[map(default)]
    pub finished: bool,
    /// The id of the play target it played on; none for the person's own player.
    pub target: Option<String>,
}

/// A person's state of an item.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct UserState {
    /// The person (`person:<id>`).
    pub person: String,
    /// The item.
    pub item: String,
    /// Where they stopped in time, in milliseconds.
    pub position_ms: Option<u64>,
    /// Where they stopped in a sequence: the unit's index.
    pub unit: Option<u32>,
    /// How many times they finished it.
    #[map(default)]
    pub played: u32,
    /// When they last played it.
    pub last_played: Option<Timestamp>,
    /// Whether it is a favourite.
    #[map(default)]
    pub favourite: bool,
    /// Their rating, 1 to 5.
    pub rating: Option<u8>,
    /// Whether they hid it.
    #[map(default)]
    pub hidden: bool,
}

/// Where a person has got to in an item, as [`Store::set_place`](crate::Store::set_place) keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Part way through: the time or the unit, absent where the item has none.
    At {
        /// Milliseconds from the start.
        position_ms: Option<u64>,
        /// The unit reached, from 0.
        unit: Option<u32>,
    },
    /// Played to the end: counted once more, with no place to go back to.
    Finished,
}
