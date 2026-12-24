//! An item's page says what its file is made of (`media`): where it lies and how large, a line for each picture,
//! sound and subtitle track, and the badges a page shows under the title. Where a file lies is told only to one who
//! may edit metadata or manage the node; to anyone else an item carries no `source`. Subtitles in files beside it are
//! lines of their own.

mod support;

use areyto_api::guatiao::{Map, ToValue as _, Value};
use areyto_api::shape::{self, SequenceShape, Shape, StreamShape, Track};
use areyto_core::model::SourceRef;
use areyto_core::{EntryRow, Item, Store as _};
use support::Lab;

const FILE: &str = "films/Big Film (2001)/Big Film (2001).mkv";
const GONE: &str = "films/Big Film (2001)/Big Film (2001).de.srt";
const BESIDE: [&str; 4] = [
    "films/Big Film (2001)/Big Film (2001).en.forced.srt",
    "films/Big Film (2001)/Big Film (2001).fr.idx",
    "films/Big Film (2001)/Big Film (2001).fr.sub",
    "films/Big Film (2001)/Other Film (2003).srt",
];
const BYTES: usize = 9_000;

fn track(kind: &str, codec: &str, detail: &[(&str, Value)]) -> Track {
    let mut map = Map::new();
    for (key, value) in detail {
        map.set(*key, value.clone());
    }
    Track {
        kind: kind.to_string(),
        codec: Some(codec.to_string()),
        detail: map,
        ..Track::default()
    }
}

fn film() -> Item {
    let tracks = vec![
        track(
            shape::track::VIDEO,
            "h264",
            &[
                ("width", Value::from(1920u64)),
                ("height", Value::from(1080u64)),
                ("profile", Value::from("High")),
                ("level", Value::from("4.1")),
                ("frame_rate", 23.976f64.to_value().expect("a rate")),
                ("bit_depth", Value::from(8u64)),
                ("interlaced", Value::from(false)),
                ("default", Value::from(true)),
            ],
        ),
        track(
            shape::track::AUDIO,
            "dts",
            &[
                ("language", Value::from("eng")),
                ("channels", Value::from(8u64)),
                ("sample_rate", Value::from(48_000u64)),
                ("default", Value::from(true)),
            ],
        ),
        track(
            shape::track::AUDIO,
            "aac",
            &[
                ("language", Value::from("spa")),
                ("channels", Value::from(2u64)),
            ],
        ),
        track(
            shape::track::SUBTITLE,
            "subrip",
            &[
                ("language", Value::from("spa")),
                ("forced", Value::from(true)),
            ],
        ),
    ];
    Item {
        title: Some("Big Film".to_string()),
        library: Some("lab".to_string()),
        source: Some(SourceRef {
            source: "lab".to_string(),
            key: FILE.to_string(),
            stamp: "s1".to_string(),
        }),
        format: Some("video/x-matroska".to_string()),
        ..Item::new(
            "film",
            "video",
            "movie",
            Shape {
                stream: Some(StreamShape {
                    tracks,
                    clock: shape::clock::MEDIA.to_string(),
                    duration_ms: Some(1_000),
                    ..StreamShape::default()
                }),
                ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
            },
        )
    }
}

fn song() -> Item {
    Item {
        format: Some("audio/flac".to_string()),
        ..Item::new(
            "song",
            "audio",
            "track",
            Shape {
                stream: Some(StreamShape {
                    tracks: vec![track(
                        shape::track::AUDIO,
                        "flac",
                        &[
                            ("channels", Value::from(2u64)),
                            ("sample_rate", Value::from(96_000u64)),
                            ("bit_depth", Value::from(24u64)),
                        ],
                    )],
                    clock: shape::clock::MEDIA.to_string(),
                    ..StreamShape::default()
                }),
                ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
            },
        )
    }
}

fn comic() -> Item {
    Item {
        format: Some("application/vnd.comicbook+zip".to_string()),
        ..Item::new(
            "comic",
            "books",
            "comic",
            Shape {
                sequence: Some(SequenceShape {
                    count: Some(24),
                    ..SequenceShape::default()
                }),
                ..Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE)
            },
        )
    }
}

fn lab(name: &str) -> Lab {
    let lab = Lab::empty(name);
    let mut files: Vec<(&str, &[u8])> = vec![(FILE, &[7u8; BYTES])];
    files.extend(
        BESIDE
            .iter()
            .map(|f| (*f, b"1\n00:00:01,000 --> 00:00:02,000\nHi\n".as_slice())),
    );
    lab.library(&files);
    let mut store = lab.node.store();
    for item in [film(), song(), comic()] {
        store.put_item(&item).expect("an item");
    }
    // The names a scan of the folder saw; one is gone since.
    for key in BESIDE.iter().chain([&FILE, &GONE]) {
        store
            .put_entry(&EntryRow {
                source: "lab".to_string(),
                key: (*key).to_string(),
                stamp: "s1".to_string(),
                item: None,
                gone: (*key == GONE).then_some(1),
            })
            .expect("an entry");
    }
    drop(store);
    lab
}

