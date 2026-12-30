//! What is offered of a film: how what is asked is matched, in what order, and why there is nothing.

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::cibucan::outlet::OutletInfo;
use areyto_api::cibucan::{Edges, Open, Run, Signal, Step};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::output::{
    Engine, Lent, Next, Offer, Offers, OutputAsk, OutputItem, OutputTake,
};
use areyto_api::playback::{how, limit};
use areyto_api::shape::{self, Shape, StreamShape, Track, detail};
use areyto_api::testing::mocks::MockLent;
use areyto_api::{ByteStream, error};
use areyto_content_streams::testing::{Film, Films, begun};
use areyto_content_streams::{Settings, Size, listing, make, offers};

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
                piece_format: None,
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
fn a_large_picture_is_encoded_no_larger_than_a_node_without_hardware_can() {
    let of = |width: u64, height: u64, sizes: Vec<Size>| {
        let mut film = item();
        let stream = film.shape.stream.as_mut().expect("a stream");
        stream.tracks[0] = track(
            shape::track::VIDEO,
            "hevc",
            "hvc1.2.4.L153",
            &[(detail::WIDTH, width), (detail::HEIGHT, height)],
        );
        // Its few bytes said to be of one second, so that it takes more than the small size.
        stream.duration_ms = Some(1_000);
        let settings = Settings {
            sizes,
            ..Settings::default()
        };
        let ask = takes(&[&playlist("avc1.640034,mp4a.40.2")]);
        let found = offers("video", &settings, film, ask, node(&ready(), true)).expect("offers");
        let first = found.offers.first().expect("an offer").clone();
        let sides = [limit::MAX_WIDTH, limit::MAX_HEIGHT].map(|side| measure(&first, side));
        (sides, first)
    };
    for (width, height, sides) in [
        (3840, 2160, [Some(1920), Some(1080)]),
        (2160, 3840, [Some(1080), Some(1920)]),
        (1920, 1080, [Some(1920), Some(1080)]),
    ] {
        assert_eq!(of(width, height, Vec::new()).0, sides, "{width}x{height}");
    }
    // The smaller sizes are in its playlist still.
    let small = Size {
        name: "480p".to_string(),
        height: 480,
        rate_kbps: 20,
    };
    let (sides, offer) = of(3840, 2160, vec![small]);
    assert_eq!(sides, [Some(1920), Some(1080)]);
    assert!(offer.key.contains(".sizes."), "{}", offer.key);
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
fn an_index_kept_under_the_old_name_does_not_make_a_matroska_file_an_mp4() {
    let whole = minute().matroska();
    let lent = lent_of(whole.clone());
    // Its kind (an MP4), the file's size, its length and its one place to begin at.
    let mut old = vec![1];
    let numbers = [whole.len() as u64, 60_000, 0];
    old.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    node(&lent, true)
        .remember("stream-index-1", &old)
        .expect("kept");
    listed(&lent, HANDED_ON);
    let kept = lent.kept();
    let read = kept
        .get("stream-index-2")
        .expect("read from the file again");
    assert_eq!(read.first(), Some(&0), "a Matroska file's");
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

// ---- A film that is cut short or odd ----

const HANDED_ON: &str = "avc1.640028,mp4a.40.2,ac-3";

fn minute() -> Film {
    let mut film = Film::common(60_000);
    film.sounds.push(("A_AAC", 2));
    film
}

fn lent_of(bytes: Vec<u8>) -> MockLent {
    MockLent::new(bytes).with_step("films", Arc::new(Films))
}

/// The first offer of `lent`'s film to a player of `codecs`, and the one rendition it lists with its pieces.
fn listed(lent: &MockLent, codecs: &str) -> (Offer, String, usize) {
    let found = asked(item(), takes(&[&playlist(codecs)]), lent).expect("offers");
    let offer = found
        .offers
        .first()
        .unwrap_or_else(|| panic!("{:?}", found.why))
        .clone();
    let mut list = listing(
        "video",
        &Settings::default(),
        item(),
        &offer.key,
        node(lent, true),
    )
    .expect("a listing");
    let rendition = list.item().expect("renditions").renditions[0].id.clone();
    let pieces = list.pieces(&rendition).expect("pieces").pieces.len();
    (offer, rendition, pieces)
}

/// The pieces of a making from `first` on, and why it failed where it did. A making that never ends fails the test.
fn making(
    lent: &MockLent,
    offer: &Offer,
    rendition: &str,
    first: u64,
) -> (Vec<Vec<u8>>, Option<String>) {
    let mut making = make(
        "video",
        &Settings::default(),
        item(),
        (&offer.key, rendition, first),
        node(lent, true),
        areyto_api::cibucan::flow::signal(|| {}),
    )
    .expect("a making");
    let mut pieces = Vec::new();
    for _ in 0..100_000 {
        match making.next() {
            Ok(Next::Piece { bytes, .. }) => pieces.push(bytes.as_ref().to_vec()),
            Ok(Next::Start { .. } | Next::Wait) => {}
            Ok(Next::Ended) => return (pieces, None),
            Err(why) => return (pieces, Some(why.to_string())),
        }
    }
    panic!("a making that does not end");
}

/// The times of the pictures in every piece of a making.
fn pictures(pieces: &[Vec<u8>]) -> Vec<u64> {
    begun(&pieces.concat(), true)
}

/// `bytes` with the segment information's writer's name turned into an empty space.
fn nameless(mut bytes: Vec<u8>) -> Vec<u8> {
    let at = bytes
        .windows(2)
        .position(|w| w == [0x4d, 0x80])
        .expect("a muxing app");
    // The id, a size of eight bytes and "test" become a void element as long.
    bytes[at..at + 2].copy_from_slice(&[0xec, 0x01]);
    bytes[at + 2..at + 9].copy_from_slice(&[0, 0, 0, 0, 0, 0, 5]);
    bytes
}

#[test]
fn a_film_cut_in_its_cues_or_with_no_writer_named_plays_as_the_whole_one() {
    let film = minute();
    let whole = film.matroska();
    let lent = lent_of(whole.clone());
    let (offer, _, count) = listed(&lent, HANDED_ON);
    assert_eq!(offer.how, how::CONTAINER);
    for damaged in [whole[..whole.len() - 80].to_vec(), nameless(whole.clone())] {
        let lent = lent_of(damaged);
        // The second reading is by the index the first one kept.
        for _ in 0..2 {
            let (offer, rendition, pieces) = listed(&lent, HANDED_ON);
            assert_eq!(offer.how, how::CONTAINER, "its picture handed on");
            // The cues that were lost were the last places it could be begun at.
            assert!(count - pieces <= 1, "{pieces} of {count}");
            let (made, failed) = making(&lent, &offer, &rendition, 0);
            assert_eq!(failed, None);
            assert_eq!(made.len(), pieces);
            assert_eq!(pictures(&made), film.times());
            let (late, failed) = making(&lent, &offer, &rendition, pieces as u64 / 2);
            assert_eq!(failed, None);
            assert!(film.times().ends_with(&pictures(&late)));
        }
    }
}

#[test]
fn a_film_cut_in_its_clusters_plays_to_where_it_ends_and_says_so_past_it() {
    let film = minute();
    let whole = film.matroska();
    let taken = "avc1.640028,mp4a.40.2";
    let cut = &whole[..whole.len() / 4];
    let lent = lent_of(cut.to_vec());
    let (offer, rendition, count) = listed(&lent, taken);
    assert_eq!(count, 30, "the length it says");
    let (made, failed) = making(&lent, &offer, &rendition, 0);
    let failed = failed.expect("the rest is not there");
    assert!(failed.contains("before the item does"), "{failed}");
    let shown = pictures(&made);
    assert!(film.times().starts_with(&shown));
    // Every picture whose block stands whole, the last of which may be cut itself.
    let begun = cut.windows(4).filter(|w| *w == [0, 0, 1, 0xe0]).count();
    assert!(
        (begun - 1..=begun).contains(&shown.len()) && (20..40).contains(&begun),
        "{} of {begun}",
        shown.len()
    );
    // A piece begun past the end.
    let (_, failed) = making(&lent, &offer, &rendition, 10);
    let failed = failed.expect("nothing is there");
    assert!(failed.contains("before the item does"), "{failed}");
}

#[test]
fn a_film_cut_anywhere_near_a_cluster_is_answered_and_never_spins() {
    let film = minute();
    let whole = film.matroska();
    let cluster = [0x1f, 0x43, 0xb6, 0x75];
    let at: Vec<usize> = (0..whole.len() - 4)
        .filter(|at| whole[*at..].starts_with(&cluster))
        .collect();
    let middle = at[at.len() / 2];
    // In the cluster's id, its size, its time, a block's header and a block.
    for past in [0, 2, 7, 13, 15, 24, 31, 34, 2_000] {
        let lent = lent_of(whole[..middle + past].to_vec());
        let found =
            asked(item(), takes(&[&playlist("avc1.640028,mp4a.40.2")]), &lent).expect("offers");
        if found.offers.is_empty() {
            assert!(!found.why.is_empty(), "{past}");
            continue;
        }
        let (offer, rendition, pieces) = listed(&lent, "avc1.640028,mp4a.40.2");
        // The pieces just before the cut are there.
        let near = film.keys_ms[at.len() / 2] / 2_000 - 2;
        let (made, _) = making(&lent, &offer, &rendition, near);
        assert!(!pictures(&made).is_empty(), "{past}");
        for first in [0, pieces as u64 / 2, pieces as u64 - 1] {
            let (made, _) = making(&lent, &offer, &rendition, first);
            assert!(film.times().contains(pictures(&made).first().unwrap_or(&0)));
        }
    }
}
