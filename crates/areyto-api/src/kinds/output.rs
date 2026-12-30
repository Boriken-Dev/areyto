//! `areyto_output`: what a library gives an item in.
//!
//! An output says which ways it can give an item ([`Output::offers`]) and then gives one: whole or a unit at a time
//! as a stream of bytes ([`Output::open`]), or in pieces, which the node has made ([`Output::make`]) and hands out
//! through a `cibucan_outlet` by the listing the output answers ([`Output::listing`]).
//!
//! **The provider knows the medium**: what can be made of an item, whether who asks plays it and within their limits,
//! what its pieces hold. **The node knows who asks**: it judges rights and tickets, keeps pieces, counts and ends
//! makings, and stops calling [`Making::next`] once far enough ahead, which is all the back-pressure there is. A
//! provider opens no file and no socket and keeps nothing between calls: what it needs is lent to it ([`Lent`]), and
//! what it wants to find again it hands the node to keep ([`Lent::remember`]).

use cibucan::outlet::{Listing, OutletInfo};
use cibucan::{Edges, Open, Run, Signal};
use guatiao::library::{Object, ProviderError};
use guatiao::{Bytes, FromValue, Map, Schema, ToValue, Value};

use crate::facets::Selector;
use crate::kinds::source::ByteStream;
use crate::shape::Shape;

/// How an offer is given ([`Offer::given`]).
pub mod given {
    /// As one stream of bytes: [`Output::open`](super::Output::open) with no unit.
    pub const WHOLE: &str = "whole";
    /// A unit at a time, [`Offer::units`](super::Offer::units) of them: [`Output::open`](super::Output::open) with the
    /// unit's number.
    pub const UNITS: &str = "units";
    /// In pieces, listed by [`Output::listing`](super::Output::listing) and made by
    /// [`Output::make`](super::Output::make), handed out by the outlet [`Offer::through`](super::Offer::through).
    pub const PIECES: &str = "pieces";
    /// Every value.
    pub const ALL: [&str; 3] = [WHOLE, UNITS, PIECES];
}

/// The most bytes of an offer's key.
pub const KEY_LEN: usize = 128;

/// Whether `key` may be an offer's: 1 to [`KEY_LEN`] ASCII letters, digits, `-`, `_` and `.`, not beginning with
/// `.`, so it stands as one name in an address or a path.
pub fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= KEY_LEN
        && !key.starts_with('.')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// What a library gives items in.
#[guatiao::kind(name = "areyto_output")]
pub trait Output: Send + Sync {
    /// The formats it takes and gives, the measures, limits and tracks it knows, and its options' schema.
    fn describe(&self) -> Result<OutputInfo, ProviderError>;

    /// Every way it can give `item` to who asks, best first. The item as it is is not among them: what the output
    /// judges of it is [`Offers::original`].
    ///
    /// An item it can give in no way is answered with no offer, and why in [`Offers::why`]. Bad value, naming it, for
    /// a track the item lacks or an option that is not one of its own.
    /// When [`OutputAsk::key`] is set, ignore the rest of the ask and return only that offer if valid for this item.
    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError>;

    /// The bytes of an offer that is given whole, or of one unit of an offer given by unit. Reading blocks until there
    /// are bytes.
    ///
    /// Not found for a key or a unit that is none of its own; unsupported for an offer given in pieces.
    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = (item, wanted, lent);
        Err(crate::error::unsupported("this output gives no bytes"))
    }

    /// The renditions and pieces of an offer given in pieces, as the outlet [`Offer::through`] reads them. Every
    /// piece of an item that is whole is listed, made or not. Neither this nor [`make`](Output::make) takes options:
    /// an offer in pieces that one changes has it in its key, from [`OutputAsk::options`].
    fn listing(
        &self,
        item: OutputItem,
        key: String,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        let _ = (item, key, lent);
        Err(crate::error::unsupported("this output lists no pieces"))
    }

    /// Makes the pieces of `rendition` from the one numbered `first` on. It may begin earlier for its own sake, and
    /// gives none before `first`. If [`Offer::varies`] is false, the rendition start and each numbered piece
    /// can be substituted across makings of the same offer even when their bytes differ.
    /// `wake` is called when a making that answered [`Next::Wait`] has more.
    fn make(
        &self,
        item: OutputItem,
        key: String,
        rendition: String,
        first: u64,
        lent: Object<dyn Lent>,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        let _ = (item, key, rendition, first, lent, wake);
        Err(crate::error::unsupported("this output makes no pieces"))
    }
}

/// What the node lends a provider for one call, or for as long as what that call answered is held.
///
/// A slot the node will not serve answers `refused` or `unsupported`.
#[guatiao::kind(object, name = "areyto_lent")]
pub trait Lent: Send {
    /// The item's bytes from `offset` on. The stream's [`size`](ByteStream::size) is the whole item's.
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// The bytes of a file that belongs to the item, by a name of [`OutputItem::beside`]. Not found for any other.
    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// The engines' steps the node has loaded, with what each can do. None when the node lends none; busy while it is
    /// still asking them.
    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError>;

