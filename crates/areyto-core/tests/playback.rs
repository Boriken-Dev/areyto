//! How an item is given to a client, by table: pictures, sound, films, books, comics, captures and a mock type, each
//! against what a client says it takes.

use areyto_api::guatiao::Map;
use areyto_api::playback::{Limits, PlaybackAsk, Take, TrackChoice, how, prefer, seek};
use areyto_api::shape::{self, SequenceShape, Shape, StreamShape, Track, detail};
use areyto_core::Item;
use areyto_core::playback::{
    Chosen, Serve, Way, Ways, chosen_tracks, codec_takes, format_takes, plan,
};

fn track(kind: &str, codecs: &str, more: &[(&str, u64)]) -> Track {
    let mut map = Map::new();
    map.set(detail::CODECS, codecs);
    for (key, value) in more {
        map.set(key, *value);
    }
    Track {
        kind: kind.to_string(),
        detail: map,
        ..Track::default()
    }
}

fn stream(format: &str, tracks: Vec<Track>) -> Item {
    Item {
        format: Some(format.to_string()),
        shape: Shape {
            stream: Some(StreamShape {
                tracks,
                clock: shape::clock::MEDIA.to_string(),
                duration_ms: Some(60_000),
                ..StreamShape::default()
            }),
            ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
        },
        ..Item::new("i", "t", "k", Shape::default())
    }
}

fn sequence(format: &str, unit: &str, layout: &str) -> Item {
    Item {
        format: Some(format.to_string()),
        shape: Shape {
            sequence: Some(SequenceShape {
                unit: unit.to_string(),
                layout: layout.to_string(),
                count: Some(12),
                ..SequenceShape::default()
            }),
            ..Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE)
        },
        ..Item::new("i", "t", "k", Shape::default())
    }
}

fn film() -> Item {
    stream(
        "video/x-matroska",
        vec![
            track("video", "avc1.640028", &[("width", 1920), ("height", 1080)]),
            track("audio", "ac-3", &[("channels", 6)]),
            track("audio", "mp4a.40.2", &[("channels", 2)]),
            Track {
                kind: "subtitle".to_string(),
                ..Track::default()
            },
        ],
    )
}

fn mp4() -> Item {
    stream(
        "video/mp4",
        vec![
            track("video", "avc1.64001f", &[("width", 1280), ("height", 720)]),
            track("audio", "mp4a.40.2", &[("channels", 2)]),
        ],
    )
}

fn song() -> Item {
    stream(
        "audio/flac",
        vec![track("audio", "flac", &[("channels", 2)])],
    )
}

fn picture() -> Item {
    let mut item = Item::new(
        "p",
        "t",
        "k",
        Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
    );
    item.format = Some("image/jpeg".to_string());
    item
}

fn book() -> Item {
    sequence(
        "application/epub+zip",
        shape::unit::SECTION,
        shape::layout::REFLOWABLE,
    )
}

fn comic() -> Item {
    sequence(
        "application/vnd.comicbook+zip",
        shape::unit::PAGE,
        shape::layout::FIXED,
    )
}

fn capture() -> Item {
    let mut packets = Track {
        kind: shape::track::PACKETS.to_string(),
        ..Track::default()
    };
    packets.detail.set("link_type", 1_u64);
    stream("application/vnd.tcpdump.pcap", vec![packets])
}

fn mock() -> Item {
    sequence("text/x-mock", shape::unit::PAGE, shape::layout::FIXED)
}

/// What the item's types answer units of, as the providers say.
const UNITS: [&str; 7] = [
    "application/epub+zip",
    "application/vnd.comicbook+zip",
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "text/x-mock",
];

fn units() -> Vec<String> {
    UNITS.map(String::from).to_vec()
}

fn takes(formats: &[&str]) -> PlaybackAsk {
    PlaybackAsk {
        takes: formats
            .iter()
            .map(|f| Take {
                format: f.to_string(),
                ..Take::default()
            })
            .collect(),
        ..PlaybackAsk::default()
    }
}

/// The choices as `(how, format, takes)`, in order.
fn choices(item: &Item, ask: &PlaybackAsk) -> Vec<(String, String, bool)> {
    plan(item, ask, &units(), &Ways::default())
        .expect("a plan")
        .choices
        .into_iter()
        .map(|c| (c.choice.how, c.choice.format, c.choice.takes))
        .collect()
}

fn c(how: &str, format: &str, takes: bool) -> (String, String, bool) {
    (how.to_string(), format.to_string(), takes)
}

const MKV: &str = "video/x-matroska; codecs=\"avc1.640028,ac-3\"";
const BROWSER: [&str; 6] = [
    "video/mp4; codecs=\"avc1.640033,mp4a.40.2,opus\"",
    "video/webm; codecs=\"vp9,opus\"",
    "audio/flac",
    "image/*",
    "text/html",
    "audio/mpeg",
];