fn page(lab: &Lab, id: &str, key: Option<&str>) -> serde_json::Value {
    let path = format!("/api/v1/items/{}", support::item_ref(id));
    let answer = lab.get_as(&path, Some(key.unwrap_or(&lab.admin)), &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

fn viewer(lab: &Lab) -> String {
    lab.node
        .access
        .grant("group:viewers", &["read"])
        .expect("a grant");
    lab.node
        .access
        .add_key("viewer", &["viewers"])
        .expect("a viewer's key")
}

#[test]
fn a_film_says_its_file_and_a_line_for_each_track() {
    let lab = lab("media-film");
    let media = page(&lab, "film", None)["media"].clone();
    let file = &media["file"];
    assert_eq!(file["library"], "lab", "{media}");
    assert_eq!(file["name"], "Big Film (2001).mkv");
    assert_eq!(file["folder"], "films/Big Film (2001)");
    assert_eq!(file["format_name"], "MKV");
    assert_eq!(
        file["size"], BYTES,
        "size is its own field, from the source: {file}"
    );
    assert!(
        file["modified"].is_string() || file["modified"].is_object(),
        "{file}"
    );
    assert_eq!(file["bit_rate"], BYTES * 8, "bits over one second: {file}");

    let video = &media["video"][0];
    assert_eq!(video["codec_name"], "H.264", "{video}");
    assert_eq!(video["resolution"], "1080p");
    assert_eq!(video["profile"], "High");
    assert_eq!(video["level"], "4.1");
    assert_eq!(video["bit_depth"], 8);
    assert_eq!(video["interlaced"], false);

    let audio = media["audio"].as_array().expect("audio lines");
    assert_eq!(audio.len(), 2, "{media}");
    assert_eq!(audio[0]["language"], "eng");
    assert_eq!(audio[0]["codec_name"], "DTS");
    assert_eq!(audio[0]["layout"], "7.1");
    assert_eq!(audio[0]["sample_rate"], 48_000);
    assert_eq!(audio[0]["default"], true);
    assert_eq!(audio[1]["layout"], "Stereo");

    let subtitles = media["subtitles"].as_array().expect("subtitle lines");
    assert_eq!(
        subtitles.len(),
        3,
        "one inside, two beside, another film's and a gone one not: {media}"
    );
    let subtitle = &subtitles[0];
    assert_eq!(subtitle["codec_name"], "SRT", "{subtitle}");
    assert_eq!(subtitle["forced"], true);
    assert_eq!(subtitle["language"], "spa");
    assert_eq!(subtitle["external"], false);
    let beside: Vec<_> = subtitles[1..]
        .iter()
        .map(|s| {
            (
                s["language"].clone(),
                s["codec_name"].clone(),
                s["forced"].clone(),
                s["external"].clone(),
            )
        })
        .collect();
    assert!(
        beside.contains(&("en".into(), "SRT".into(), true.into(), true.into())),
        "{media}"
    );
    assert!(
        beside.contains(&("fr".into(), "VobSub".into(), false.into(), true.into())),
        "{media}"
    );

    assert_eq!(
        media["badges"],
        serde_json::json!(["1080p", "H.264", "DTS 7.1"])
    );
}

#[test]
fn music_and_a_comic_have_badges_of_their_own() {
    let lab = lab("media-shapes");
    let song = page(&lab, "song", None)["media"].clone();
    assert!(song["file"].is_null(), "no source, no file: {song}");
    assert_eq!(
        song["badges"],
        serde_json::json!(["FLAC Stereo", "24-bit 96 kHz"])
    );
    let comic = page(&lab, "comic", None)["media"].clone();
    assert_eq!(comic["pages"], 24, "{comic}");
    assert_eq!(comic["badges"], serde_json::json!(["24 pages"]));
}

#[test]
fn where_a_file_lies_is_told_only_to_who_may_edit() {
    let lab = lab("media-places");
    let key = viewer(&lab);
    let seen = page(&lab, "film", Some(&key));
    assert!(seen["item"]["source"].is_null(), "{}", seen["item"]);
    let file = &seen["media"]["file"];
    assert_eq!(file["name"], "Big Film (2001).mkv", "{file}");
    assert!(file["folder"].is_null(), "{file}");
    assert_eq!(file["size"], BYTES);
    let listed = lab
        .get_as("/api/v1/items?q=type:video", Some(&key), &[])
        .json();
    assert!(listed["items"][0]["source"].is_null(), "{listed}");
    let admin = lab.get("/api/v1/items?q=type:video").json();
    assert_eq!(admin["items"][0]["source"]["key"], FILE, "{admin}");
}