    /// A run of `open` by the step `engine` ([`Engine::id`]), which calls `wake` when it may move again.
    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError>;

    /// The outlets the node can hand pieces out through.
    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError>;

    /// What was [`remember`](Lent::remember)ed as `name` for these very bytes; `None` when nothing is.
    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError>;

    /// Keeps `bytes` as `name` until the item's bytes change, or sooner: the node may forget at any time.
    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError>;
}

/// The pieces of one rendition being made.
#[guatiao::kind(object, name = "areyto_making")]
pub trait Making: Send {
    /// The next thing made. It may take as long as making it does, and answers [`Next::Wait`] instead of waiting for
    /// something that calls the making's signal. An error ends the making.
    fn next(&mut self) -> Result<Next, ProviderError>;

    /// Ends it now: every later [`next`](Making::next) answers [`Next::Ended`].
    fn cancel(&mut self) -> Result<(), ProviderError>;
}

/// What a [`Making`] answers.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue)]
#[map(tag = "next")]
pub enum Next {
    /// What the rendition begins with, which each of its pieces needs: at most once, before any piece, and only for a
    /// format that has one.
    Start {
        /// The bytes.
        bytes: Bytes,
    },
    /// A piece. Pieces come in order, numbered as the listing numbers them.
    Piece {
        /// Its number.
        number: u64,
        /// The bytes.
        bytes: Bytes,
    },
    /// Nothing yet: ask again once the making's signal is called.
    Wait,
    /// No more will come.
    Ended,
}

/// An output, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct OutputInfo {
    /// Its id.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The item formats it may offer something for; patterns allowed.
    pub takes: Vec<String>,
    /// The formats its offers are in; patterns allowed.
    pub gives: Vec<String>,
    /// Whether this output offers pieces that need an outlet.
    #[map(default)]
    pub pieces: bool,
    /// Whether what it offers goes with an item and is no way to play it: a node lists its offers on their own and
    /// gives one when the output is named, and never puts one among the ways an item is played or takes this output's
    /// word on the item as it is, which it gives none of.
    #[map(default)]
    pub accompanies: bool,
    /// The measures its offers are told by.
    #[map(default)]
    pub measures: Vec<Measure>,
    /// The names of the limits it judges by ([`OutputAsk::limits`]).
    #[map(default)]
    pub limits: Vec<String>,
    /// The names of the kinds of track one of which can be chosen ([`OutputAsk::tracks`]).
    #[map(default)]
    pub tracks: Vec<String>,
    /// The kinds of slice it can give alone ([`OutputAsk::selector`], [`names::selector`](crate::names::selector)).
    #[map(default)]
    pub selectors: Vec<String>,
    /// The schema of its options; none when it takes none.
    pub options: Option<Value>,
}

/// Something an offer is told by.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Measure {
    /// Its name in [`Offer::measures`].
    pub id: String,
    /// What to show.
    pub title: String,
    /// The unit of its numbers, where they have one.
    pub unit: Option<String>,
}

/// An item as an output sees it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct OutputItem {
    /// The catalog's id for it.
    pub id: String,
    /// Its content type's id.
    pub content_type: String,
    /// Its item kind's id.
    pub item_kind: String,
    /// Its format.
    pub format: Option<String>,
    /// Its shape, the structure included.
    #[map(default)]
    pub shape: Shape,
    /// Its facet values, by facet id.
    #[map(default)]
    pub facets: Map,
    /// The names of the files that belong to it besides its own ([`Lent::beside`]).
    #[map(default)]
    pub beside: Vec<String>,
}

/// One format who asks takes.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(deny_unknown_fields)]
pub struct OutputTake {
    /// A media type, with its parameters when it has them, or a pattern: `text/*`.
    pub format: String,
    /// The required type of its pieces, when the destination distinguishes it.
    pub piece_format: Option<String>,
    /// Bounds for this format, over [`OutputAsk::limits`].
    #[map(default)]
    pub limits: Map,
}

/// What a client says it takes, as an output is asked. Every field is optional.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(default, deny_unknown_fields)]
pub struct OutputAsk {
    /// An offer's key alone. It must identify an offer the output would give this item, without the original ask.
    pub key: Option<String>,
    /// Formats it takes, best liked first.
    pub takes: Vec<OutputTake>,
    /// Bounds for all of them, by the names outputs declare ([`OutputInfo::limits`]).
    pub limits: Map,
    /// [`playback::prefer`](crate::playback::prefer); `automatic` when not said.
    pub prefer: Option<String>,
    /// Which track of each kind, by the names outputs declare ([`OutputInfo::tracks`]), each counted from 0 among the
    /// item's tracks of its kind. A kind not named is left to the item.
    pub tracks: Map,
    /// The slice of the item wanted alone, of a kind the output declares ([`OutputInfo::selectors`]); the whole item
    /// when not said.
    pub selector: Option<Selector>,
    /// The options of the output asked, under its own schema.
    pub options: Map,
}

