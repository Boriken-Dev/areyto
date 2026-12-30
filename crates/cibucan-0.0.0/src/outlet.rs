//! Outlets: how an item is handed out in pieces that are each asked for by name.
//!
//! An [`Outlet`] translates. A host is asked for a name below an item's address; the outlet says what that name is: a
//! list it writes, or one of the item's pieces by its number. It opens no socket, runs no step and never holds a
//! piece's bytes: the host lists its pieces ([`Listing`]), makes them, sends them, and says itself when it is busy,
//! when it refuses and when it failed.
//!
//! Nothing is remembered between two calls. The same question over the same listing has the same answer from any copy
//! of an outlet, on any machine, so a host may ask another one each time.
//!
//! What an item is made of is not known here: a rendition has a format and facts, and the names of the facts belong to
//! whoever defines the format. The host passes them on unread. Times are milliseconds on the item's own clock, which
//! is what its pieces are stamped with.

#![forbid(unsafe_code)]

use alloc::string::String;
use alloc::vec::Vec;

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, Map, Schema, ToValue, Value};

/// A way to hand out an item in pieces.
#[guatiao::kind(name = "cibucan_outlet")]
pub trait Outlet: Send + Sync {
    /// What it takes, what it gives, and its options.
    fn describe(&self) -> Result<OutletInfo, ProviderError>;

    /// What `asked` names, of the item `listing` lists. A name that is none of its own is [`Answer::Missing`].
    ///
    /// Unsupported for an item it cannot hand out, such as one in a format it does not take; bad value for an option
    /// (by its name).
    fn answer(&self, listing: Object<dyn Listing>, asked: Asked) -> Result<Answer, ProviderError>;
}

/// An item as the host has it now, lent to an outlet for one answer.
#[guatiao::kind(object, name = "cibucan_listing")]
pub trait Listing: Send {
    /// The item and its renditions.
    fn item(&mut self) -> Result<Item, ProviderError>;

    /// The pieces of `rendition`: every one of an item that is whole, made or not, and of a live one those the host
    /// still has.
    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError>;
}

/// An outlet, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct OutletInfo {
    /// Its id, unique among a host's outlets.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The media type of what is at [`entry`](OutletInfo::entry): what a client asks for it by.
    pub format: String,
    /// The other media types it is asked for by.
    #[map(default)]
    pub also: Vec<String>,
    /// The name a client is sent to first.
    pub entry: String,
    /// The media types of the pieces it takes; a pattern (`text/*`) is allowed. Only the type is compared: what follows
    /// a `;` in [`Rendition::format`] is left out.
    pub takes: Vec<String>,
    /// Whether it hands out an item that is still being made.
    #[map(default)]
    pub live: bool,
    /// Whether it hands out an item that is whole.
    #[map(default)]
    pub whole: bool,
    /// The schema of [`Asked::options`]; none when it takes none.
    pub options: Option<Value>,
}

/// What a host was asked for.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Asked {
    /// The name below the item's address, without a `/` before it. As it was sent, its escapes not undone.
    pub name: String,
    /// What followed the `?`, as it was sent.
    pub query: Option<String>,
    /// The outlet's own options, under its own schema.
    #[map(default)]
    pub options: Map,
}

/// What a name is.
///
/// `piece` counts as [`Piece::number`] does, and `part` from 0 within its piece.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue)]
#[map(tag = "answer")]
pub enum Answer {
    /// A list, written here.
    Text {
        /// Its media type.
        format: String,
        /// The text.
        body: String,
        /// How long it may be kept, in milliseconds. `0`: it is asked for again each time.
        keep_ms: u64,
    },
    /// What a rendition begins with, which each of its pieces needs. Only of a format that has one.
    Start {
        /// The rendition's id.
        rendition: String,
    },
    /// A piece, or one part of it. A host that does not have it makes it.
    Piece {
        /// The rendition's id.
        rendition: String,
        /// Which piece.
        piece: u64,
        /// Which part of it; the whole piece without one.
        part: Option<u32>,
    },
    /// Not yet: the same is to be asked once this is made, or can no longer be.
    Later {
        /// The rendition's id.
        rendition: String,
        /// Which piece.
        piece: u64,
        /// Which part of it; the whole piece without one.
        part: Option<u32>,
    },
    /// Nothing of this item has that name.
    Missing,
}

