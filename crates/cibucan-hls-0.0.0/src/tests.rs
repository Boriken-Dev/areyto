//! Each rule by the text that comes out, and each name by its answer through the outlet's kind.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use cibucan::error;
use cibucan::guatiao::Map;
use cibucan::guatiao::library::ProviderError;
use cibucan::outlet::{
    Answer, Asked, Item, Listing, Making, Outlet, Part, Piece, Pieces, Rendition, Track,
};
use cibucan_media::facts::{self, kind};
use cibucan_media::outlets::Cuts;

use crate::{HlsOutlet, listed, master, playlist};

const TS: &str = "video/mp2t;codecs=\"avc1.64001f,mp4a.40.2\"";
/// 2026-01-01T12:00:00Z.
const ZERO: i64 = 1_767_268_800_000;

fn map(entries: &[(&str, u64)]) -> Map {
    let mut map = Map::new();
    for (name, value) in entries {
        map.set(name, *value);
    }
    map
}

fn said(entries: &[(&str, &str)], numbers: &[(&str, u64)]) -> Map {
    let mut map = map(numbers);
    for (name, value) in entries {
        map.set(name, *value);
    }
    map
}

fn track(of: &str, facts: Map) -> Track {
    Track {
        kind: of.to_string(),
        facts,
    }
}

fn rendition(id: &str, format: &str) -> Rendition {
    Rendition {
        id: id.to_string(),
        format: format.to_string(),
        ..Rendition::default()
    }
}

/// Pictures of a size at a rate, with sound of their own.
fn video(id: &str, width: u64, height: u64, peak: u64) -> Rendition {
    Rendition {
        facts: map(&[
            (facts::PEAK_BIT_RATE, peak),
            (facts::BIT_RATE, peak * 3 / 4),
        ]),
        tracks: vec![
            track(
                kind::PICTURE,
                map(&[
                    (facts::WIDTH, width),
                    (facts::HEIGHT, height),
                    (facts::FRAME_RATE, 29_970),
                ]),
            ),
            track(kind::SOUND, map(&[(facts::CHANNELS, 2)])),
        ],
        ..rendition(id, TS)
    }
}

/// The host's word that every piece is read whole from its own beginning.
fn whole_start(mut rendition: Rendition) -> Rendition {
    rendition.facts.set(facts::WHOLE_START, true);
    rendition
}

/// Pieces of these lengths, one after another from the item's 0.
fn pieces(lengths: &[u64]) -> Pieces {
    let mut start = 0;
    let pieces = lengths
        .iter()
        .zip(0..)
        .map(|(length, number)| {
            let piece = Piece {
                number,
                start_ms: start,
                length_ms: *length,
                ..Piece::default()
            };
            start += length;
            piece
        })
        .collect();
    Pieces {
        pieces,
        ..Pieces::default()
    }
}

fn item(renditions: Vec<Rendition>) -> Item {
    Item {
        renditions,
        ..Item::default()
    }
}

fn live(renditions: Vec<Rendition>) -> Item {
    Item {
        live: true,
        now_unix_ms: Some(ZERO as u64 + 60_000),
        ..item(renditions)
    }
}

/// Every listed rendition of `item` cut as `cut`.
fn all(item: &Item, cut: &Pieces) -> Cuts {
    listed(item)
        .iter()
        .map(|r| (r.id.clone(), cut.clone()))
        .collect()
}

fn part(length_ms: u64, begins: bool) -> Part {
    Part { length_ms, begins }
}

/// Live pieces of 4 s from number 10, each in four parts of which the first is a key, and `made` parts of the next.
fn parted(count: u64, made: usize) -> Pieces {
    let four = || (0..4).map(|at| part(1000, at == 0)).collect::<Vec<_>>();
    let pieces = (0..count)
        .map(|at| Piece {
            number: 10 + at,
            start_ms: 40_000 + at * 4000,
            length_ms: 4000,
            parts: four(),
            ..Piece::default()
        })
        .collect();
    Pieces {
        pieces,
        making: Some(Making {
            number: 10 + count,
            start_ms: 40_000 + count * 4000,
            parts: four().into_iter().take(made).collect(),
            full: made == 4,
            ..Making::default()
        }),
        part_ms: Some(1000),
        even_ms: Some(4000),
        zero_unix_ms: Some(ZERO),
        ..Pieces::default()
    }
}

