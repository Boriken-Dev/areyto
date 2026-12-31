//! Every kind's contract suite passes on the mock of that kind, and fails on a mock planted with the fault it exists
//! to catch: a check is trusted only once it has been seen to fail.
#![cfg(feature = "testing")]

use areyto_api::cibucan::Signal;
use areyto_api::cibucan::outlet::Listing;
use areyto_api::facets::Selector;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, List, Map, ToValue, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, Page, PageItem, Probe, Probed, Recognition,
};
use areyto_api::kinds::output::{
    Next, Offers, OutputAsk, OutputInfo, OutputItem, OutputTake, Wanted, given,
};
use areyto_api::kinds::play_target::{Destination, Fit, PlayRequest, TargetInfo};
use areyto_api::models::{IconRef, ItemRecord, ItemRef};
use areyto_api::shape::Shape;
use areyto_api::testing::{mocks, suites};
use areyto_api::{
    ByteStream, ContentType, Lent, Making, Output, PlayEvents, PlaySession, PlayTarget, names,
};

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

/// A mock item with a fact of its own, as a page is asked about it.
fn page_item() -> PageItem {
    let mut facts = Map::new();
    facts.set("bytes", 3);
    PageItem {
        item: ItemRecord {
            id: "still.mock".to_string(),
            format: Some(areyto_api::formats::MOCK.to_string()),
            facts,
            ..ItemRecord::default()
        },
        ..PageItem::default()
    }
}

/// A content type whose page has a line that says nothing.
struct BlankLine;

impl ContentType for BlankLine {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        mocks::MockContentType.describe()
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        mocks::MockContentType.recognise(probe)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        mocks::MockContentType.icon(item)
    }

    fn page(&self, item: PageItem) -> Result<Page, ProviderError> {
        let mut page = mocks::MockContentType.page(item)?;
        page.sections[0].lines[0].text.clear();
        Ok(page)
    }
}

#[test]
fn a_page_passes_its_suite_and_a_blank_line_does_not() {
    suites::page(&mocks::MockContentType, &[page_item()]).assert_ok();
    let report = suites::page(&BlankLine, &[page_item()]);
    assert!(
        report
            .failures()
            .iter()
            .any(|f| f.check == "a line of a page has a label and says something"),
        "{:?}",
        report.failures()
    );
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

// --- outputs ----------------------------------------------------------------------------------

/// A mock item of five lines with one file beside it, asked by one who takes its format, with an outlet for its
/// pieces.
fn lines_probe() -> suites::OutputProbe {
    suites::OutputProbe {
        item: mocks::MockOutput::item(&["notes.txt"]),
        ask: OutputAsk {
            takes: vec![OutputTake {
                piece_format: None,
                format: areyto_api::formats::MOCK.to_string(),
                ..OutputTake::default()
            }],
            ..OutputAsk::default()
        },
        lent: mocks::MockLent::new(b"one\ntwo\nthree\nfour\nfive\n".to_vec())
            .with_beside("notes.txt", b"about them".to_vec())
            .with_outlet(&[areyto_api::formats::MOCK]),
    }
}

#[test]
fn the_mock_output_passes() {
    let mut other = lines_probe();
    other.item.format = Some("text/plain".to_string());
    let mut no_outlet = lines_probe();
    no_outlet.lent = mocks::MockLent::new(b"one\n".to_vec());
    no_outlet.item.beside.clear();
    suites::output(&mocks::MockOutput, &[lines_probe(), no_outlet, other]).assert_ok();
}

#[test]
fn an_output_given_no_outlet_offers_no_pieces_and_says_why() {
    let probe = lines_probe();
    let offers = mocks::MockOutput
        .offers(
            probe.item,
            probe.ask,
            mocks::MockLent::new(b"one\n".to_vec()).lend(),
        )
        .unwrap();
    assert!(offers.offers.iter().all(|o| o.given != given::PIECES));
    assert!(!offers.why.is_empty());
}

#[test]
fn an_output_judges_the_limits_of_an_ask_and_keeps_what_it_counted() {
    let mut probe = lines_probe();
    probe.ask.limits.set("max_lines", 4);
    let played = |probe: &suites::OutputProbe| {
        mocks::MockOutput
            .offers(probe.item.clone(), probe.ask.clone(), probe.lent.lend())
            .unwrap()
            .original
            .unwrap()
            .played
    };
    assert!(!played(&probe));
    // The take's own limit stands over the ask's.
    probe.ask.takes[0].limits.set("max_lines", 5);
    assert!(played(&probe));
    assert_eq!(probe.lent.kept()["lines"], 5u64.to_le_bytes());
}

#[test]
fn an_output_that_does_not_say_it_accompanies_is_a_way_to_play() {
    let mut said = Map::try_from(
        OutputInfo {
            id: "a".to_string(),
            accompanies: true,
            ..OutputInfo::default()
        }
        .to_value()
        .expect("a value"),
    )
    .expect("a map");
    let read = |map: &Map| OutputInfo::from_value(&Value::from(map.clone())).expect("read");
    assert!(read(&said).accompanies);
    // What an extension built before the field sends.
    said.remove("accompanies");
    assert!(!read(&said).accompanies);
}

#[test]
fn a_limit_or_a_track_no_output_declares_is_refused_by_its_name() {
    let known = [OutputInfo {
        limits: vec!["max_lines".to_string()],
        tracks: vec!["column".to_string()],
        ..OutputInfo::default()
    }];
    let mut ask = lines_probe().ask;
    ask.limits.set("max_lines", 1);
    ask.tracks.set("column", 0);
    ask.check(&known).unwrap();
    ask.takes[0].limits.set("max_depth", 1);
    let refused = ask.check(&known).unwrap_err();
    assert_eq!(refused.message(), "unknown limit max_depth");
    ask.takes[0].limits.clear();
    ask.tracks.set("row", 0);
    assert_eq!(
        ask.check(&known).unwrap_err().message(),
        "unknown track row"
    );
}

/// An ask a client writes as a playback ask: its limits and tracks are read by whatever names it uses.
#[test]
fn an_ask_is_read_with_open_names() {
    let mut take = Map::new();
    take.set("format", "text/x-mock");
    let mut limits = Map::new();
    limits.set("max_height", 480);
    let mut tracks = Map::new();
    tracks.set("row", 1);
    let mut written = Map::new();
    written.set("takes", [Value::from(take)].into_iter().collect::<List>());
    written.set("limits", limits.clone());
    written.set("tracks", tracks.clone());
    let ask = OutputAsk::from_value(&Value::from(written.clone())).unwrap();
    assert_eq!(ask.takes[0].format, "text/x-mock");
    assert_eq!((ask.limits, ask.tracks), (limits, tracks));
    written.set("limit", 1);
    assert!(OutputAsk::from_value(&Value::from(written)).is_err());
}

/// The mock output with one thing wrong.
struct PlantedOutput(OutputFault);

#[derive(Debug, Clone, Copy, PartialEq)]
enum OutputFault {
    OneKeyTwice,
    AKeyOfTwoNames,
    PiecesWithNoOutlet,
    UndeclaredMeasure,
    OpensWithNothingLent,
    Misnumbered,
    StartByWhereItBegan,
    PiecesUnsaid,
    DeafToCancel,
    PanicsWhenRefused,
    AccompaniesAndJudges,
}

impl Output for PlantedOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        let mut info = mocks::MockOutput.describe()?;
        info.pieces = self.0 != OutputFault::PiecesUnsaid;
        info.accompanies = self.0 == OutputFault::AccompaniesAndJudges;
        Ok(info)
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        let mut offers = mocks::MockOutput.offers(item, ask, lent)?;
        for offer in &mut offers.offers {
            match self.0 {
                OutputFault::OneKeyTwice if offer.key == "lines" => offer.key = "capitals".into(),
                OutputFault::AKeyOfTwoNames if offer.key == "capitals" => offer.key = "a/b".into(),
                OutputFault::PiecesWithNoOutlet if offer.given == given::PIECES => {
                    offer.through = None;
                }
                OutputFault::UndeclaredMeasure if offer.key == "capitals" => {
                    offer.measures.set("colour", 1);
                }
                _ => {}
            }
        }
        Ok(offers)
    }

    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        if self.0 == OutputFault::OpensWithNothingLent && wanted.key == "capitals" {
            return Ok(areyto_api::Memory::new(b"ONE".to_vec()).into_object());
        }
        mocks::MockOutput.open(item, wanted, lent)
    }

    fn listing(
        &self,
        item: OutputItem,
        key: String,
        lent: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        mocks::MockOutput.listing(item, key, lent)
    }

    fn make(
        &self,
        item: OutputItem,
        key: String,
        rendition: String,
        first: u64,
        mut lent: Object<dyn Lent>,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        if self.0 == OutputFault::PanicsWhenRefused {
            drop(lent.open(0).expect("the item's bytes"));
        }
        let inner = mocks::MockOutput.make(item, key, rendition, first, lent, wake)?;
        Ok(Twisted {
            inner,
            fault: self.0,
            first,
            started: false,
        }
        .into_object())
    }
}

