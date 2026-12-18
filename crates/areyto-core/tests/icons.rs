//! An item's icon: a person's choice, then its own picture, its metadata's icon, its type's icon, its kind's icon, and
//! last the generic file.

use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo};
use areyto_api::kinds::source::SourceAccess;
use areyto_api::models::{ArtRef, IconRef, ItemRef, Record};
use areyto_api::names;
use areyto_api::testing::mocks::{MockContentType, MockMetadata};
use areyto_core::icon::{IconChain, resolve};

struct IconMetadata;

impl Metadata for IconMetadata {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo::default())
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = (item, at);
        Ok(Vec::new())
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, key, at);
        Ok(Record::default())
    }

    fn icon(&self, item: ItemRef, record: &Map) -> Result<IconRef, ProviderError> {
        let _ = (item, record);
        Ok(IconRef::symbol("from-metadata"))
    }
}

fn poster() -> ArtRef {
    ArtRef {
        kind: names::art::POSTER.to_string(),
        key: "poster.jpg".to_string(),
        ..ArtRef::default()
    }
}

#[test]
fn each_step_wins_over_the_next() {
    let item = MockContentType::item("mockstill");
    let reference = ItemRef::for_key("still.mock");
    let mut chain = IconChain {
        person: Some(IconRef::symbol("person")),
        picture: Some(poster()),
        metadata: Some((&IconMetadata, reference, Map::new())),
        content_type: Some((&MockContentType, item)),
        kind: Some(IconRef::symbol("kind")),
    };
    assert_eq!(resolve(&chain), IconRef::symbol("person"));
    chain.person = None;
    assert_eq!(resolve(&chain).art, Some(poster()));
    chain.picture = None;
    assert_eq!(resolve(&chain), IconRef::symbol("from-metadata"));
    chain.metadata = None;
    assert_eq!(resolve(&chain), IconRef::symbol("mockstill"));
    chain.content_type = None;
    assert_eq!(resolve(&chain), IconRef::symbol("kind"));
    chain.kind = None;
    assert_eq!(resolve(&chain), IconRef::symbol("file"));
}

#[test]
fn a_provider_with_no_icon_passes_to_the_next_step() {
    let chain = IconChain {
        metadata: Some((
            &MockMetadata::embedded(),
            ItemRef::for_key("still.mock"),
            Map::new(),
        )),
        kind: Some(IconRef::symbol("kind")),
        ..IconChain::default()
    };
    assert_eq!(resolve(&chain), IconRef::symbol("kind"));
}
