//! An item's icon, from the first step of the chain that has one.

use areyto_api::guatiao::Map;
use areyto_api::models::{ArtRef, IconRef, ItemRef};
use areyto_api::{ContentType, Metadata};

/// The symbol drawn when nothing else gives an icon.
pub const FILE: &str = "file";

/// What an item's icon may come from, in the order they win.
#[derive(Default)]
pub struct IconChain<'a> {
    /// 1. A person's choice.
    pub person: Option<IconRef>,
    /// 2. Its own picture: a poster, a cover, the photo itself, as a thumbnail.
    pub picture: Option<ArtRef>,
    /// 3. The metadata provider that supplied its record, with the item and that record.
    pub metadata: Option<(&'a dyn Metadata, ItemRef, Map)>,
    /// 4. Its content type, with the item as an `ItemRecord` map.
    pub content_type: Option<(&'a dyn ContentType, Map)>,
    /// 5. Its item kind's icon.
    pub kind: Option<IconRef>,
}

impl core::fmt::Debug for IconChain<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IconChain")
            .field("person", &self.person)
            .field("picture", &self.picture)
            .field("metadata", &self.metadata.is_some())
            .field("content_type", &self.content_type.is_some())
            .field("kind", &self.kind)
            .finish()
    }
}

/// An icon that names something: a symbol, a picture or an SVG.
fn named(icon: IconRef) -> Option<IconRef> {
    (icon != IconRef::default()).then_some(icon)
}

/// The icon: the first step that answers one, else [`FILE`]. A provider that fails or answers the generic icon
/// passes to the next step.
pub fn resolve(chain: &IconChain<'_>) -> IconRef {
    chain
        .person
        .clone()
        .and_then(named)
        .or_else(|| {
            chain.picture.clone().map(|art| IconRef {
                art: Some(art),
                ..IconRef::default()
            })
        })
        .or_else(|| {
            let (provider, item, record) = chain.metadata.as_ref()?;
            provider.icon(item.clone(), record).ok().and_then(named)
        })
        .or_else(|| {
            let (provider, item) = chain.content_type.as_ref()?;
            provider.icon(item).ok().and_then(named)
        })
        .or_else(|| chain.kind.clone().and_then(named))
        .unwrap_or_else(|| IconRef::symbol(FILE))
}
