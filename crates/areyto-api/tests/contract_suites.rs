//! Every kind's contract suite passes on the mock of that kind, and fails on a mock planted with the fault it exists
//! to catch: a check is trusted only once it has been seen to fail.
#![cfg(feature = "testing")]

use areyto_api::facets::Selector;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
use areyto_api::kinds::play_target::{Destination, Fit, PlayRequest, TargetInfo};
use areyto_api::models::{IconRef, ItemRef};
use areyto_api::shape::Shape;
use areyto_api::testing::{mocks, suites};
use areyto_api::{ByteStream, ContentType, PlayEvents, PlaySession, PlayTarget, names};

#[test]
fn the_mock_content_type_passes() {
    suites::content_type(&mocks::MockContentType, &mocks::MockContentType::probes()).assert_ok();
}

#[test]
fn the_memory_source_passes() {
    let source = mocks::MemorySource::with_files([
        ("a.mock", b"one".as_slice()),
        ("show/s01e01.mock", b"two"),
    ]);
    suites::source(&source).assert_ok();
}

#[test]
fn both_metadata_mocks_pass() {
    let source = mocks::MemorySource::with_files([
        ("film.mock", b"#title Embedded title\nbody".as_slice()),
        ("film.mock.meta", b"title=Sidecar title\nyear=2001"),
    ]);
    let item = ItemRef::for_key("film.mock");
    for metadata in [
        mocks::MockMetadata::embedded(),
        mocks::MockMetadata::sidecar(),
    ] {
        let mut access = source.access(true);
        suites::metadata(&metadata, &item, &mut access).assert_ok();
    }
}

#[test]
fn the_mock_vocabulary_passes() {
    suites::vocabulary(&mocks::MockVocabulary).assert_ok();
}

#[test]
fn the_mock_enricher_passes() {
    let source = mocks::MemorySource::with_files([("a.mock", b"a cat on a mat".as_slice())]);
    suites::enricher(&mocks::MockEnricher, &mut source.enrich_input("a.mock")).assert_ok();
}

#[test]
fn the_mock_converter_passes() {
    suites::converter(
        &mocks::MockConverter,
        areyto_api::formats::MOCK,
        b"some text, and a secret",
    )
    .assert_ok();
}

#[test]
fn the_mock_geocoder_and_tiles_pass() {
    suites::geocoder(&mocks::MockGeocoder).assert_ok();
    suites::tiles(&mocks::MockTiles).assert_ok();
}

#[test]
fn a_mock_play_target_of_every_mode_passes() {
    for mode in names::mode::ALL {
        suites::play_target(
            &mocks::MockTarget::new(mode),
            &mocks::MockContentType::item("mockclip"),
        )
        .assert_ok();
    }
}

// --- planted faults ---------------------------------------------------------------------------

/// The mock content type with one answer changed.
struct Planted {
    inner: mocks::MockContentType,
    fault: Fault,
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    ConfidenceOver100,
    UndescribedItemKind,
    ItemKindWithoutShape,
    SelectorExampleRefused,
    SelectorNotPlain,
    SelectorWithoutExample,
}

impl ContentType for Planted {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut info = self.inner.describe()?;
        if self.fault == Fault::ItemKindWithoutShape {
            info.item_kinds[0].shape = Shape::default();
        }
        if self.fault == Fault::SelectorWithoutExample {
            for kind in &mut info.item_kinds {
                for def in &mut kind.selectors {
                    def.examples.clear();
                }
            }
        }
        Ok(info)
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let mut recognition = self.inner.recognise(probe)?;
        if recognition.confidence > 0 {
            match self.fault {
                Fault::ConfidenceOver100 => recognition.confidence = 101,
                Fault::UndescribedItemKind => recognition.item_kind = "mockunheard".to_string(),
                _ => {}
            }
        }
        Ok(recognition)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        self.inner.icon(item)
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        self.inner.probe(stream)
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        match self.fault {
            Fault::SelectorExampleRefused => Err(areyto_api::error::bad_value("refused")),
            Fault::SelectorNotPlain => Ok(Selector {
                value: format!("{} ", selector.value),
                ..selector
            }),
            _ => self.inner.check_selector(item_kind, selector),
        }
    }
}

#[test]
fn each_planted_content_type_fault_fails_its_suite() {
    for (fault, check) in [
        (Fault::ConfidenceOver100, "confidence"),
        (Fault::UndescribedItemKind, "item kind"),
        (Fault::ItemKindWithoutShape, "shape"),
        (Fault::SelectorExampleRefused, "check_selector"),
        (Fault::SelectorNotPlain, "checks again to itself"),
        (Fault::SelectorWithoutExample, "gives an example"),
    ] {
        let planted = Planted {
            inner: mocks::MockContentType,
            fault,
        };
        let report = suites::content_type(&planted, &mocks::MockContentType::probes());
        assert!(!report.is_ok(), "the {check} fault passed");
        assert!(
            report.failures().iter().any(|f| f.check.contains(check)),
            "{check}: {:?}",
            report.failures()
        );
    }
}

/// A play target that says it needs something the closed list does not name.
struct UnheardNeed(mocks::MockTarget);

impl PlayTarget for UnheardNeed {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        let mut info = self.0.describe()?;
        info.needs.push("net.everything".to_string());
        Ok(info)
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        self.0.destinations()
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        self.0.fit(item, destination)
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        self.0.open(request, events)
    }
}

#[test]
fn a_play_target_with_an_unknown_need_fails_its_suite() {
    let planted = UnheardNeed(mocks::MockTarget::new(names::mode::EXPORT));
    let report = suites::play_target(&planted, &mocks::MockContentType::item("mockclip"));
    assert!(
        report.failures().iter().any(|f| f.check.contains("needs")),
        "{:?}",
        report.failures()
    );
}
