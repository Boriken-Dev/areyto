//! An item's pictures: the roles its metadata layers name, kept on the item when it is paired; a role's picture from
//! the most preferred layer naming one, fetched through its provider; a thumbnail through its type, when the type makes
//! them and the item has bytes.

extern crate alloc;

mod common;

use alloc::sync::Arc;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Recognition};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo};
use areyto_api::models::{ArtRef, IconRef, Image, ItemRef, Record};
use areyto_api::testing::mocks::MockContentType;
use areyto_api::{ByteStream, ContentType, Metadata, SourceAccess, names};
use areyto_core::art;
use areyto_core::registry::Providers;
use areyto_core::{Item, Store};
use common::index::*;
use common::store;

/// Metadata at `location` naming a picture of each role in `art`, the key being `<item key>.<role>.<id>`.
struct Pictures {
    id: &'static str,
    location: &'static str,
    art: &'static [&'static str],
}

impl Metadata for Pictures {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: self.id.to_string(),
            title: self.id.to_string(),
            content_types: vec!["*".to_string()],
            location: self.location.to_string(),
            artwork: true,
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = at;
        Ok(vec![Candidate {
            key: item.key.unwrap_or_default(),
            confidence: 100,
            ..Candidate::default()
        }])
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, at);
        Ok(Record {
            artwork: self
                .art
                .iter()
                .map(|role| ArtRef {
                    kind: (*role).to_string(),
                    key: format!("{key}.{role}.{}", self.id),
                    ..ArtRef::default()
                })
                .collect(),
            ..Record::default()
        })
    }

    /// The bytes of the entry the key names, read through the source lent.
    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = item;
        let mut buffer = vec![0; 64];
        let n = usize::try_from(at.read(&art.key, 0, &mut buffer)?).unwrap_or(0);
        buffer.truncate(n);
        Ok(Image {
            mime: "image/png".to_string(),
            bytes: Bytes(buffer),
        })
    }
}

/// The mock type, making a "thumbnail" of an item's first bytes and the edge asked.
struct Thumbed;

impl ContentType for Thumbed {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        Ok(ContentTypeInfo {
            thumbnails: true,
            ..MockContentType.describe()?
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        MockContentType.recognise(probe)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        MockContentType.icon(item)
    }

    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
        let mut head = [0; 3];
        let n = usize::try_from(stream.read(&mut head)?).unwrap_or(0);
        if n == 0 {
            return Err(error::bad_value("nothing to draw"));
        }
        let mut bytes = head[..n].to_vec();
        bytes.extend_from_slice(format!("@{edge}").as_bytes());
        Ok(Image {
            mime: "image/jpeg".to_string(),
            bytes: Bytes(bytes),
        })
    }
}

const FILES: [(&str, &str); 4] = [
    ("a.mock", "#title A\nbody"),
    ("a.mock.poster.side", "side poster"),
    ("a.mock.poster.inside", "inside poster"),
    ("a.mock.logo.inside", "inside logo"),
];

fn with_pictures(providers: &mut Providers) {
    providers
        .add_metadata(Arc::new(Pictures {
            id: "side",
            location: names::location::SIDECAR,
            art: &[names::art::POSTER, names::art::BACKDROP],
        }))
        .expect("the sidecar");
    providers
        .add_metadata(Arc::new(Pictures {
            id: "inside",
            location: names::location::EMBEDDED,
            art: &[names::art::POSTER, names::art::LOGO, ""],
        }))
        .expect("the embedded");
}

#[test]
fn an_items_roles_are_its_layers_pictures_each_once_the_preferred_first() {
    let src = source(&FILES);
    let mut providers = providers(&src);
    with_pictures(&mut providers);
    let library = library();
    let mut store = store();
    run_scan(&mut store, &providers, &library);
    let a = id_of(&store, "a.mock");
    let expected = [names::art::POSTER, names::art::BACKDROP, names::art::LOGO];
    assert_eq!(
        art::roles(&store, &providers, &library, &a).expect("roles"),
        expected
    );
    let item = store.item(&a).expect("read").expect("a");
    assert_eq!(item.art, expected, "kept when paired");

    let poster = art::named(&store, &providers, &library, &a, names::art::POSTER)
        .expect("read")
        .expect("a poster");
    assert_eq!(poster.provider, "side", "the sidecar is preferred");
    let image = art::picture(&providers, &item, &poster).expect("fetched");
    assert_eq!(image.bytes.as_ref(), b"side poster");
    let logo = art::named(&store, &providers, &library, &a, names::art::LOGO)
        .expect("read")
        .expect("a logo");
    assert_eq!(
        art::picture(&providers, &item, &logo)
            .expect("fetched")
            .bytes
            .as_ref(),
        b"inside logo"
    );
    assert_eq!(
        art::named(&store, &providers, &library, &a, names::art::THUMB).expect("read"),
        None
    );
}

#[test]
fn an_item_without_pictures_names_none() {
    let src = source(&FILES[..1]);
    let providers = providers(&src);
    let library = library();
    let mut store = store();
    run_scan(&mut store, &providers, &library);
    let a = id_of(&store, "a.mock");
    assert!(store.item(&a).expect("read").expect("a").art.is_empty());
}

#[test]
fn a_thumbnail_comes_from_the_type_for_an_item_with_bytes_only() {
    let src = source(&FILES[..1]);
    let mut providers = Providers::default();
    providers
        .add_source(SOURCE, Arc::new(src.clone()))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Thumbed), 0)
        .expect("the type");
    let library = library();
    let mut store = store();
    run_scan(&mut store, &providers, &library);
    let item = store
        .item(&id_of(&store, "a.mock"))
        .expect("read")
        .expect("a");
    assert!(art::thumbnails(&providers, &item));
    let image = art::thumbnail(&providers, &item, 128).expect("a thumbnail");
    assert_eq!(image.bytes.as_ref(), b"#ti@128");

    let container = Item {
        source: None,
        ..item.clone()
    };
    assert!(!art::thumbnails(&providers, &container));
    assert!(art::thumbnail(&providers, &container, 128).is_err());

    let plain = common::index::providers(&src);
    assert!(
        !art::thumbnails(&plain, &item),
        "the mock type makes no thumbnails"
    );
}
