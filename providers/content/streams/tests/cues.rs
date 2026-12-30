//! Subtitle tracks a stretch at a time: what is offered of them, and what each unit holds.

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use areyto_api::cibucan::{Open, Run, Signal};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, FromValue, Map, Value};
use areyto_api::kinds::output::{
    Engine, Lent, Offer, Offers, OutputAsk, OutputItem, OutputTake, Wanted, given,
};
use areyto_api::shape::{self, Shape, StreamShape, Track, detail};
use areyto_api::testing::mocks::MockLent;
use areyto_api::testing::read_all;
use areyto_api::{ByteStream, error};
use areyto_content_streams::cues::{self, FORMAT, Stretch};
use areyto_content_streams::testing::{Cued, Fault, Film, Said};

/// A mock's loan that counts what is read of the item and how often an engine is run.
#[derive(Clone)]
struct Loan {
    lent: MockLent,
    read: Arc<AtomicU64>,
    runs: Arc<AtomicUsize>,
    /// What a run is refused with, as a node with no place for it answers.
    busy: bool,
}

impl Loan {
    fn new(lent: MockLent) -> Loan {
        Loan {
            lent: lent.with_step("cues", Arc::new(Cued::default())),
            read: Arc::default(),
            runs: Arc::default(),
            busy: false,
        }
    }

    fn lend(&self) -> Object<dyn Lent> {
        self.clone().into_object()
    }

    fn read(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }
}

struct Counted {
    stream: Object<dyn ByteStream>,
    read: Arc<AtomicU64>,
}

impl ByteStream for Counted {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let got = self.stream.read(dst)?;
        self.read.fetch_add(got.max(0) as u64, Ordering::Relaxed);
        Ok(got)
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        ByteStream::size(&mut *self.stream)
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.stream.seek(offset)
    }
}

impl Lent for Loan {
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        Ok(Counted {
            stream: self.lent.lend().open(offset)?,
            read: Arc::clone(&self.read),
        }
        .into_object())
    }

    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.lent.lend().beside(name)
    }

    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        self.lent.lend().engines()
    }

    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        if self.busy {
            return Err(error::busy_for(2, "no place"));
        }
        self.runs.fetch_add(1, Ordering::Relaxed);
        self.lent.lend().run(engine, open, wake)
    }

    fn outlets(&mut self) -> Result<Vec<areyto_api::cibucan::outlet::OutletInfo>, ProviderError> {
        Ok(Vec::new())
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        self.lent.lend().recall(name)
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.lent.lend().remember(name, bytes)
    }
}

fn said(codec: &'static str, cues: &[(u64, u64, &str)]) -> Said {
    Said {
        codec,
        cues: cues
            .iter()
            .map(|&(at, lasts, words)| (at, lasts, words.to_string()))
            .collect(),
    }
}

/// Two minutes with a text track whose third line crosses from the first unit into the second, a forced one in
/// Spanish, one of pictures and one no engine here reads.
fn film() -> Film {
    let mut film = Film::common(120_000);
    film.said = vec![
        said(
            "S_TEXT/UTF8",
            &[
                (2_000, 3_000, "one"),
                (12_000, 2_000, "two"),
                (28_000, 5_000, "across"),
                (45_000, 1_000, "four"),
                (95_000, 2_000, "five"),
            ],
        ),
        said("S_TEXT/UTF8", &[(1_000, 1_000, "uno")]),
        said("S_HDMV/PGS", &[(3_000, 1_000, "drawn")]),
        said("S_DVBSUB", &[]),
    ];
    film
}

fn track(codec: &str, detail: &[(&str, Value)]) -> Track {
    let mut map = Map::new();
    for (name, value) in detail {
        map.set(name, value.clone());
    }
    Track {
        kind: shape::track::SUBTITLE.to_string(),
        format: None,
        codec: Some(codec.to_string()),
        detail: map,
    }
}

fn item(duration_ms: u64, subtitles: Vec<Track>, beside: &[&str]) -> OutputItem {
    let mut tracks = vec![Track {
        kind: shape::track::VIDEO.to_string(),
        format: None,
        codec: Some("h264".to_string()),
        detail: Map::new(),
    }];
    tracks.extend(subtitles);
    let mut shape = Shape::new(shape::temporality::RECORDED, shape::structure::STREAM);
    shape.stream = Some(StreamShape {
        tracks,
        duration_ms: Some(duration_ms),
        ..StreamShape::default()
    });
    OutputItem {
        id: "a-film".to_string(),
        content_type: "video".to_string(),
        item_kind: "movie".to_string(),
        format: Some("video/x-matroska".to_string()),
        shape,
        facets: Map::new(),
        beside: beside.iter().map(|name| (*name).to_string()).collect(),
    }
}