#[test]
fn codecs_and_formats_are_matched_by_table() {
    for (take, codec, plays) in [
        ("avc1.640028", "avc1.640028", true),
        ("avc1.640033", "avc1.640028", true),
        ("avc1.64001f", "avc1.640028", false),
        ("avc1.4d4028", "avc1.640028", false),
        ("avc1", "avc1.640028", true),
        ("AVC1.640028", "avc1.640028", true),
        ("hvc1.1.6.L93.B0", "hev1.1.6.L93.B0", false),
        ("mp4a.40.2", "mp4a.40.2", true),
        ("mp4a.40.2", "mp4a.40.5", false),
        ("mp4a", "mp4a.40.2", true),
        ("opus", "opus", true),
        ("ac-3", "ec-3", false),
    ] {
        assert_eq!(codec_takes(take, codec), plays, "{take} plays {codec}");
    }
    for (take, format, plays) in [
        ("video/x-matroska", MKV, true),
        ("video/x-matroska; codecs=\"avc1.640028,ac-3\"", MKV, true),
        (
            "video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\"",
            MKV,
            false,
        ),
        ("video/mp4; codecs=\"avc1.640028,ac-3\"", MKV, false),
        ("video/*", MKV, true),
        ("video/mp4; codecs=\"avc1\"", "video/mp4", false),
        ("image/*", "image/jpeg", true),
        ("IMAGE/JPEG", "image/jpeg", true),
        ("*", "application/vnd.tcpdump.pcap", true),
        ("audio/flac", "audio/flac; codecs=\"flac\"", true),
    ] {
        assert_eq!(format_takes(take, format), plays, "{take} plays {format}");
    }
}

