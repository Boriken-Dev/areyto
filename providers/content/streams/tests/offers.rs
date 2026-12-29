//! What is offered of a film: how what is asked is matched, in what order, and why there is nothing.

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::cibucan::outlet::OutletInfo;
use areyto_api::cibucan::{Edges, Open, Run, Signal, Step};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::output::{Engine, Lent, Offer, Offers, OutputAsk, OutputItem, OutputTake};
use areyto_api::playback::{how, limit};
use areyto_api::shape::{self, Shape, StreamShape, Track, detail};
use areyto_api::testing::mocks::MockLent;
use areyto_api::{ByteStream, error};
use areyto_content_streams::testing::{Film, Films};
use areyto_content_streams::{Settings, Size, offers};

/// A node with the test engine and the outlet of playlists, over a mock's loan.
struct Node {
    lent: Object<dyn Lent>,
    outlet: bool,
}

impl Lent for Node {
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.lent.open(offset)
    }

    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.lent.beside(name)
    }

    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        self.lent.engines()
    }

    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        self.lent.run(engine, open, wake)
    }

    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(match self.outlet {
            true => vec![OutletInfo {
                id: "cibucan_hls".to_string(),
                format: PLAYLIST.to_string(),
                entry: "index.m3u8".to_string(),
                takes: vec!["video/mp2t".to_string()],
                whole: true,
                ..OutletInfo::default()
            }],
            false => Vec::new(),
        })
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        self.lent.recall(name)
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.lent.remember(name, bytes)
    }
}

/// An engine still being asked what it does.
struct Asking;

impl Step for Asking {
    fn edges(&self) -> Result<Edges, ProviderError> {
        Err(error::busy_for(1, "still asked"))
    }