struct Lent {
    item: Item,
    cuts: Cuts,
}

impl Listing for Lent {
    fn item(&mut self) -> Result<Item, ProviderError> {
        Ok(self.item.clone())
    }

    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError> {
        self.cuts
            .get(rendition)
            .cloned()
            .ok_or_else(|| error::not_found("no such rendition"))
    }
}

fn ask_with(item: &Item, cuts: &Cuts, name: &str, query: Option<&str>) -> Answer {
    let lent = Lent {
        item: item.clone(),
        cuts: cuts.clone(),
    };
    let asked = Asked {
        name: name.to_string(),
        query: query.map(ToString::to_string),
        options: Map::new(),
    };
    HlsOutlet
        .answer(lent.into_object(), asked)
        .expect("an answer")
}

fn ask(item: &Item, cuts: &Cuts, name: &str) -> Answer {
    ask_with(item, cuts, name, None)
}

fn body(answer: Answer) -> String {
    match answer {
        Answer::Text {
            format,
            body,
            keep_ms,
        } => {
            assert_eq!(format, "application/vnd.apple.mpegurl");
            assert_eq!(keep_ms, 0);
            body
        }
        other => panic!("not a list: {other:?}"),
    }
}

fn has(text: &str, line: &str) -> bool {
    text.lines().any(|have| have == line)
}

#[track_caller]
fn assert_line(text: &str, line: &str) {
    assert!(has(text, line), "no line {line:?} in:\n{text}");
}

#[test]
fn a_whole_item_of_one_rendition_is_its_own_playlist_with_every_piece_as_given() {
    let item = item(vec![whole_start(video("main", 1280, 720, 4_000_000))]);
    let cuts = all(&item, &pieces(&[4000, 2500, 6006, 1]));
    let list = body(ask(&item, &cuts, "index.m3u8"));
    assert_eq!(
        list,
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-TARGETDURATION:7\n\
         #EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n\
         #EXTINF:4.000,\nmain/seg-0.ts\n#EXTINF:2.500,\nmain/seg-1.ts\n\
         #EXTINF:6.006,\nmain/seg-2.ts\n#EXTINF:0.001,\nmain/seg-3.ts\n#EXT-X-ENDLIST\n"
    );
    assert_eq!(
        ask(&item, &cuts, "main/seg-3.ts"),
        Answer::Piece {
            rendition: "main".to_string(),
            piece: 3,
            part: None
        }
    );
    // The entry has no other name, and a transport stream no start.
    for name in [
        "main/index.m3u8",
        "main/start.mp4",
        "main/seg-4.ts",
        "main/seg-0.m4s",
    ] {
        assert_eq!(ask(&item, &cuts, name), Answer::Missing, "{name}");
    }
}

#[test]
fn fragmented_mp4_has_its_start_and_names_it() {
    let mut one = video("main", 640, 360, 1_000_000);
    one.format = "video/mp4;codecs=\"avc1.4d401e,mp4a.40.2\"".to_string();
    let item = item(vec![one]);
    let cuts = all(&item, &pieces(&[2000, 2000]));
    let list = body(ask(&item, &cuts, "index.m3u8"));
    assert_line(&list, "#EXT-X-VERSION:7");
    assert_line(&list, "#EXT-X-MAP:URI=\"main/start.mp4\"");
    assert_line(&list, "main/seg-1.m4s");
    assert_eq!(
        ask(&item, &cuts, "main/start.mp4"),
        Answer::Start {
            rendition: "main".to_string()
        }
    );
}

#[test]
fn several_renditions_are_a_master_that_says_what_they_say() {
    let item = item(vec![
        video("hd", 1280, 720, 4_000_000),
        video("sd", 640, 360, 1_000_000),
    ]);
    let cuts = all(&item, &pieces(&[4000]));
    assert_eq!(
        body(ask(&item, &cuts, "index.m3u8")),
        "#EXTM3U\n#EXT-X-VERSION:3\n\
         #EXT-X-STREAM-INF:BANDWIDTH=4000000,AVERAGE-BANDWIDTH=3000000,CODECS=\"avc1.64001f,mp4a.40.2\",\
         RESOLUTION=1280x720,FRAME-RATE=29.970\nhd/index.m3u8\n\
         #EXT-X-STREAM-INF:BANDWIDTH=1000000,AVERAGE-BANDWIDTH=750000,CODECS=\"avc1.64001f,mp4a.40.2\",\
         RESOLUTION=640x360,FRAME-RATE=29.970\nsd/index.m3u8\n"
    );
    let media = body(ask(&item, &cuts, "sd/index.m3u8"));
    assert_line(&media, "seg-0.ts");
    assert_eq!(
        ask(&item, &cuts, "sd/seg-0.ts"),
        Answer::Piece {
            rendition: "sd".to_string(),
            piece: 0,
            part: None
        }
    );
}

