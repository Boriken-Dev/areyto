//! An item's pictures: the roles its metadata names, the picture of one role, and its content type's thumbnail.
//!
//! A role's picture comes from the most preferred metadata layer naming one ([`pair::ordered`]), fetched through the
//! provider that named it with the item's source lent; a thumbnail comes from the item's bytes, through its type.

use areyto_api::guatiao::library::ProviderError;
use areyto_api::models::{ArtRef, Image, Record};
use areyto_api::{error, names};

use crate::Result;
use crate::library::Library;
use crate::model::Item;
use crate::pair;
use crate::registry::Providers;
use crate::store::Store;

/// The picture a metadata layer names for a role, and the provider that fetches it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// The metadata provider's id: the art's own `provider`, else the layer's.
    pub provider: String,
    /// The picture, as the layer names it.
    pub art: ArtRef,
}

/// Each picture of `layers` with the provider that fetches it, the most preferred layer's first.
fn pictures(layers: Vec<(String, Record)>) -> impl Iterator<Item = Named> {
    layers.into_iter().rev().flat_map(|(layer, record)| {
        let own = match layer.split_once(':') {
            Some((names::source::METADATA, id)) => Some(id.to_string()),
            _ => None,
        };
        record.artwork.into_iter().filter_map(move |art| {
            let provider = art.provider.clone().or_else(|| own.clone())?;
            (!art.kind.is_empty()).then_some(Named { provider, art })
        })
    })
}

/// The roles of the pictures `item`'s metadata names ([`names::art`]), each once, in the order of the layers that name
/// them, the most preferred first.
///
/// # Errors
///
/// When the store fails.
pub fn roles(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
) -> Result<Vec<String>> {
    let mut roles: Vec<String> = Vec::new();
    for named in pictures(pair::ordered(store, providers, library, item)?) {
        if !roles.contains(&named.art.kind) {
            roles.push(named.art.kind);
        }
    }
    Ok(roles)
}

/// The picture of `role` that `item`'s most preferred metadata layer names, if any does.
///
/// # Errors
///
/// When the store fails.
pub fn named(
    store: &dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
    role: &str,
) -> Result<Option<Named>> {
    Ok(pictures(pair::ordered(store, providers, library, item)?).find(|n| n.art.kind == role))
}

/// Sets the stored `item`'s [`Item::art`] from its metadata, writing it only when it changed.
///
/// # Errors
///
/// When the store fails.
pub fn refresh(
    store: &mut dyn Store,
    providers: &Providers,
    library: &Library,
    item: &str,
) -> Result<()> {
    let roles = roles(store, providers, library, item)?;
    if let Some(mut stored) = store.item(item)?
        && stored.art != roles
    {
        stored.art = roles;
        store.put_item(&stored)?;
    }
    Ok(())
}

/// The picture `named` points at, fetched by its metadata provider with `item`'s source lent.
///
/// # Errors
///
/// `not_found` when the provider is not loaded or the item has no source; what the provider answers.
pub fn picture(providers: &Providers, item: &Item, named: &Named) -> Result<Image, ProviderError> {
    let metadata = providers
        .metadata_provider(&named.provider)
        .ok_or_else(|| error::not_found(&format!("metadata provider '{}'", named.provider)))?;
    // A container has no bytes; a provider that answers from elsewhere does not need them.
    if item.source.is_none() && pair::deferred(&metadata.info) {
        return metadata.provider.artwork(
            item.reference(),
            named.art.clone(),
            &mut crate::lookup::Nowhere,
        );
    }
    let mut at =
        pair::access(providers, item, false).map_err(|e| error::not_found(&e.to_string()))?;
    metadata
        .provider
        .artwork(item.reference(), named.art.clone(), &mut at)
}

/// Whether `item` may have a thumbnail: its content type makes them of its format, and it has bytes of its own
/// (neither a container nor a part).
pub fn thumbnails(providers: &Providers, item: &Item) -> bool {
    item.source.is_some()
        && item.part_of.is_none()
        && providers
            .content_type(&item.content_type)
            .is_some_and(|t| {
                let info = &t.info;
                info.thumbnails
                    && (info.thumbnail_formats.is_empty()
                        || item.format.as_deref().is_some_and(|own| {
                            info.thumbnail_formats
                                .iter()
                                .any(|f| areyto_api::formats::matches(f, own))
                        }))
            })
}

/// `item`'s thumbnail, no larger than `edge` on its longer side, made by its content type from its bytes.
///
/// # Errors
///
/// `not_found` when its type or source is not loaded or it has no bytes; what the source or the type answers.
pub fn thumbnail(providers: &Providers, item: &Item, edge: u32) -> Result<Image, ProviderError> {
    let source = item
        .source
        .as_ref()
        .ok_or_else(|| error::not_found(&format!("'{}' has no bytes", item.id)))?;
    let t = providers
        .content_type(&item.content_type)
        .ok_or_else(|| error::not_found(&format!("content type '{}'", item.content_type)))?;
    let registered = providers
        .source(&source.source)
        .ok_or_else(|| error::not_found(&format!("source '{}'", source.source)))?;
    let mut stream = registered.provider.open(&source.key, 0)?;
    t.provider.thumbnail(&mut *stream, edge)
}
