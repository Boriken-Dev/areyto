//! One picture of a film: which run makes it, for the whole and for a stretch, and what is refused.

extern crate alloc;

use alloc::sync::Arc;
use std::sync::Mutex;

use areyto_api::cibucan::kinds::{moved, readiness};
use areyto_api::cibucan::unit::{Batch, unit_of_vec};
use areyto_api::cibucan::{Edge, Edges, Flow, Open, Run, Signal, Step, into_run};
use areyto_api::facets::Selector;
use areyto_api::guatiao::Map;
use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{Offers, OutputAsk, OutputItem, OutputTake, Wanted, given};
use areyto_api::shape::{self, Shape, StreamShape, Track};
use areyto_api::testing::mocks::MockLent;
use areyto_api::testing::read_all;
use areyto_api::{error, formats};
use areyto_content_streams::stills;
use areyto_content_streams::testing::Film;

/// An engine whose still is what it was asked, in words; it ends once it has some of the film.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Step, crate = ::areyto_api::guatiao, id = "test_stills", name = "Test stills")]
struct Stills(Arc<Mutex<Vec<Open>>>);

impl Step for Stills {
    fn edges(&self) -> Result<Edges, ProviderError> {
        let named = |name: &str| Edge {
            name: name.to_string(),
            ..Edge::default()
        };
        Ok(Edges {
            step: "test stills".to_string(),
            edges: ["split", "decode", "filter.picture", "still.image/jpeg"]
                .map(named)
                .to_vec(),
            why: None,
        })
    }

    fn open(&self, open: Open, _: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError> {
        self.0.lock().expect("the runs").push(open);
        Ok(into_run(Drawing::default()))
    }
}

#[derive(Default)]
struct Drawing {
    fed: bool,
    given: bool,
}

impl Flow for Drawing {
    fn poll(&mut self) -> u32 {
        readiness::ROOM | readiness::OUTPUT
    }

    fn offer(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        if self.fed {
            return Ok(moved::FULL);
        }
        self.fed = units.take(0).is_some();
        Ok(u64::from(self.fed))
    }

    fn pull(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        if self.given {
            return Ok(moved::ENDED);
        }
        if !self.fed {
            return Ok(0);
        }
        self.given = units.put_at(0, unit_of_vec(b"a jpeg".to_vec())).is_ok();
        Ok(u64::from(self.given))
    }

    fn end(&mut self, _: u32) -> Result<(), ProviderError> {
        Ok(())
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, _: u32) -> Result<Map, ProviderError> {
        Ok(Map::new())
    }

    fn cancel(&mut self) {}
}

/// Two minutes, a key frame every two seconds.
fn item() -> OutputItem {
    let mut shape = Shape::new(shape::temporality::RECORDED, shape::structure::STREAM);
    shape.stream = Some(StreamShape {
        tracks: vec![Track {
            kind: shape::track::VIDEO.to_string(),
            format: None,
            codec: Some("h264".to_string()),
            detail: Map::new(),
        }],
        duration_ms: Some(120_000),
        ..StreamShape::default()
    });
    OutputItem {
        id: "a-film".to_string(),
        content_type: "video".to_string(),
        item_kind: "movie".to_string(),
        format: Some("video/x-matroska".to_string()),
        shape,
        ..OutputItem::default()
    }
}

fn ask(selector: Option<Selector>, edge: Option<u32>) -> OutputAsk {
    let mut ask = OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: formats::JPEG.to_string(),
            limits: Map::new(),
        }],
        selector,
        ..OutputAsk::default()
    };
    if let Some(edge) = edge {
        ask.limits.set("max_edge", edge);
    }
    ask
}

fn offered(ask: OutputAsk, lent: &MockLent) -> Result<Offers, ProviderError> {
    stills::offers("video", item(), ask, lent.lend())
}

/// The still of `ask`, and how the engine was asked for it: the milliseconds from the first picture it is shown, how
/// long it looks, and the longer side.
fn drawn(ask: OutputAsk) -> (u64, u64, u32) {
    let engine = Stills::default();
    let lent = MockLent::new(Film::common(120_000).matroska())
        .with_step("stills", Arc::new(engine.clone()));
    let offers = offered(ask, &lent).expect("offers");
    let [offer] = &offers.offers[..] else {
        panic!("{offers:?}")
    };
    assert_eq!(offer.format, formats::JPEG);
    assert_eq!((offer.given.as_str(), offer.units), (given::UNITS, Some(1)));
    assert!(offer.played);
    // A key alone names it again.
    let named = OutputAsk {
        key: Some(offer.key.clone()),
        ..OutputAsk::default()
    };
    assert_eq!(
        offered(named, &lent).expect("offers").offers[0].key,
        offer.key
    );
    let wanted = Wanted {
        key: offer.key.clone(),
        unit: Some(0),
        ..Wanted::default()
    };
    let mut bytes = stills::open("video", item(), wanted, lent.lend()).expect("a still");
    assert_eq!(read_all(&mut *bytes).expect("read"), b"a jpeg");
    let runs = engine.0.lock().expect("the runs");
    let [open] = &runs[..] else {
        panic!("{} runs", runs.len())
    };
    let number = |name: &str| {
        let value = open.options.get(name).expect("an option");
        u64::try_from(value).expect("a number")
    };
    let edge = &open.holds[0][0];
    assert_eq!(edge.property, "width");
    let edge = u32::try_from(&edge.value).expect("pixels");
    (number("after_ms"), number("look_ms"), edge)
}

#[test]
fn a_stretch_is_read_from_the_key_frame_before_it_and_looked_at_to_its_end() {
    assert_eq!(drawn(ask(None, None)), (0, 10_000, 512));
    let from = |start, end| Some(Selector::time(start, end));
    let (after, look, edge) = drawn(ask(from(61_500, Some(90_000)), Some(256)));
    assert!(
        (1..=2_000).contains(&after),
        "{after} ms after what is read"
    );
    assert_eq!((look, edge), (10_000, 256));
    // No further than the stretch, and than the film.
    assert_eq!(drawn(ask(from(60_000, Some(63_000)), None)).1, 3_000);
    assert_eq!(drawn(ask(from(118_000, None), None)).1, 2_000);
}

#[test]
fn what_is_no_stretch_of_the_film_is_refused() {
    let lent = MockLent::new(Film::common(120_000).matroska())
        .with_step("stills", Arc::new(Stills::default()));
    let refused = |selector| offered(ask(Some(selector), None), &lent).expect_err("refused");
    assert!(error::is_unsupported(&refused(Selector::units(0, 3))));
    for (start, end) in [(120_000, None), (500_000, Some(600_000))] {
        let why = refused(Selector::time(start, end));
        assert!(why.message().contains("past the end"), "{why}");
    }
    let wanted = Wanted {
        key: "0.10000.512.0123456789abcdef".to_string(),
        unit: Some(0),
        ..Wanted::default()
    };
    let why = stills::open("video", item(), wanted, lent.lend())
        .map(drop)
        .expect_err("no key of this film");
    assert!(error::is_not_found(&why), "{why}");
}

#[test]
fn without_an_engine_that_makes_one_it_says_so() {
    let lent = MockLent::new(Film::common(120_000).matroska());
    let offers = offered(ask(None, None), &lent).expect("an answer");
    assert!(offers.offers.is_empty());
    assert_eq!(
        offers.why,
        ["this node has no converter that makes a still"]
    );
}