#[test]
fn a_peak_alone_and_an_average_alone_are_said_as_the_format_asks() {
    let mut peak = video("peak", 640, 360, 1_000_000);
    peak.facts = map(&[(facts::PEAK_BIT_RATE, 900_000)]);
    let mut average = video("average", 640, 360, 1_000_000);
    average.facts = map(&[(facts::BIT_RATE, 700_000)]);
    let list = master(&item(vec![peak, average])).expect("a master");
    // A peak and no average: no AVERAGE-BANDWIDTH. An average alone is the only rate there is for BANDWIDTH.
    assert!(list.contains("BANDWIDTH=900000,CODECS"), "{list}");
    assert!(
        list.contains("BANDWIDTH=700000,AVERAGE-BANDWIDTH=700000,"),
        "{list}"
    );
}

#[test]
fn nothing_is_made_up() {
    // No sizes, no codecs of one, no rate of pictures: none of the three is said.
    let mut one = rendition("a", "video/mp2t");
    one.facts = map(&[(facts::PEAK_BIT_RATE, 5)]);
    let mut two = video("b", 640, 360, 10);
    two.facts = map(&[(facts::PEAK_BIT_RATE, 6)]);
    let list = master(&item(vec![one, two])).expect("a master");
    let lines: Vec<&str> = list
        .lines()
        .filter(|l| l.starts_with("#EXT-X-STREAM-INF"))
        .collect();
    assert_eq!(lines[0], "#EXT-X-STREAM-INF:BANDWIDTH=5");
    // A size for some and not others is a size for none.
    assert!(!list.contains("RESOLUTION"), "{list}");

    let mut bare = video("c", 640, 360, 1);
    bare.facts = Map::new();
    let error = master(&item(vec![bare, video("d", 1, 1, 1)])).expect_err("no rate");
    assert!(error::is_unsupported(&error));
}

#[test]
fn an_item_in_no_format_taken_and_an_option_are_refused() {
    let lent = Lent {
        item: item(vec![rendition("a", "video/x-matroska")]),
        cuts: Cuts::new(),
    };
    let asked = Asked {
        name: "index.m3u8".to_string(),
        ..Asked::default()
    };
    let refused = HlsOutlet
        .answer(lent.into_object(), asked.clone())
        .expect_err("not taken");
    assert!(error::is_unsupported(&refused));

    let lent = Lent {
        item: item(vec![video("a", 1, 1, 1)]),
        cuts: Cuts::new(),
    };
    let mut options = Map::new();
    options.set("window", 3u64);
    let refused = HlsOutlet
        .answer(lent.into_object(), Asked { options, ..asked })
        .expect_err("no options");
    assert!(refused.message().contains("window"), "{refused:?}");
}

/// Pictures alone, two languages of sound apart, and a text.
fn apart() -> Item {
    let mut picture = video("v", 1280, 720, 3_000_000);
    picture.format = "video/mp4;codecs=\"avc1.64001f\"".to_string();
    picture.tracks.truncate(1);
    picture.beside = vec!["en".to_string(), "es".to_string(), "cc".to_string()];
    let sound = |id: &str, language: &str, title: &str, peak: u64| Rendition {
        facts: map(&[(facts::PEAK_BIT_RATE, peak), (facts::BIT_RATE, peak - 1000)]),
        tracks: vec![track(
            kind::SOUND,
            said(
                &[(facts::LANGUAGE, language), (facts::TITLE, title)],
                &[(facts::CHANNELS, 2)],
            ),
        )],
        ..rendition(id, "audio/mp4;codecs=\"mp4a.40.2\"")
    };
    let text = Rendition {
        tracks: vec![track(kind::TEXT, said(&[(facts::LANGUAGE, "en")], &[]))],
        ..rendition("cc", "text/vtt")
    };
    item(vec![
        picture,
        sound("en", "en", "English", 128_000),
        sound("es", "es", "Español", 96_000),
        text,
    ])
}