    fn open(&self, _: Open, _: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError> {
        Err(error::busy("still asked"))
    }
}

const PLAYLIST: &str = "application/vnd.apple.mpegurl";
const MKV: &str = "video/x-matroska";

fn track(kind: &str, codec: &str, codecs: &str, more: &[(&str, u64)]) -> Track {
    let mut map = Map::new();
    map.set(detail::CODECS, codecs);
    for (key, value) in more {
        map.set(key, *value);
    }
    Track {
        kind: kind.to_string(),
        codec: Some(codec.to_string()),
        detail: map,
        ..Track::default()
    }
}

/// A film with a 5.1 AC-3 sound, a stereo AAC one and subtitles.
fn item() -> OutputItem {
    let tracks = vec![
        track(
            shape::track::VIDEO,
            "h264",
            "avc1.640028",
            &[(detail::WIDTH, 1920), (detail::HEIGHT, 1080)],
        ),
        track(shape::track::AUDIO, "ac3", "ac-3", &[(detail::CHANNELS, 6)]),
        track(
            shape::track::AUDIO,
            "aac",
            "mp4a.40.2",
            &[(detail::CHANNELS, 2)],
        ),
        Track {
            kind: shape::track::SUBTITLE.to_string(),
            ..Track::default()
        },
    ];
    OutputItem {
        id: "film".to_string(),
        content_type: "video".to_string(),
        item_kind: "movie".to_string(),
        format: Some(MKV.to_string()),
        shape: Shape {
            stream: Some(StreamShape {
                tracks,
                duration_ms: Some(60_000),
                ..StreamShape::default()
            }),
            ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
        },
        facets: Map::new(),
        beside: Vec::new(),
    }
}

fn loan() -> MockLent {
    let mut film = Film::common(60_000);
    film.sounds.push(("A_AAC", 2));
    MockLent::new(film.matroska())
}

fn node(lent: &MockLent, outlet: bool) -> Object<dyn Lent> {
    Node {
        lent: lent.lend(),
        outlet,
    }
    .into_object()
}

fn ready() -> MockLent {
    loan().with_step("films", Arc::new(Films))
}

fn asked(item: OutputItem, ask: OutputAsk, lent: &MockLent) -> Result<Offers, ProviderError> {
    offers("video", &Settings::default(), item, ask, node(lent, true))
}

fn film(ask: OutputAsk) -> Offers {
    asked(item(), ask, &ready()).expect("offers")
}

fn takes(formats: &[&str]) -> OutputAsk {
    OutputAsk {
        takes: formats
            .iter()
            .map(|format| OutputTake {
                format: (*format).to_string(),
                limits: Map::new(),
            })
            .collect(),
        ..OutputAsk::default()
    }
}

fn playlist(codecs: &str) -> String {
    format!("{PLAYLIST}; codecs=\"{codecs}\"")
}

fn measure(offer: &Offer, name: &str) -> Option<u64> {
    use areyto_api::guatiao::FromValue;
    u64::from_value(offer.measures.get(name)?).ok()
}

/// Each offer as how it is made and what it holds.
fn made(offers: &Offers) -> Vec<(String, String)> {
    offers
        .offers
        .iter()
        .map(|offer| (offer.how.clone(), offer.format.clone()))
        .collect()
}

#[test]
fn what_is_taken_is_offered_cheapest_first() {
    let stereo = film(takes(&[&playlist("avc1.640028,mp4a.40.2")]));
    assert_eq!(
        made(&stereo),
        [(
            how::CONVERTED.to_string(),
            "video/mp2t; codecs=\"avc1.640028,mp4a.40.2\"".to_string()
        )],
        "its picture handed on and its sound converted"
    );
    assert!(stereo.offers[0].played);
    assert_eq!(measure(&stereo.offers[0], limit::MAX_CHANNELS), Some(2));

    let both = film(takes(&[&playlist("avc1.640028,mp4a.40.2,ac-3")]));
    assert_eq!(
        both.offers[0].how,
        how::CONTAINER,
        "nothing converted comes first: {:?}",
        made(&both)
    );
    assert_eq!(both.offers[1].how, how::CONVERTED);
}

#[test]
fn a_length_past_any_film_is_no_length_to_plan_by() {
    const DAY_MS: u64 = 86_400_000;
    let lasting = |ms| {
        let mut item = item();
        item.shape.stream.as_mut().expect("a stream").duration_ms = Some(ms);
        asked(item, takes(&[&playlist("avc1.640028,mp4a.40.2")]), &ready()).expect("offers")
    };
    // A file may say anything: 4,000,000,000 frames of 1,000 seconds each would be listed in petabytes.
    for ms in [30 * DAY_MS + 1, 4_000_000_000_000_000, u64::MAX] {
        let found = lasting(ms);
        assert!(found.offers.is_empty(), "{ms}: {:?}", made(&found));
        assert!(
            found
                .why
                .iter()
                .any(|why| why.contains("how long it runs is not known")),
            "{:?}",
            found.why
        );
    }
    assert!(!lasting(29 * DAY_MS).offers.is_empty());
}

#[test]
fn nothing_said_is_every_way_but_the_last_resort_and_none_taken() {
    let found = film(OutputAsk::default());
    assert!(found.offers.len() >= 2, "{:?}", made(&found));
    assert!(found.offers.iter().all(|offer| !offer.played));
    assert_eq!(found.offers[0].how, how::CONTAINER);
    assert!(
        found
            .offers
            .iter()
            .all(|offer| !offer.key.starts_with("v0h264")),
        "{:?}",
        found.offers
    );
    let original = found.original.expect("the original is judged");
    assert!(!original.played);
    assert!(original.differs.is_empty(), "{:?}", original.differs);
    assert_eq!(
        original.format.as_deref(),
        Some("video/x-matroska; codecs=\"avc1.640028,ac-3\"")
    );
}

#[test]
fn the_picture_is_encoded_again_only_when_nothing_takes_it_as_it_is() {
    let main = film(takes(&[&playlist("avc1.4d4028,mp4a.40.2")]));
    assert!(main.offers.is_empty(), "{:?}", made(&main));
    let higher = film(takes(&[&playlist("avc1.640033,mp4a.40.2")]));
    assert!(
        higher.offers.iter().all(|o| !o.key.starts_with("v0h264")),
        "{:?}",
        higher.offers
    );
}

#[test]
fn a_limit_leaves_out_what_does_not_meet_it_and_says_why_of_the_original() {
    let mut ask = takes(&[MKV, PLAYLIST]);
    ask.limits.set(limit::MAX_WIDTH, 1280_u64);
    let found = film(ask);
    let original = found.original.expect("judged");
    assert!(!original.played);
    assert!(
        original
            .differs
            .iter()
            .any(|why| why.contains("1920 pixels wide, over max_width 1280")),
        "{:?}",
        original.differs
    );
    assert_eq!(
        original.measures.get(limit::MAX_WIDTH),
        Some(&1920_u64.into())
    );
    assert!(!found.offers.is_empty());
    for offer in &found.offers {
        assert!(measure(offer, limit::MAX_WIDTH) <= Some(1280), "{offer:?}");
    }

    let mut ask = takes(&[MKV, PLAYLIST]);
    ask.limits.set(limit::MAX_CHANNELS, 2_u64);
    let found = film(ask);
    assert!(!found.original.expect("judged").played, "six channels");
    assert!(!found.offers.is_empty());
    for offer in &found.offers {
        assert_eq!(measure(offer, limit::MAX_CHANNELS), Some(2), "{offer:?}");
    }

    let mut ask = takes(&[MKV]);
    ask.limits.set(limit::MAX_RATE_KBPS, 16_u64);
    let found = film(ask);
    assert!(!found.original.expect("judged").played, "it takes more");
}

#[test]
fn a_track_asked_for_by_number_is_what_is_matched_and_made() {
    let mut ask = takes(&[&format!("{MKV}; codecs=\"avc1.640028,mp4a.40.2\"")]);
    assert!(
        !film(ask.clone()).original.expect("judged").played,
        "the default sound is AC-3"
    );
    ask.tracks.set("sound", 1_u64);
    let original = film(ask.clone()).original.expect("judged");
    assert!(original.played);
    assert_eq!(
        original.differs,
        ["the original begins on its default tracks"]
    );
    assert_eq!(
        original.format.as_deref(),
        Some("video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\"")
    );
    assert_eq!(
        original.measures.get(limit::MAX_CHANNELS),
        Some(&2_u64.into())
    );

    ask.takes = takes(&[&playlist("avc1.640028,mp4a.40.2")]).takes;
    let found = film(ask.clone());
    assert!(found.offers[0].key.contains("a1"), "{:?}", found.offers);

    // What is taken as it is does not stand in for the track asked.
    ask.takes = takes(&[MKV, PLAYLIST]).takes;
    assert!(!film(ask.clone()).offers.is_empty());

    ask.tracks.set("sound", 2_u64);
    let refused = asked(item(), ask.clone(), &ready()).expect_err("two sound tracks");
    assert!(refused.message().contains("no sound track 2"), "{refused}");
    let mut text = OutputAsk::default();
    text.tracks.set("text", 1_u64);
    assert!(asked(item(), text, &ready()).is_err(), "one text track");
}

#[test]
fn why_there_is_nothing_is_said_in_words() {
    let why = |found: Offers| {
        assert!(found.offers.is_empty(), "{:?}", made(&found));
        assert!(found.original.is_some());
        found.why.join("; ")
    };
    let ask = || takes(&[PLAYLIST]);

    let mut unread = item();
    unread.shape.stream = Some(StreamShape::default());
    let said = why(asked(unread, ask(), &ready()).expect("offers"));
    assert!(said.contains("nothing is known of its tracks"), "{said}");

    let said = why(asked(item(), ask(), &loan()).expect("offers"));
    assert_eq!(said, "this node has no converter");

    let asking = loan().with_step("asking", Arc::new(Asking));
    let said = why(asked(item(), ask(), &asking).expect("offers"));
    assert_eq!(
        said,
        "what this node converts is still being found out; ask again in a moment"
    );

    let found = offers(
        "video",
        &Settings::default(),
        item(),
        ask(),
        node(&ready(), false),
    )
    .expect("offers");
    assert_eq!(
        why(found),
        "this node has no outlet that can hand out these pieces"
    );
}

#[test]
fn a_file_that_cannot_be_cut_is_read_once() {
    let lent = MockLent::new(b"\x1a\x45\xdf\xa3 and nothing after".to_vec())
        .with_step("films", Arc::new(Films));
    for _ in 0..2 {
        let found = asked(item(), takes(&[PLAYLIST]), &lent).expect("offers");
        assert!(found.offers.is_empty());
        assert!(
            found.why.join("; ").contains("cannot be begun"),
            "{:?}",
            found.why
        );
    }
    // One mark in place of an index: that there is none, and the second it was found.
    let kept: Vec<_> = lent.kept().into_values().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].first(), kept[0].len()), (Some(&2), 9));
}

#[test]
fn sizes_are_checked_and_kept_largest_first() {
    let size = |name: &str, height, rate_kbps| Size {
        name: name.to_string(),
        height,
        rate_kbps,
    };
    let settings = |sizes| Settings {
        device: None,
        sizes,
    };
    let ordered = settings(vec![
        size("half", 480, 1_000),
        size("full", 1_080, 6_000),
        size("less", 1_080, 3_000),
    ])
    .in_order()
    .expect("good sizes");
    let names: Vec<_> = ordered.sizes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["full", "less", "half"]);

    for (sizes, named) in [
        (vec![size("half", 480, 1), size("half", 360, 1)], "\"half\""),
        (vec![size("flat", 0, 1)], "height"),
        (vec![size("slow", 480, 0)], "rate_kbps"),
        (vec![size(" ", 480, 1)], "name"),
        (vec![size("two\nlines", 480, 1)], "name"),
    ] {
        let why = settings(sizes).in_order().expect_err(named);
        assert!(why.message().contains(named), "{why}");
    }
}
