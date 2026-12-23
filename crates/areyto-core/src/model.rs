//! An item, as the catalog holds it.

use areyto_api::facets::Selector;
use areyto_api::guatiao::{FromValue, Schema, Timestamp, ToValue};
use areyto_api::models::{IconRef, ItemRecord, ItemRef};
use areyto_api::shape::{Position, Shape};

/// One item of the catalog: content of any type, known to the core only by its type's and kind's ids and its shape.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Item {
    /// Its id: for a scanned item `<library>:<source>:<key>`, for a container `<library>:group:<type>:<kind>:<key>`.
    pub id: String,
    /// Its content type's id.
    pub content_type: String,
    /// Its item kind's id.
    pub item_kind: String,
    /// Its shape.
    pub shape: Shape,
    /// What to show, when known: the merged record's `title`, or a container's group title.
    pub title: Option<String>,
    /// The library it belongs to.
    pub library: Option<String>,
    /// The container it is in (a season, a volume), or the whole it is a part of.
    pub parent: Option<String>,
    /// When it is a part of its parent: which layer made it and which slice it is.
    pub part_of: Option<PartOf>,
    /// Where its bytes are; a container has none.
    pub source: Option<SourceRef>,
    /// Its format, a MIME type.
    pub format: Option<String>,
    /// Its content fingerprint, `sample256:<hex>` ([`hash::fingerprint`](crate::hash::fingerprint)), once the hash job
    /// ran.
    pub hash: Option<String>,
    /// Its resolved icon.
    pub icon: Option<IconRef>,
    /// Where it sits in its sets (an episode of a season).
    #[map(default)]
    pub positions: Vec<Position>,
    /// The roles of the pictures its metadata names ([`names::art`](areyto_api::names::art)), each once, set when it
    /// is paired ([`crate::art::roles`]).
    #[map(default)]
    pub art: Vec<String>,
    /// Whether it is in view, as someone set it ([`crate::visibility`]); by default
    /// [`shown`](areyto_api::names::visibility::SHOWN), set by no one, as every item kept before. Given when the item
    /// is new; after that the store keeps it whatever is written over the item, and only
    /// [`Store::set_visibility`](crate::Store::set_visibility) changes it.
    #[map(default)]
    pub visibility: Visibility,
    /// What keeps it out of view for everyone: the word of its own visibility, or else of the nearest container or
    /// whole above it whose visibility is not `shown`; `None` while it is in view. The store works it out; what is
    /// written here is not read.
    pub out_of_view: Option<String>,
}

/// An item's visibility, and who set it when. The default is `shown`, set by no one.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Visibility {
    /// One of [`names::visibility`](areyto_api::names::visibility), or a word a later build knows: only `shown` is
    /// in view.
    #[map(default = String::from(areyto_api::names::visibility::SHOWN))]
    pub word: String,
    /// Who set it: `person:<id>`, or the layer of a provider that made the item; none for an item never set.
    pub by: Option<String>,
    /// When; none for an item never set.
    pub at: Option<Timestamp>,
    /// For `temporary`, when it ends; none for no end.
    pub until: Option<Timestamp>,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            word: String::from(areyto_api::names::visibility::SHOWN),
            by: None,
            at: None,
            until: None,
        }
    }
}

/// What makes an item a part: its bytes are its parent's, sliced by its selector.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PartOf {
    /// The layer that reports it (`enricher:pcap-dissect`, `type:pcap`), or `person` for one a person made.
    pub layer: String,
    /// Its key within that layer.
    pub key: String,
    /// The slice of the parent it is.
    pub selector: Selector,
}

/// Where an item's bytes are: an entry of a source, as of one stamp.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct SourceRef {
    /// The source's id in the registry.
    pub source: String,
    /// The entry's key.
    pub key: String,
    /// The entry's stamp when it was last read.
    pub stamp: String,
}

impl Item {
    /// An item with nothing but its ids and shape.
    pub fn new(id: &str, content_type: &str, item_kind: &str, shape: Shape) -> Item {
        Item {
            id: id.to_string(),
            content_type: content_type.to_string(),
            item_kind: item_kind.to_string(),
            shape,
            ..Item::default()
        }
    }

    /// The item as a provider's slot names it.
    pub fn reference(&self) -> ItemRef {
        ItemRef {
            id: self.id.clone(),
            source: self.source.as_ref().map(|s| s.source.clone()),
            key: self.source.as_ref().map(|s| s.key.clone()),
            content_type: Some(self.content_type.clone()),
            item_kind: Some(self.item_kind.clone()),
            ..ItemRef::default()
        }
    }

    /// The item as the `ItemRecord` a provider's slot reads.
    pub fn record(&self) -> ItemRecord {
        ItemRecord {
            id: self.id.clone(),
            content_type: self.content_type.clone(),
            item_kind: self.item_kind.clone(),
            format: self.format.clone(),
            shape: Some(self.shape.clone()),
            ..ItemRecord::default()
        }
    }
}