#[test]
fn sound_and_text_beside_the_pictures_are_groups_of_the_master() {
    let item = apart();
    let cuts = all(&item, &pieces(&[4000]));
    assert_eq!(
        body(ask(&item, &cuts, "index.m3u8")),
        "#EXTM3U\n#EXT-X-VERSION:3\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound0\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,\
         AUTOSELECT=YES,CHANNELS=\"2\",URI=\"en/index.m3u8\"\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound0\",NAME=\"Español\",LANGUAGE=\"es\",DEFAULT=NO,\
         AUTOSELECT=YES,CHANNELS=\"2\",URI=\"es/index.m3u8\"\n\
         #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"text0\",NAME=\"en\",LANGUAGE=\"en\",DEFAULT=NO,\
         AUTOSELECT=YES,URI=\"cc/index.m3u8\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=3128000,AVERAGE-BANDWIDTH=2377000,CODECS=\"avc1.64001f,mp4a.40.2\",\
         RESOLUTION=1280x720,FRAME-RATE=29.970,AUDIO=\"sound0\",SUBTITLES=\"text0\"\nv/index.m3u8\n"
    );
    // A text's pieces are WebVTT, which has no start.
    let text = body(ask(&item, &cuts, "cc/index.m3u8"));
    assert_line(&text, "seg-0.vtt");
    assert!(!text.contains("EXT-X-MAP"), "{text}");
    assert_eq!(ask(&item, &cuts, "cc/start.mp4"), Answer::Missing);
    assert_line(
        &body(ask(&item, &cuts, "es/index.m3u8")),
        "#EXT-X-MAP:URI=\"start.mp4\"",
    );
}

#[test]
fn a_rendition_holding_its_sound_keeps_it_in_the_group_and_names_are_told_apart() {
    let mut item = apart();
    item.renditions[0] = video("v", 1280, 720, 3_000_000);
    item.renditions[0].beside = vec!["en".to_string(), "es".to_string()];
    // Two of one language: one of them is a player's to take by itself.
    item.renditions[2].tracks[0]
        .facts
        .set(facts::LANGUAGE, "en");
    item.renditions[2].tracks[0]
        .facts
        .set(facts::TITLE, "English");
    let list = master(&item).expect("a master");
    let media: Vec<&str> = list
        .lines()
        .filter(|l| l.starts_with("#EXT-X-MEDIA"))
        .collect();
    assert_eq!(
        media[0],
        "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound0\",NAME=\"main\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\""
    );
    assert!(
        media[1].contains("NAME=\"English\",LANGUAGE=\"en\",DEFAULT=NO,AUTOSELECT=YES"),
        "{list}"
    );
    assert!(
        media[2].contains("NAME=\"English 2\",LANGUAGE=\"en\",DEFAULT=NO,AUTOSELECT=NO"),
        "{list}"
    );
}

#[test]
fn queries_are_joined_and_escaped_and_ids_are_made_fit() {
    let mut hd = video("1080 p/\"x\"", 1920, 1080, 9);
    hd.query = Some("v=a b".to_string());
    let mut item = item(vec![hd, video("sd", 640, 360, 1)]);
    item.query = Some("t=a$b&u=\"<\n".to_string());
    let cuts = all(&item, &pieces(&[1000]));
    let folder = "1080_20p_2f_22x_22";
    let asked = "?t=a$b&u=%22%3C%0A&v=a%20b";
    let list = body(ask(&item, &cuts, "index.m3u8"));
    assert_line(&list, &format!("{folder}/index.m3u8{asked}"));
    let media = body(ask(&item, &cuts, &format!("{folder}/index.m3u8")));
    assert_line(&media, &format!("seg-0.ts{asked}"));
    assert_line(&list, "sd/index.m3u8?t=a$b&u=%22%3C%0A");
    assert!(matches!(
        ask(&item, &cuts, &format!("{folder}/seg-0.ts")),
        Answer::Piece { rendition, .. } if rendition == "1080 p/\"x\""
    ));
}