/// A row of the table: what it is, the item, what is asked, and the choices expected as (how, format, taken).
type Row = (&'static str, Item, PlaybackAsk, Vec<(String, String, bool)>);

#[test]
fn the_original_is_always_a_choice_and_what_fits_comes_first() {
    let browser = takes(&BROWSER);
    let table: Vec<Row> = vec![
        (
            "a Matroska film with AC-3 sound: nothing taken",
            film(),
            browser.clone(),
            vec![c(how::ORIGINAL, MKV, false)],
        ),
        (
            "an MP4 film a browser plays",
            mp4(),
            browser.clone(),
            vec![c(
                how::ORIGINAL,
                "video/mp4; codecs=\"avc1.64001f,mp4a.40.2\"",
                true,
            )],
        ),
        (
            "a FLAC song",
            song(),
            browser.clone(),
            vec![c(how::ORIGINAL, "audio/flac; codecs=\"flac\"", true)],
        ),
        (
            "a JPEG picture a browser draws: no other choice",
            picture(),
            browser.clone(),
            vec![c(how::ORIGINAL, "image/jpeg", true)],
        ),
        (
            "a book: its sections",
            book(),
            browser.clone(),
            vec![
                c(how::CONTAINER, "application/xhtml+xml", true),
                c(how::ORIGINAL, "application/epub+zip", false),
            ],
        ),
        (
            "a comic: its pages",
            comic(),
            browser.clone(),
            vec![
                c(how::CONTAINER, "image/jpeg", true),
                c(how::ORIGINAL, "application/vnd.comicbook+zip", false),
            ],
        ),
        (
            "a capture, to a tool that takes it",
            capture(),
            takes(&["application/vnd.tcpdump.pcap"]),
            vec![c(how::ORIGINAL, "application/vnd.tcpdump.pcap", true)],
        ),
        (
            "a capture, to a browser",
            capture(),
            browser.clone(),
            vec![c(how::ORIGINAL, "application/vnd.tcpdump.pcap", false)],
        ),
        (
            "a mock type's pages, by its shape and units alone",
            mock(),
            takes(&["image/png"]),
            vec![
                c(how::CONTAINER, "image/png", true),
                c(how::ORIGINAL, "text/x-mock", false),
            ],
        ),
        (
            "nothing said: every choice, none taken",
            comic(),
            PlaybackAsk::default(),
            vec![
                c(how::ORIGINAL, "application/vnd.comicbook+zip", false),
                c(how::CONTAINER, "image/jpeg", false),
            ],
        ),
    ];
    for (case, item, ask, wanted) in table {
        assert_eq!(choices(&item, &ask), wanted, "{case}");
    }
}

#[test]
fn a_type_that_answers_no_units_of_a_format_is_offered_none() {
    let mut pdf = comic();
    pdf.format = Some("application/pdf".to_string());
    assert_eq!(
        choices(&pdf, &takes(&["image/*"])),
        vec![c(how::ORIGINAL, "application/pdf", false)]
    );
}

#[test]
fn a_limit_fits_a_picture_and_a_page_and_says_why_an_original_is_not_taken() {
    let mut ask = takes(&["image/webp", "image/jpeg"]);
    ask.limits.max_edge = Some(800);
    let planned = plan(&picture(), &ask, &units(), &Ways::default()).expect("a plan");
    let first = &planned.choices[0];
    assert_eq!(first.choice.how, how::CONVERTED);
    assert_eq!(first.choice.format, "image/webp");
    assert!(first.choice.takes);
    assert_eq!(first.choice.limits.max_edge, Some(800));
    assert_eq!(first.choice.seek, seek::UNITS);
    assert_eq!(
        first.serve,
        Serve::Units {
            edge: Some(800),
            format: Some("image/webp".to_string())
        }
    );
    assert_eq!(planned.choices[1].choice.how, how::ORIGINAL);
    assert!(
        planned.choices[1].choice.takes,
        "a picture of unknown size is taken, after one known to fit"
    );

    let mut film_ask = takes(&["video/x-matroska"]);
    film_ask.limits.max_width = Some(1280);
    let planned = plan(&film(), &film_ask, &units(), &Ways::default()).expect("a plan");
    assert!(!planned.choices[0].choice.takes);
    let why = planned.why.expect("why");
    assert!(
        why.contains("1920 pixels wide, over max_width 1280"),
        "{why}"
    );
    assert_eq!(planned.choices[0].choice.limits.max_width, Some(1920));
    assert_eq!(planned.choices[0].choice.seek, seek::RANGE);

    let per_take = PlaybackAsk {
        takes: vec![Take {
            format: "image/png".to_string(),
            limits: Limits {
                max_edge: Some(300),
                ..Limits::default()
            },
        }],
        ..PlaybackAsk::default()
    };
    let planned = plan(&comic(), &per_take, &units(), &Ways::default()).expect("a plan");
    assert_eq!(planned.choices[0].choice.how, how::CONVERTED);
    assert_eq!(
        planned.choices[0].serve,
        Serve::Units {
            edge: Some(300),
            format: Some("image/png".to_string())
        }
    );
}

#[test]
fn why_nothing_fits_is_said_in_words_and_only_when_something_was_asked() {
    let planned = plan(&film(), &takes(&BROWSER), &units(), &Ways::default()).expect("a plan");
    let why = planned.why.expect("why");
    assert!(why.contains(MKV), "{why}");
    assert!(why.contains("none of the formats taken"), "{why}");
    assert!(why.contains("no other format"), "{why}");
    assert_eq!(
        plan(&film(), &PlaybackAsk::default(), &units(), &Ways::default())
            .expect("a plan")
            .why,
        None
    );
    assert_eq!(
        plan(&mp4(), &takes(&BROWSER), &units(), &Ways::default())
            .expect("a plan")
            .why,
        None
    );
}

#[test]
fn tracks_and_preference_change_what_is_matched_and_in_what_order() {
    let mut ask = takes(&["video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\""]);
    assert!(!choices(&film(), &ask)[0].2, "the default sound is AC-3");
    ask.tracks = TrackChoice {
        sound: Some(1),
        ..TrackChoice::default()
    };
    let chosen = plan(&film(), &ask, &units(), &Ways::default()).expect("a plan");
    assert_eq!(
        chosen.item.format.as_deref(),
        Some("video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\"")
    );
    assert!(chosen.choices[0].choice.takes);
    assert_eq!(chosen.choices[0].choice.limits.max_channels, Some(2));
    ask.tracks.sound = Some(2);
    let refused = plan(&film(), &ask, &units(), &Ways::default()).expect_err("two sound tracks");
    assert!(
        refused.to_string().contains("no sound track 2"),
        "{refused}"
    );
    ask.tracks = TrackChoice {
        text: Some(1),
        ..TrackChoice::default()
    };
    assert!(
        plan(&film(), &ask, &units(), &Ways::default()).is_err(),
        "one text track"
    );

    let mut original = takes(&BROWSER);
    original.prefer = Some(prefer::ORIGINAL.to_string());
    assert_eq!(choices(&comic(), &original)[0].0, how::ORIGINAL);
    original.prefer = Some("fastest".to_string());
    assert!(plan(&comic(), &original, &units(), &Ways::default()).is_err());
}

#[test]
fn the_item_is_described_as_the_client_sees_it() {
    let planned =
        plan(&film(), &PlaybackAsk::default(), &units(), &Ways::default()).expect("a plan");
    assert_eq!(planned.item.format.as_deref(), Some(MKV));
    assert_eq!(planned.item.structure, "stream");
    assert_eq!(planned.item.tracks.len(), 4);
    assert_eq!(planned.item.duration_ms, Some(60_000));
    assert_eq!(
        plan(&book(), &PlaybackAsk::default(), &units(), &Ways::default())
            .expect("a plan")
            .item
            .units,
        Some(12)
    );
}

/// Ways a node might say it has for [`film`]: the format is one a client takes or not, whatever it is called.
fn ways() -> Ways {
    let way = |id: &str, how: &str, codecs: &str, channels: u32| Way {
        id: id.to_string(),
        how: how.to_string(),
        format: format!("application/x-parts; codecs=\"{codecs}\""),
        changes: vec![format!("made as {id}")],
        limits: Limits {
            max_width: Some(1920),
            max_height: Some(1080),
            max_edge: Some(1920),
            max_channels: Some(channels),
            ..Limits::default()
        },
        sizes: Vec::new(),
        last: false,
    };
    Ways {
        ways: vec![
            way("same", how::CONTAINER, "avc1.640028,ac-3", 6),
            way("sound", how::CONVERTED, "avc1.640028,mp4a.40.2", 2),
            Way {
                last: true,
                ..way("both", how::CONVERTED, "avc1.64002a,mp4a.40.2", 2)
            },
        ],
        why: None,
        rate_kbps: Some(9_000),
    }
}

fn made(item: &Item, ask: &PlaybackAsk, ways: &Ways) -> Vec<String> {
    plan(item, ask, &units(), ways)
        .expect("a plan")
        .choices
        .into_iter()
        .map(|planned| match planned.serve {
            Serve::Way(id) => {
                assert_eq!(planned.choice.seek, seek::TIME);
                id
            }
            _ => planned.choice.how,
        })
        .collect()
}

#[test]
fn what_the_node_can_make_is_offered_cheapest_first_when_it_is_taken() {
    let browser = takes(&["application/x-parts; codecs=\"avc1.640028,mp4a.40.2\""]);
    assert_eq!(made(&film(), &browser, &ways()), ["sound", "original"]);
    let set = takes(&["application/x-parts; codecs=\"avc1.640028,mp4a.40.2,ac-3\""]);
    assert_eq!(made(&film(), &set, &ways()), ["same", "sound", "original"]);
    // Nothing said: every way but the last resort, unmarked, after the original.
    assert_eq!(
        made(&film(), &PlaybackAsk::default(), &ways()),
        ["original", "same", "sound"]
    );
    // What is taken as it is comes first.
    let anything = takes(&["video/*", "application/x-parts"]);
    assert_eq!(made(&film(), &anything, &ways())[0], "original");
    let newer = takes(&["application/x-parts; codecs=\"avc1.64002a,mp4a.40.2\""]);
    let mut finer = ways();
    finer.ways[1].format = "application/x-parts; codecs=\"avc1.640033,mp4a.40.2\"".to_string();
    assert_eq!(
        made(&film(), &newer, &finer),
        ["both", "original"],
        "the last resort when nothing before it is taken"
    );
}

#[test]
fn a_limit_a_way_does_not_meet_leaves_it_out() {
    let mut ask = takes(&["video/*", "application/x-parts"]);
    ask.limits.max_channels = Some(2);
    assert_eq!(made(&film(), &ask, &ways()), ["sound", "original"]);
    let mut ask = takes(&["video/*", "application/x-parts"]);
    ask.limits.max_rate_kbps = Some(5_000);
    let planned = plan(&film(), &ask, &units(), &ways()).expect("a plan");
    let original = planned
        .choices
        .iter()
        .find(|c| c.serve == Serve::Bytes)
        .expect("the original");
    assert!(!original.choice.takes, "9,000 kilobits a second");
}

#[test]
fn why_a_node_makes_nothing_is_said_after_why_the_original_is_not_taken() {
    let none = Ways {
        why: Some("nothing is known of its tracks".to_string()),
        ..Ways::default()
    };
    let why = plan(&film(), &takes(&BROWSER), &units(), &none)
        .expect("a plan")
        .why
        .expect("why");
    assert!(why.ends_with("; nothing is known of its tracks"), "{why}");
}

#[test]
fn a_track_asked_for_by_number_prefers_what_has_it() {
    let mut ask = takes(&["video/*", "application/x-parts"]);
    assert_eq!(
        chosen_tracks(&film(), &ask.tracks).expect("tracks"),
        Chosen {
            picture: Some(0),
            sound: Some(0)
        }
    );
    ask.tracks.sound = Some(1);
    assert_eq!(
        chosen_tracks(&film(), &ask.tracks).expect("tracks").sound,
        Some(1)
    );
    // The original taken would be played with its default sound.
    assert_eq!(made(&film(), &ask, &ways()), ["same", "sound", "original"]);
    ask.prefer = Some(prefer::ORIGINAL.to_string());
    assert_eq!(made(&film(), &ask, &ways())[0], "original");
    ask.tracks.sound = Some(7);
    assert!(chosen_tracks(&film(), &ask.tracks).is_err());
}