fn whole() -> OutputItem {
    item(
        120_000,
        vec![
            track(
                "subrip",
                &[
                    (detail::LANGUAGE, Value::from("eng")),
                    (detail::NAME, Value::from("English")),
                    (detail::DEFAULT, Value::from(true)),
                ],
            ),
            track(
                "subrip",
                &[
                    (detail::LANGUAGE, Value::from("spa")),
                    (detail::FORCED, Value::from(true)),
                ],
            ),
            track("pgs", &[]),
            track("s_dvbsub", &[]),
        ],
        &[],
    )
}

fn offered(item: &OutputItem, loan: &Loan) -> Offers {
    cues::offers("video", item.clone(), OutputAsk::default(), loan.lend()).expect("offers")
}

fn key(offers: &Offers, at: usize) -> String {
    offers.offers[at].key.clone()
}

fn unit(item: &OutputItem, key: &str, unit: u64, loan: &Loan) -> Result<Stretch, ProviderError> {
    let wanted = Wanted {
        key: key.to_string(),
        unit: Some(unit),
        options: Map::new(),
    };
    let mut bytes = cues::open("video", item.clone(), wanted, loan.lend())?;
    Ok(Stretch::of(&read_all(&mut *bytes)?).expect("a stretch"))
}

type Line = (u64, Option<u64>, String);

fn lines(stretch: &Stretch) -> Vec<Line> {
    stretch
        .screens
        .iter()
        .map(|shown| (shown.at_ms, shown.end_ms, shown.screen.text()))
        .collect()
}

fn line(at: u64, end: Option<u64>, words: &str) -> Line {
    (at, end, words.to_string())
}

fn measure<T: FromValue>(offer: &Offer, name: &str) -> Option<T> {
    offer
        .measures
        .get(name)
        .and_then(|value| T::from_value(value).ok())
}

#[test]
fn each_track_that_can_be_read_is_an_offer_by_unit_that_says_what_it_is() {
    let loan = Loan::new(MockLent::new(film().matroska()));
    let offers = offered(&whole(), &loan);
    assert!(offers.original.is_none());
    assert_eq!(offers.offers.len(), 3, "{:?}", offers.why);
    for (at, offer) in offers.offers.iter().enumerate() {
        assert_eq!(offer.format, FORMAT);
        assert_eq!(offer.given, given::UNITS);
        assert_eq!(offer.units, Some(4));
        assert!(!offer.played, "nobody said they take it");
        assert_eq!(measure::<u64>(offer, "track"), Some(at as u64));
        assert!(offer.key.starts_with(&format!("t{at}.")), "{}", offer.key);
    }
    let [english, spanish, pictures] = &offers.offers[..] else {
        unreachable!()
    };
    assert_eq!(measure(english, "language"), Some("eng".to_string()));
    assert_eq!(measure(english, "name"), Some("English".to_string()));
    assert_eq!(measure(english, "default"), Some(true));
    assert_eq!(measure::<bool>(english, "forced"), None);
    assert_eq!(measure(english, "content"), Some("text".to_string()));
    assert_eq!(measure(spanish, "forced"), Some(true));
    assert_eq!(measure(pictures, "content"), Some("pictures".to_string()));
    assert_eq!(
        offers.why,
        ["subtitle track 4: this node's engine does not read s_dvbsub"]
    );
    assert_eq!(loan.runs.load(Ordering::Relaxed), 0);

    let ask = OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: FORMAT.to_string(),
            limits: Map::new(),
        }],
        ..OutputAsk::default()
    };
    let taken = cues::offers("video", whole(), ask, loan.lend()).expect("offers");
    assert!(taken.offers.iter().all(|offer| offer.played));
    assert_eq!(key(&taken, 0), key(&offers, 0));

    let other = cues::offers("audio", whole(), OutputAsk::default(), loan.lend()).expect("offers");
    assert!(other.offers.is_empty() && other.why.is_empty());
}