#[test]
fn a_name_it_did_not_write_is_missing() {
    let item = item(vec![video("hd", 1280, 720, 9), video("sd", 640, 360, 1)]);
    let cuts = all(&item, &pieces(&[1000, 1000]));
    let names = [
        "",
        "/",
        "..",
        "../index.m3u8",
        "hd/../sd/seg-0.ts",
        "%2e%2e/seg-0.ts",
        "hd%2fseg-0.ts",
        "hd/",
        "/seg-0.ts",
        "seg-0.ts",
        "hd",
        "hd/seg-.ts",
        "hd/seg-00.ts",
        "hd/seg-+1.ts",
        "hd/seg--1.ts",
        "hd/seg-2.ts",
        "hd/seg-18446744073709551615.ts",
        "hd/seg-18446744073709551616.ts",
        "hd/seg-99999999999999999999999999.ts",
        "hd/seg-0.m4s",
        "hd/seg-0.ts.ts",
        "hd/seg-0",
        "hd/SEG-0.ts",
        "hd/seg-0.ts/",
        "HD/seg-0.ts",
        "uhd/seg-0.ts",
        "hd/part-0-0.ts",
        "hd/part-0.ts",
        "hd/start.mp4",
        "hd/manifest.mpd",
        "manifest.mpd",
        "index.m3u8/",
        "./index.m3u8",
        "hd/./seg-0.ts",
        "hd//seg-0.ts",
        "hd/seg-0.ts?x",
        "hd\\seg-0.ts",
        "hd/seg-%30.ts",
        "h_64/seg-0.ts",
        "\0",
    ];
    for name in names {
        assert_eq!(ask(&item, &cuts, name), Answer::Missing, "{name:?}");
    }
    // Names made of the pieces of names, at random: none is answered but the ones the lists write.
    let bits = [
        "hd", "sd", "/", "..", "seg-", "part-", "-", ".", "ts", "m3u8", "index", "0", "1", "9",
        "%2e", "_",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..20_000 {
        let mut name = String::new();
        for _ in 0..1 + seed % 7 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            name.push_str(bits[(seed % bits.len() as u64) as usize]);
        }
        let real = ["hd", "sd"].iter().any(|of| {
            name == format!("{of}/index.m3u8") || (0..2).any(|n| name == format!("{of}/seg-{n}.ts"))
        }) || name == "index.m3u8";
        assert_eq!(
            ask(&item, &cuts, &name) != Answer::Missing,
            real,
            "{name:?}"
        );
    }
}

#[test]
fn a_live_window_is_dated_from_the_number_it_begins_at() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let mut cut = pieces(&[4000, 4000, 4000]);
    for piece in &mut cut.pieces {
        piece.number += 1000;
        piece.start_ms += 600_000;
    }
    cut.zero_unix_ms = Some(ZERO);
    let cuts = all(&item, &cut);
    let list = body(ask(&item, &cuts, "index.m3u8"));
    assert_line(&list, "#EXT-X-MEDIA-SEQUENCE:1000");
    assert_line(&list, "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:10:00.000Z");
    assert_line(&list, "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:10:08.000Z");
    for absent in ["PLAYLIST-TYPE", "ENDLIST", "EXT-X-PART", "SERVER-CONTROL"] {
        assert!(!list.contains(absent), "{absent} in:\n{list}");
    }
}

#[test]
fn a_clock_that_began_again_is_a_discontinuity_and_dates_only_the_new_pieces() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let mut cut = pieces(&[4000, 4000, 4000]);
    cut.pieces[0].start_ms = 900_000;
    cut.pieces[1].start_ms = 0;
    cut.pieces[1].jumped = true;
    cut.pieces[2].start_ms = 4000;
    cut.zero_unix_ms = Some(ZERO);
    let list = body(ask(&item, &all(&item, &cut), "index.m3u8"));
    let tail: Vec<&str> = list
        .lines()
        .skip_while(|l| !l.starts_with("#EXTINF"))
        .collect();
    assert_eq!(
        tail,
        [
            "#EXTINF:4.000,",
            "main/seg-0.ts",
            "#EXT-X-DISCONTINUITY",
            "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:00:00.000Z",
            "#EXTINF:4.000,",
            "main/seg-1.ts",
            "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:00:04.000Z",
            "#EXTINF:4.000,",
            "main/seg-2.ts",
        ]
    );
}