impl OutputAsk {
    /// An ask that takes the given patterns without any limits.
    pub fn taking<'a>(formats: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            takes: formats
                .into_iter()
                .map(|format| OutputTake {
                    format: format.to_string(),
                    ..OutputTake::default()
                })
                .collect(),
            ..Self::default()
        }
    }

    /// The limits that hold for `take`: its own, and the ask's where it sets none.
    pub fn limits_for(&self, take: &OutputTake) -> Map {
        let mut limits = self.limits.clone();
        for limit in &take.limits {
            limits.set(limit.key(), limit.value().clone());
        }
        limits
    }

    /// Refuses a limit, a track or a kind of slice that none of `outputs` declares.
    ///
    /// # Errors
    ///
    /// Bad value, naming the first such.
    pub fn check(&self, outputs: &[OutputInfo]) -> Result<(), ProviderError> {
        if self.key.is_some() {
            return Ok(());
        }
        let limits = self
            .takes
            .iter()
            .map(|take| &take.limits)
            .chain([&self.limits]);
        for limit in limits.flatten() {
            let name = limit.key();
            if !outputs.iter().any(|o| o.limits.iter().any(|l| l == name)) {
                return Err(crate::error::bad_value(&format!("unknown limit {name}")));
            }
        }
        for track in &self.tracks {
            let name = track.key();
            if !outputs.iter().any(|o| o.tracks.iter().any(|t| t == name)) {
                return Err(crate::error::bad_value(&format!("unknown track {name}")));
            }
        }
        if let Some(Selector { kind, .. }) = &self.selector
            && !outputs.iter().any(|o| o.selectors.contains(kind))
        {
            return Err(crate::error::bad_value(&format!("unknown slice {kind}")));
        }
        Ok(())
    }
}

/// What an output answers for an item and an ask.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Offers {
    /// The ways it can give the item, best first.
    #[map(default)]
    pub offers: Vec<Offer>,
    /// What it judges of the item as it is; none when it cannot.
    pub original: Option<Original>,
    /// Why there is no offer, or not every one it has for such an item, in words.
    #[map(default)]
    pub why: Vec<String>,
}

/// The item as it is, judged against an ask.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Original {
    /// Its format, with details the output knows, when it can say more than its catalogued format.
    pub format: Option<String>,
    /// Whether what the asker takes plays it, within its limits.
    pub played: bool,
    /// How it differs from what was asked, in words.
    #[map(default)]
    pub differs: Vec<String>,
    /// What is known of it, by the output's measures.
    #[map(default)]
    pub measures: Map,
}

/// One way an output can give an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Offer {
    /// The provider's own words for it: the same for the same item and ask, [a key](is_key), and all the node keeps
    /// its pieces under besides the item's bytes. It distinguishes offers whose pieces cannot be substituted.
    pub key: String,
    /// The media type of what it gives; for units or pieces, of each.
    pub format: String,
    /// [`playback::how`](crate::playback::how).
    pub how: String,
    /// Whether what the asker takes plays it, within its limits.
    #[map(default)]
    pub played: bool,
    /// What differs from the item as it is, in words.
    #[map(default)]
    pub differs: Vec<String>,
    /// What it will be, by the output's measures, as far as it is known.
    #[map(default)]
    pub measures: Map,
    /// The variants it holds, which a player moves between by itself, the smallest first; empty for one.
    #[map(default)]
    pub variants: Vec<Variant>,
    /// [`playback::seek`](crate::playback::seek); none when it is read from its beginning only.
    pub seek: Option<String>,
    /// [`given`].
    pub given: String,
    /// How many units it has, for one given by unit.
    pub units: Option<u64>,
    /// The id of the outlet that hands it out, for one given in pieces: one the node [lends](Lent::outlets), which
    /// takes every rendition's format.
    pub through: Option<String>,
    /// For an offer that is not the item but a file that goes with it: that file's name.
    pub beside: Option<String>,
    /// For pieces, whether a piece or rendition start from one making may be unusable in place of the same
    /// one from another making. With `false`, they are interchangeable across beginnings and viewers,
    /// even when their bytes differ. For whole streams and units, whether repeated opens may give different bytes.
    #[map(default)]
    pub varies: bool,
}

/// One variant of an offer that holds several.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Variant {
    /// What it is called; none for the item's own.
    pub name: Option<String>,
    /// What it will be, by the output's measures.
    #[map(default)]
    pub measures: Map,
}

/// What [`Output::open`] is asked for.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Wanted {
    /// The offer's [key](Offer::key).
    pub key: String,
    /// The unit, from 0, for an offer given by unit.
    pub unit: Option<u64>,
    /// The output's options, under its own schema.
    #[map(default)]
    pub options: Map,
}

/// An engine's step the node lends.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Engine {
    /// What [`Lent::run`] takes.
    pub id: String,
    /// What it can do on this node now.
    pub edges: Edges,
}