#[test]
fn units_hold_each_thing_said_once_but_what_shows_across_a_border() {
    let film = film().matroska();
    let item = whole();
    let loan = Loan::new(MockLent::new(film.clone()));
    let english = key(&offered(&item, &loan), 0);
    let wanted = [
        vec![
            line(2_000, Some(5_000), "one"),
            line(5_000, None, ""),
            line(12_000, Some(14_000), "two"),
            line(14_000, None, ""),
            line(28_000, Some(33_000), "across"),
        ],
        vec![
            line(28_000, Some(33_000), "across"),
            line(33_000, None, ""),
            line(45_000, Some(46_000), "four"),
            line(46_000, None, ""),
        ],
        Vec::new(),
        vec![line(95_000, Some(97_000), "five"), line(97_000, None, "")],
    ];
    // Each the same whatever was asked before it.
    for order in [[0, 1, 2, 3], [3, 1, 0, 2], [2, 0, 3, 1]] {
        let loan = Loan::new(MockLent::new(film.clone()));
        for at in order {
            let stretch = unit(&item, &english, at, &loan).expect("a unit");
            assert_eq!(stretch.from_ms, at * 30_000);
            assert_eq!(stretch.to_ms, (at + 1) * 30_000);
            assert_eq!(lines(&stretch), wanted[at as usize], "unit {at}");
        }
    }
}

#[test]
fn a_film_cut_in_its_cues_gives_the_units_of_the_whole_one() {
    let film = film().matroska();
    let item = whole();
    let units = |bytes: &[u8]| {
        let loan = Loan::new(MockLent::new(bytes.to_vec()));
        let offers = offered(&item, &loan);
        assert_eq!(offers.offers.len(), 3, "{:?}", offers.why);
        let english = key(&offers, 0);
        [0, 1, 3].map(|at| lines(&unit(&item, &english, at, &loan).expect("a unit")))
    };
    assert_eq!(units(&film[..film.len() - 80]), units(&film));
}

#[test]
fn a_unit_made_once_is_answered_again_without_an_engine() {
    let loan = Loan::new(MockLent::new(film().matroska()));
    let item = whole();
    let english = key(&offered(&item, &loan), 0);
    let first = unit(&item, &english, 1, &loan).expect("made");
    assert_eq!(loan.runs.load(Ordering::Relaxed), 1);
    let read = loan.read();
    let again = unit(&item, &english, 1, &loan).expect("kept");
    assert_eq!(again, first);
    assert_eq!(loan.runs.load(Ordering::Relaxed), 1);
    assert_eq!(loan.read(), read, "nothing of the film is read again");
}

#[test]
fn a_stretch_of_silence_is_empty_and_reads_no_more_than_around_it() {
    let mut long = Film::common(600_000);
    long.said = vec![said(
        "S_TEXT/UTF8",
        &[(1_000, 1_000, "first"), (590_000, 1_000, "last")],
    )];
    let bytes = long.matroska();
    let item = item(600_000, vec![track("subrip", &[])], &[]);
    let loan = Loan::new(MockLent::new(bytes.clone()));
    let only = key(&offered(&item, &loan), 0);
    let before = loan.read();
    let stretch = unit(&item, &only, 5, &loan).expect("a unit");
    assert_eq!(stretch.screens, []);
    let read = loan.read() - before;
    // 45 of its 600 seconds, and its head and cues.
    assert!(
        read < bytes.len() as u64 / 8,
        "{read} of {} bytes",
        bytes.len()
    );
}

#[test]
fn the_last_unit_is_shorter_and_there_is_none_past_it() {
    let mut film = Film::common(100_000);
    film.said = vec![said("S_TEXT/UTF8", &[(95_000, 2_000, "five")])];
    let item = item(100_000, vec![track("subrip", &[])], &[]);
    let loan = Loan::new(MockLent::new(film.matroska()));
    let offers = offered(&item, &loan);
    assert_eq!(offers.offers[0].units, Some(4));
    let last = unit(&item, &key(&offers, 0), 3, &loan).expect("the last");
    assert_eq!((last.from_ms, last.to_ms), (90_000, 100_000));
    assert_eq!(lines(&last)[0], line(95_000, Some(97_000), "five"));
    let why = unit(&item, &key(&offers, 0), 4, &loan).expect_err("past it");
    assert!(error::is_not_found(&why), "{why}");
    assert!(
        why.message().contains("there is no unit 4: it has 4"),
        "{why}"
    );
}