#[test]
fn a_live_list_that_ended_says_so_and_an_empty_one_is_empty() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let mut cut = parted(2, 2);
    cut.ended = true;
    let cuts = all(&item, &cut);
    // A list that ended is answered whatever is asked of it.
    let list = body(ask_with(&item, &cuts, "index.m3u8", Some("_HLS_msn=999")));
    assert!(list.ends_with("#EXT-X-ENDLIST\n"), "{list}");
    assert!(!list.contains("PRELOAD-HINT"), "{list}");
    assert!(!list.contains("seg-12"), "{list}");
    assert_eq!(ask(&item, &cuts, "main/part-12-0.ts"), Answer::Missing);

    let none = all(&item, &Pieces::default());
    let list = body(ask(&item, &none, "index.m3u8"));
    assert_line(&list, "#EXT-X-MEDIA-SEQUENCE:0");
    assert!(!list.contains("EXTINF"), "{list}");
}

#[test]
fn parts_are_listed_near_the_end_with_the_one_that_comes_next() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let list = body(ask(&item, &all(&item, &parted(6, 2)), "index.m3u8"));
    assert_line(&list, "#EXT-X-VERSION:9");
    assert_line(
        &list,
        "#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=3.000",
    );
    assert_line(&list, "#EXT-X-PART-INF:PART-TARGET=1.000");
    assert_line(
        &list,
        "#EXT-X-PART:DURATION=1.000,URI=\"main/part-16-0.ts\",INDEPENDENT=YES",
    );
    assert_line(
        &list,
        "#EXT-X-PART:DURATION=1.000,URI=\"main/part-16-1.ts\"",
    );
    assert_line(
        &list,
        "#EXT-X-PRELOAD-HINT:TYPE=PART,URI=\"main/part-16-2.ts\"",
    );
    // Three target durations from the end: 2 s being made, then pieces 15, 14 and 13.
    assert!(
        list.contains("part-13-0") && !list.contains("part-12-"),
        "{list}"
    );
    assert!(!list.contains("seg-16"), "{list}");
    assert!(!list.contains("RENDITION-REPORT"), "{list}");

    // A piece that is full: what comes next begins the next.
    let list = body(ask(&item, &all(&item, &parted(2, 4)), "index.m3u8"));
    assert_line(
        &list,
        "#EXT-X-PRELOAD-HINT:TYPE=PART,URI=\"main/part-13-0.ts\"",
    );
}

#[test]
fn a_piece_that_is_not_at_a_key_frame_takes_independent_segments_away() {
    let item = live(vec![whole_start(video("main", 1280, 720, 9))]);
    let mut cut = parted(2, 1);
    let list = body(ask(&item, &all(&item, &cut), "index.m3u8"));
    assert_line(&list, "#EXT-X-INDEPENDENT-SEGMENTS");
    cut.pieces[1].parts[0].begins = false;
    let list = body(ask(&item, &all(&item, &cut), "index.m3u8"));
    assert!(!list.contains("INDEPENDENT-SEGMENTS"), "{list}");
}

#[test]
fn each_rendition_reports_the_others() {
    let item = live(vec![video("hd", 1280, 720, 9), video("sd", 640, 360, 1)]);
    let mut cuts = all(&item, &parted(2, 2));
    cuts.insert("sd".to_string(), parted(2, 0));
    let list = body(ask(&item, &cuts, "hd/index.m3u8"));
    assert_line(
        &list,
        "#EXT-X-RENDITION-REPORT:URI=\"../sd/index.m3u8\",LAST-MSN=11,LAST-PART=3",
    );
    let list = body(ask(&item, &cuts, "sd/index.m3u8"));
    assert_line(
        &list,
        "#EXT-X-RENDITION-REPORT:URI=\"../hd/index.m3u8\",LAST-MSN=12,LAST-PART=1",
    );
}