/// An item to hand out.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Item {
    /// The ways it is offered, the one to begin with first. An outlet lists those it takes and picks none.
    pub renditions: Vec<Rendition>,
    /// Whether it is still being made. An item that is not has all of its pieces listed.
    #[map(default)]
    pub live: bool,
    /// How long it is, where that is known and it is not live.
    pub length_ms: Option<u64>,
    /// What every name an outlet writes is asked for with, without its `?`.
    pub query: Option<String>,
    /// The host's clock now, in milliseconds since the Unix epoch. A live item needs it.
    pub now_unix_ms: Option<u64>,
    /// An address that answers with the host's clock as ISO 8601 writes it, for a client to set its own by.
    pub clock: Option<String>,
}

/// One way an item is offered: all of it, or some of its tracks.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Rendition {
    /// Its id, unique in its item. Any text: an outlet makes it fit for a name itself.
    pub id: String,
    /// The media type of its pieces.
    pub format: String,
    /// What is known of it as a whole, by names its format defines.
    #[map(default)]
    pub facts: Map,
    /// The tracks each of its pieces holds, which a host should always list. With none listed an outlet goes by the
    /// format's type alone: a rendition that holds more than one kind of track is taken for one kind, and no error
    /// says so.
    #[map(default)]
    pub tracks: Vec<Track>,
    /// The ids of the renditions that go with it, for one that does not hold everything. Empty: it goes alone.
    #[map(default)]
    pub beside: Vec<String>,
    /// What its own names are asked for with besides the item's query, with no `?` or `&` before it.
    pub query: Option<String>,
}

/// A track a rendition holds.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Track {
    /// What it is, by a name its format defines.
    pub kind: String,
    /// What is known of it, by names its format defines.
    #[map(default)]
    pub facts: Map,
}

/// The pieces of a rendition.
///
/// Two renditions need not be cut at the same places: an outlet says they are only where these show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Pieces {
    /// The pieces that are listed, in order.
    pub pieces: Vec<Piece>,
    /// The piece being made after them, as far as it is made. Only of a live item.
    pub making: Option<Making>,
    /// Whether a live item will have no more.
    #[map(default)]
    pub ended: bool,
    /// The length every piece has and every later one will have, where the host holds to one.
    pub even_ms: Option<u64>,
    /// The longest a part is, where pieces are had in parts.
    pub part_ms: Option<u64>,
    /// When what is stamped 0 was made, or would have been, in milliseconds since the Unix epoch. A live item needs
    /// it.
    pub zero_unix_ms: Option<i64>,
    /// How many pieces that began the clock again are listed no more; none where the host does not count.
    pub jumps: Option<u64>,
    /// The longest a piece has been or will be, listed or not, where the host keeps it: what a list has said of its
    /// longest may not become less once that piece has left it.
    pub longest_ms: Option<u64>,
    /// How long the host means a piece to be, where it cuts at the first place it can from then on: what a client can
    /// plan by while there are few pieces, the first of which is often longer.
    pub aim_ms: Option<u64>,
    /// How long each piece after the one being made will be, the next first, as far as the host names them before they
    /// are begun. Only beside a [`Making::length_ms`].
    pub ahead_ms: Option<Vec<u64>>,
}

/// One piece of a rendition.
///
/// A client can read it with nothing before it but the rendition's start, unless its first part says it does not
/// begin. It still begins where a client that starts there cannot read a few units shown before its first whole one,
/// and drops them.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Piece {
    /// Its number, one more than the piece before.
    pub number: u64,
    /// Where it begins.
    pub start_ms: u64,
    /// How long it is.
    pub length_ms: u64,
    /// Whether the item's clock began again with it.
    #[map(default)]
    pub jumped: bool,
    /// The parts it can be had in; empty when it is had whole.
    #[map(default)]
    pub parts: Vec<Part>,
}

/// A piece that is being made.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Making {
    /// Its number.
    pub number: u64,
    /// Where it begins.
    pub start_ms: u64,
    /// The parts of it that are made.
    #[map(default)]
    pub parts: Vec<Part>,
    /// Whether those are taken to be all it will have: the next part begins the next piece.
    #[map(default)]
    pub full: bool,
    /// How long it will be once it is whole, where the host can say so already. A list that gives each piece its length
    /// can then have it before any piece is whole.
    pub length_ms: Option<u64>,
}

/// A part of a piece.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Part {
    /// How long it is, in milliseconds.
    pub length_ms: u64,
    /// Whether a client can begin at it.
    #[map(default)]
    pub begins: bool,
}