struct Twisted {
    inner: Object<dyn Making>,
    fault: OutputFault,
    first: u64,
    started: bool,
}

impl Making for Twisted {
    fn next(&mut self) -> Result<Next, ProviderError> {
        // A start that only a making begun part of the way through gives.
        if self.fault == OutputFault::StartByWhereItBegan && self.first > 0 && !self.started {
            self.started = true;
            return Ok(Next::Start {
                bytes: vec![0].into(),
            });
        }
        Ok(match self.inner.next()? {
            Next::Piece { number, bytes } if self.fault == OutputFault::Misnumbered => {
                Next::Piece {
                    number: number + 1,
                    bytes,
                }
            }
            next => next,
        })
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        if self.fault == OutputFault::DeafToCancel {
            return Ok(());
        }
        self.inner.cancel()
    }
}

#[test]
fn the_output_suite_catches_each_planted_fault() {
    for (fault, check) in [
        (OutputFault::OneKeyTwice, "each offer's key is its own"),
        (
            OutputFault::AKeyOfTwoNames,
            "an offer's key is safe in a path",
        ),
        (
            OutputFault::PiecesWithNoOutlet,
            "an offer in pieces, and no other, names its outlet",
        ),
        (
            OutputFault::UndeclaredMeasure,
            "every measure is one the output declares",
        ),
        (
            OutputFault::OpensWithNothingLent,
            "an offer opened with nothing lent is an error",
        ),
        (
            OutputFault::Misnumbered,
            "the pieces made are numbered as listed",
        ),
        (
            OutputFault::StartByWhereItBegan,
            "interchangeable makings agree on whether the rendition needs a start",
        ),
        (
            OutputFault::PiecesUnsaid,
            "an output that offers pieces says it does",
        ),
        (OutputFault::DeafToCancel, "a cancelled making has ended"),
        (
            OutputFault::AccompaniesAndJudges,
            "an output that only accompanies an item judges none as it is",
        ),
        (
            OutputFault::PanicsWhenRefused,
            "a refused loan is an error, not a panic",
        ),
    ] {
        let report = suites::output(&PlantedOutput(fault), &[lines_probe()]);
        assert!(
            report.failures().iter().any(|f| f.check == check),
            "{fault:?} was not caught by '{check}': {:?}",
            report.failures()
        );
    }
}