#[test]
fn a_blocking_reload_waits_until_what_is_wanted_is_listed() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    // Pieces 10 and 11 are whole; 12 has two parts.
    let cuts = all(&item, &parted(2, 2));
    let reload = |query: &str| ask_with(&item, &cuts, "index.m3u8", Some(query));
    let later = |piece, part| Answer::Later {
        rendition: "main".to_string(),
        piece,
        part,
    };
    for listed in [
        "_HLS_msn=9",
        "_HLS_msn=11",
        "_HLS_msn=11&_HLS_part=3",
        "_HLS_msn=12&_HLS_part=1",
        "a=b",
    ] {
        assert!(matches!(reload(listed), Answer::Text { .. }), "{listed}");
    }
    assert_eq!(reload("_HLS_msn=12"), later(12, None));
    assert_eq!(reload("x=1&_HLS_msn=12&_HLS_part=2"), later(12, Some(2)));
    assert_eq!(reload("_HLS_msn=12&_HLS_part=4"), later(12, Some(4)));
    assert_eq!(reload("_HLS_msn=13"), later(13, None));
    // Past the last part of a whole piece is the first of the one after.
    assert!(matches!(
        reload("_HLS_msn=11&_HLS_part=4"),
        Answer::Text { .. }
    ));
    for refused in [
        "_HLS_msn=14",
        "_HLS_msn=12&_HLS_part=5",
        "_HLS_part=1",
        "_HLS_msn=",
        "_HLS_msn=12&_HLS_msn=12",
        "_HLS_msn=-1",
        "_HLS_msn=99999999999999999999",
        "_HLS_msn=12&_HLS_part=4294967296",
    ] {
        assert_eq!(reload(refused), Answer::Missing, "{refused}");
    }

    // Where the piece being made is full, a part of it that it will not have is the next piece's first.
    let cuts = all(&item, &parted(2, 4));
    assert_eq!(
        ask_with(&item, &cuts, "index.m3u8", Some("_HLS_msn=12&_HLS_part=4")),
        later(13, Some(0))
    );
}

#[test]
fn a_part_is_a_piece_once_listed_and_later_when_it_comes_next() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let cuts = all(&item, &parted(2, 2));
    let piece = |piece, part| Answer::Piece {
        rendition: "main".to_string(),
        piece,
        part: Some(part),
    };
    let later = |piece, part| Answer::Later {
        rendition: "main".to_string(),
        piece,
        part: Some(part),
    };
    assert_eq!(ask(&item, &cuts, "main/part-10-3.ts"), piece(10, 3));
    assert_eq!(ask(&item, &cuts, "main/part-12-1.ts"), piece(12, 1));
    assert_eq!(ask(&item, &cuts, "main/part-12-2.ts"), later(12, 2));
    assert_eq!(ask(&item, &cuts, "main/part-13-0.ts"), later(13, 0));
    for name in [
        "main/part-9-0.ts",
        "main/part-10-4.ts",
        "main/part-12-3.ts",
        "main/part-13-1.ts",
        "main/part-14-0.ts",
    ] {
        assert_eq!(ask(&item, &cuts, name), Answer::Missing, "{name}");
    }
    // Between a piece that closed and the next one's first part there is no piece being made.
    let mut cut = parted(2, 0);
    cut.making = None;
    let cuts = all(&item, &cut);
    assert_eq!(ask(&item, &cuts, "main/part-12-0.ts"), later(12, 0));
}

#[test]
fn a_clock_that_began_again_at_the_piece_being_made_is_a_discontinuity() {
    let item = live(vec![video("main", 1280, 720, 9)]);
    let mut cut = parted(2, 2);
    cut.making.as_mut().expect("being made").start_ms = 0;
    let list = body(ask(&item, &all(&item, &cut), "index.m3u8"));
    let at = list
        .find("#EXT-X-DISCONTINUITY\n")
        .expect("a discontinuity");
    assert!(
        at > list.find("seg-11.ts").expect("the last piece"),
        "{list}"
    );
    assert!(list[at..].contains("part-12-0.ts"), "{list}");
    // The one zero known is the new clock's, so nothing listed has a date.
    assert!(!list.contains("PROGRAM-DATE-TIME"), "{list}");
}

#[test]
fn renditions_cut_alike_are_dated_from_one_clock_and_others_from_their_own() {
    let item = live(vec![video("hd", 1280, 720, 9), video("sd", 640, 360, 1)]);
    let mut early = pieces(&[4000, 4000]);
    early.zero_unix_ms = Some(ZERO);
    let mut late = early.clone();
    late.zero_unix_ms = Some(ZERO + 700);
    let mut cuts = all(&item, &early);
    cuts.insert("sd".to_string(), late.clone());
    let first = "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:00:00.000Z";
    assert_line(&playlist(&item, "sd", &cuts).expect("listed"), first);

    late.pieces[1].start_ms = 5000;
    cuts.insert("sd".to_string(), late);
    assert_line(
        &playlist(&item, "sd", &cuts).expect("listed"),
        "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T12:00:00.700Z",
    );
}