#[test]
fn what_cannot_be_read_is_said_in_words() {
    let loan = Loan::new(MockLent::new(film().matroska()));
    let item = whole();
    let offers = offered(&item, &loan);

    // A key of another item's track.
    let mut other = item.clone();
    other.id = "another".to_string();
    let why = unit(&other, &key(&offers, 0), 0, &loan).expect_err("not its key");
    assert!(error::is_not_found(&why), "{why}");

    // A track the catalog lists and the file does not have.
    let mut one = film();
    one.said.truncate(1);
    let lacking = Loan::new(MockLent::new(one.matroska()));
    let why = unit(&item, &key(&offers, 1), 0, &lacking).expect_err("not there");
    assert!(
        why.message()
            .contains("subtitle track 2 could not be read: no text track 1"),
        "{why}"
    );

    // A file that is no film.
    let damaged = Loan::new(MockLent::new(vec![7; 100_000]));
    let nothing = offered(&item, &damaged);
    assert!(nothing.offers.is_empty());
    assert!(
        nothing
            .why
            .iter()
            .any(|why| why.contains("part of the way through")),
        "{:?}",
        nothing.why
    );
    let why = unit(&item, &key(&offers, 0), 0, &damaged).expect_err("damaged");
    assert!(why.message().contains("could not be read"), "{why}");

    // A node with no place for a run says when to come again, and that is what is said.
    let mut busy = Loan::new(MockLent::new(film().matroska()));
    busy.busy = true;
    let why = unit(&item, &key(&offers, 0), 0, &busy).expect_err("busy");
    assert_eq!(error::retry_after(&why), Some(2), "{why}");

    // No engine that reads subtitles.
    let without = MockLent::new(film().matroska());
    let none = cues::offers("video", item, OutputAsk::default(), without.lend()).expect("offers");
    assert!(none.offers.is_empty());
    assert_eq!(
        none.why,
        ["this node has no converter that reads subtitles"]
    );
}

#[test]
fn an_engine_that_gives_without_end_or_says_absurd_times_is_refused() {
    let item = whole();
    let bytes = film().matroska();
    let english = key(&offered(&item, &Loan::new(MockLent::new(bytes.clone()))), 0);
    for (fault, words) in [
        (Fault::Endless, "gives screens without end"),
        (Fault::Absurd, "times that cannot be its film's"),
    ] {
        let mut loan = Loan::new(MockLent::default());
        loan.lent = MockLent::new(bytes.clone()).with_step("cues", Arc::new(Cued(fault)));
        let why = unit(&item, &english, 0, &loan).expect_err(words);
        assert!(why.message().contains(words), "{why}");
    }
}

#[test]
fn a_subtitle_file_beside_the_film_is_offered_with_what_its_name_says() {
    // The stand-in reads the film's form whatever the file is called.
    let mut file = Film::common(40_000);
    file.said = vec![said("S_TEXT/UTF8", &[(31_000, 2_000, "bonjour")])];
    let names = ["Film.fr.forced.sdh.srt", "Film.en.sub"];
    let item = item(120_000, Vec::new(), &names);
    let lent =
        MockLent::new(b"a film that is not read".to_vec()).with_beside(names[0], file.matroska());
    let loan = Loan::new(lent);
    let offers = offered(&item, &loan);
    let [french] = &offers.offers[..] else {
        panic!("{:?}", offers.why)
    };
    assert_eq!(french.beside.as_deref(), Some(names[0]));
    assert_eq!(measure(french, "language"), Some("fr".to_string()));
    assert_eq!(measure(french, "forced"), Some(true));
    assert_eq!(measure(french, "hearing_impaired"), Some(true));
    assert_eq!(measure::<u64>(french, "track"), None);
    assert!(french.key.starts_with("f."), "{}", french.key);
    assert_eq!(
        offers.why,
        ["Film.en.sub: VobSub in files of its own is not read"]
    );

    let stretch = unit(&item, &french.key, 1, &loan).expect("its unit");
    assert_eq!(lines(&stretch)[0], line(31_000, Some(33_000), "bonjour"));
    assert_eq!(loan.read(), 0, "the film itself is not read");

    // Changed, the file is read anew though the film is the same.
    file.said = vec![said("S_TEXT/UTF8", &[(31_000, 2_000, "salut")])];
    let mut changed = loan.clone();
    changed.lent = loan.lent.clone().with_beside(names[0], file.matroska());
    let stretch = unit(&item, &french.key, 1, &changed).expect("its unit");
    assert_eq!(lines(&stretch)[0], line(31_000, Some(33_000), "salut"));

    let large = Loan::new(MockLent::default().with_beside(names[0], vec![0; 16 * 1024 * 1024 + 1]));
    let why = unit(&item, &french.key, 0, &large).expect_err("too large");
    assert!(why.message().contains("at most 16 MiB"), "{why}");
}