#[test]
fn every_playlist_of_an_item_has_one_target_duration() {
    let item = apart();
    let mut cuts = all(&item, &pieces(&[4000]));
    cuts.insert("es".to_string(), pieces(&[4000, 5001]));
    for id in ["v", "en", "es", "cc"] {
        assert_line(
            &playlist(&item, id, &cuts).expect("listed"),
            "#EXT-X-TARGETDURATION:6",
        );
    }
    assert_eq!(playlist(&item, "nothing", &cuts), None);
}

#[test]
fn a_target_duration_stays_when_the_longest_piece_has_left() {
    let now = live(vec![video("main", 1280, 720, 9)]);
    let target = |longest_ms| {
        let cut = Pieces {
            longest_ms,
            ..pieces(&[2000, 2000])
        };
        playlist(&now, "main", &all(&now, &cut)).expect("listed")
    };
    assert_line(&target(None), "#EXT-X-TARGETDURATION:2");
    assert_line(&target(Some(5100)), "#EXT-X-TARGETDURATION:6");
    assert_line(&target(Some(1000)), "#EXT-X-TARGETDURATION:2");
}

#[test]
fn a_live_list_counts_the_jumps_that_left_it() {
    let now = live(vec![video("main", 1280, 720, 9)]);
    let list = |item: &Item, jumps| {
        let cut = Pieces {
            jumps,
            ..parted(3, 2)
        };
        body(ask(item, &all(item, &cut), "index.m3u8"))
    };
    let said = list(&now, Some(3));
    assert_line(&said, "#EXT-X-DISCONTINUITY-SEQUENCE:3");
    let at = said.find("#EXT-X-DISCONTINUITY-SEQUENCE").expect("said");
    for piece in ["#EXTINF", "#EXT-X-PART:"] {
        assert!(Some(at) < said.find(piece), "{said}");
    }
    for none in [None, Some(0)] {
        let said = list(&now, none);
        assert!(!said.contains("DISCONTINUITY-SEQUENCE"), "{said}");
    }
    // A whole item's list loses no piece.
    let said = list(&item(now.renditions.clone()), Some(3));
    assert!(!said.contains("DISCONTINUITY-SEQUENCE"), "{said}");
}

#[test]
fn a_list_of_pictures_claims_independent_pieces_only_where_the_host_states_it() {
    let claims = |renditions: Vec<Rendition>, name: &str| {
        let item = item(renditions);
        let list = body(ask(&item, &all(&item, &pieces(&[4000])), name));
        has(&list, "#EXT-X-INDEPENDENT-SEGMENTS")
    };
    let unsaid = video("main", 1280, 720, 9);
    assert!(claims(vec![whole_start(unsaid.clone())], "index.m3u8"));
    assert!(!claims(vec![unsaid.clone()], "index.m3u8"));

    let mut of_track = unsaid.clone();
    of_track.tracks[0].facts.set(facts::WHOLE_START, true);
    assert!(claims(vec![of_track], "index.m3u8"));
    // What its sound says is nothing about its pictures.
    let mut of_sound = unsaid.clone();
    of_sound.tracks[1].facts.set(facts::WHOLE_START, true);
    assert!(!claims(vec![of_sound], "index.m3u8"));
    let mut no = unsaid.clone();
    no.facts.set(facts::WHOLE_START, false);
    assert!(!claims(vec![no], "index.m3u8"));

    // With no track listed, the format says it holds pictures.
    let bare = rendition("main", "video/mp2t");
    assert!(!claims(vec![bare.clone()], "index.m3u8"));
    assert!(claims(vec![whole_start(bare)], "index.m3u8"));

    // Of several, each playlist claims for itself.
    let two = vec![
        whole_start(video("hd", 1280, 720, 9)),
        video("sd", 640, 360, 1),
    ];
    assert!(claims(two.clone(), "hd/index.m3u8"));
    assert!(!claims(two, "sd/index.m3u8"));

    // What holds no picture is claimed without a word from the host.
    let beside = apart().renditions;
    assert!(!claims(beside.clone(), "v/index.m3u8"));
    for name in ["en/index.m3u8", "es/index.m3u8", "cc/index.m3u8"] {
        assert!(claims(beside.clone(), name), "{name}");
    }
}
