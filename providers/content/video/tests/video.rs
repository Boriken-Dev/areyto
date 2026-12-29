//! Videos recognised by name and probed by container, from files made here.

use areyto_api::facets::Selector;
use areyto_api::guatiao::{Bytes, FromValue, Status};
use areyto_api::kinds::content_type::{Probe, Recognition};
use areyto_api::shape::Shape;
use areyto_api::testing::mocks::MockStream;
use areyto_api::testing::suites;
use areyto_api::{ContentType, names};
use areyto_content_video::{
    Container, FILE_RECORD, MAX_MOOV, Video, VideoFile, kind, parse, sniff,
};
use mp4_atom::{
    Audio, Chpl, ChplEntry, Codec, Encode, Esds, FixedPoint, Ftyp, Hdlr, Hvc1, Mdat, Mdhd, Mdia,
    Minf, Moov, Mp4a, Mvhd, Smhd, Stbl, Stsd, Tkhd, Trak, Udta, Visual, Vmhd,
};

/// An EBML element with an eight-byte size.
fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

fn uint(id: &[u8], v: u64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

fn float(id: &[u8], v: f64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

fn text(id: &[u8], v: &str) -> Vec<u8> {
    el(id, v.as_bytes())
}

fn track(number: u64, kind: u64, codec: &str, rest: &[Vec<u8>]) -> Vec<u8> {
    let mut body = [
        uint(&[0xd7], number),
        uint(&[0x73, 0xc5], number),
        uint(&[0x83], kind),
        text(&[0x86], codec),
    ]
    .concat();
    body.extend(rest.concat());
    el(&[0xae], &body)
}

/// A Matroska file: 90 minutes of HEVC 1920x1080, Spanish Opus 5.1, and forced English subtitles.
fn mkv(doc_type: &str) -> Vec<u8> {
    mkv_chaptered(doc_type, &[])
}

/// The Matroska file of [`mkv`] with one edition of chapters: (start ns, end ns, title).
fn mkv_chaptered(doc_type: &str, chapters: &[(u64, Option<u64>, &str)]) -> Vec<u8> {
    let header = el(
        &[0x1a, 0x45, 0xdf, 0xa3],
        &[
            uint(&[0x42, 0x86], 1),
            uint(&[0x42, 0xf7], 1),
            uint(&[0x42, 0xf2], 4),
            uint(&[0x42, 0xf3], 8),
            text(&[0x42, 0x82], doc_type),
            uint(&[0x42, 0x87], 4),
            uint(&[0x42, 0x85], 2),
        ]
        .concat(),
    );
    let info = el(
        &[0x15, 0x49, 0xa9, 0x66],
        &[
            uint(&[0x2a, 0xd7, 0xb1], 1_000_000),
            float(&[0x44, 0x89], 5_400_000.0),
            text(&[0x7b, 0xa9], "Film Title"),
            text(&[0x4d, 0x80], "test"),
            text(&[0x57, 0x41], "test"),
        ]
        .concat(),
    );
    let video = el(
        &[0xe0],
        &[uint(&[0xb0], 1920), uint(&[0xba], 1080)].concat(),
    );
    let audio = el(
        &[0xe1],
        &[float(&[0xb5], 48_000.0), uint(&[0x9f], 6)].concat(),
    );
    let tracks = el(
        &[0x16, 0x54, 0xae, 0x6b],
        &[
            track(
                1,
                1,
                "V_MPEGH/ISO/HEVC",
                &[text(&[0x22, 0xb5, 0x9c], "und"), video],
            ),
            track(
                2,
                2,
                "A_OPUS",
                &[
                    text(&[0x22, 0xb5, 0x9c], "spa"),
                    text(&[0x22, 0xb5, 0x9d], "es"),
                    audio,
                ],
            ),
            track(
                3,
                0x11,
                "S_TEXT/UTF8",
                &[
                    text(&[0x22, 0xb5, 0x9c], "eng"),
                    uint(&[0x55, 0xaa], 1),
                    text(&[0x53, 0x6e], "Signs"),
                ],
            ),
        ]
        .concat(),
    );
    let cluster = el(&[0x1f, 0x43, 0xb6, 0x75], &uint(&[0xe7], 0));
    let atoms: Vec<u8> = chapters
        .iter()
        .zip(1u64..)
        .flat_map(|((start, end, title), uid)| {
            let mut atom = vec![uint(&[0x73, 0xc4], uid), uint(&[0x91], *start)];
            atom.extend(end.map(|e| uint(&[0x92], e)));
            atom.push(el(&[0x80], &text(&[0x85], title)));
            el(&[0xb6], &atom.concat())
        })
        .collect();
    let chapters = if chapters.is_empty() {
        Vec::new()
    } else {
        el(&[0x10, 0x43, 0xa7, 0x70], &el(&[0x45, 0xb9], &atoms))
    };
    [
        header,
        el(
            &[0x18, 0x53, 0x80, 0x67],
            &[info, tracks, chapters, cluster].concat(),
        ),
    ]
    .concat()
}

fn encode(atom: &impl Encode) -> Vec<u8> {
    let mut out = Vec::new();
    atom.encode(&mut out).expect("an atom");
    out
}

fn trak(
    id: u32,
    handler: &[u8; 4],
    language: &str,
    codec: Codec,
    timescale: u32,
    duration: u64,
) -> Trak {
    let video = handler == b"vide";
    Trak {
        tkhd: Tkhd {
            track_id: id,
            enabled: true,
            ..Tkhd::default()
        },
        mdia: Mdia {
            mdhd: Mdhd {
                timescale,
                duration,
                language: language.to_string(),
                ..Mdhd::default()
            },
            hdlr: Hdlr {
                handler: handler.into(),
                name: "Handler".to_string(),
            },
            minf: Minf {
                vmhd: video.then(Vmhd::default),
                smhd: (!video).then(Smhd::default),
                stbl: Stbl {
                    stsd: Stsd {
                        codecs: vec![codec],
                    },
                    ..Stbl::default()
                },
                ..Minf::default()
            },
        },
        ..Trak::default()
    }
}

/// An MP4 file whose media data comes before its movie box: HEVC 1920x1080, Spanish AAC stereo.
fn mp4(media: usize) -> Vec<u8> {
    mp4_chaptered(media, &[])
}

/// The MP4 file of [`mp4`] with a Nero chapter list: (start in 100 ns units, title).
fn mp4_chaptered(media: usize, chapters: &[(u64, &str)]) -> Vec<u8> {
    let ftyp = Ftyp {
        major_brand: b"isom".into(),
        minor_version: 0,
        compatible_brands: vec![b"mp41".into()],
    };
    let hevc = Codec::Hvc1(Hvc1 {
        visual: Visual {
            width: 1920,
            height: 1080,
            ..Visual::default()
        },
        ..Hvc1::default()
    });
    let aac = Codec::Mp4a(Mp4a {
        audio: Audio {
            data_reference_index: 1,
            channel_count: 2,
            sample_size: 16,
            sample_rate: FixedPoint::from(48_000),
        },
        // AAC LC, 48 kHz, stereo.
        esds: Esds {
            es_desc: mp4_atom::esds::EsDescriptor {
                dec_config: mp4_atom::esds::DecoderConfig {
                    object_type_indication: 0x40,
                    stream_type: 5,
                    dec_specific: Some(mp4_atom::esds::DecoderSpecific {
                        profile: 2,
                        freq_index: 3,
                        chan_conf: 2,
                        raw: Vec::new(),
                    }),
                    ..mp4_atom::esds::DecoderConfig::default()
                },
                ..mp4_atom::esds::EsDescriptor::default()
            },
        },
        btrt: None,
        taic: None,
    });
    let moov = Moov {
        mvhd: Mvhd {
            timescale: 1000,
            duration: 5_400_000,
            ..Mvhd::default()
        },
        trak: vec![
            trak(1, b"vide", "und", hevc, 90_000, 486_000_000),
            trak(2, b"soun", "spa", aac, 48_000, 259_200_000),
        ],
        udta: (!chapters.is_empty()).then(|| Udta {
            chpl: Some(Chpl {
                entries: chapters
                    .iter()
                    .map(|(start, title)| ChplEntry {
                        start: *start,
                        title: (*title).to_string(),
                    })
                    .collect(),
            }),
            ..Udta::default()
        }),
        ..Moov::default()
    };
    [
        encode(&ftyp),
        encode(&Mdat {
            data: vec![0; media],
        }),
        encode(&moov),
    ]
    .concat()
}

fn probe(name: &str, bytes: &[u8], siblings: &[&str]) -> Probe {
    Probe {
        name: name.rsplit('/').next().unwrap_or(name).to_string(),
        key: name.to_string(),
        size: Some(bytes.len() as u64),
        head: Some(Bytes::from(bytes[..bytes.len().min(4096)].to_vec())),
        siblings: siblings.iter().map(|s| s.to_string()).collect(),
        ..Probe::default()
    }
}

fn recognise(name: &str, siblings: &[&str]) -> Recognition {
    Video
        .recognise(probe(name, &mkv("matroska"), siblings))
        .expect("a recognition")
}

fn places(r: &Recognition) -> Vec<(String, String, String, String)> {
    r.positions
        .iter()
        .map(|p| {
            let g = p.set.group.as_ref().expect("a group");
            (
                g.kind.clone(),
                g.key.clone(),
                p.axis.clone(),
                p.index.clone(),
            )
        })
        .collect()
}

fn tracks(shape: &Shape) -> Vec<(String, Option<String>, Option<String>)> {
    let stream = shape.stream.as_ref().expect("a stream");
    stream
        .tracks
        .iter()
        .map(|t| {
            let lang = t
                .detail
                .get("language")
                .and_then(|v| String::from_value(v).ok());
            (t.kind.clone(), t.codec.clone(), lang)
        })
        .collect()
}

#[test]
fn passes_the_content_type_suite() {
    let probes = [
        probe("Film Title (2010).mkv", &mkv("matroska"), &[]),
        probe("clip.mp4", &mp4(16), &[]),
    ];
    suites::content_type(&Video, &probes).assert_ok();
}

#[test]
fn names_say_what_a_video_is() {
    let text = include_str!("vectors/names.json");
    let vectors: Vec<serde_json::Value> = serde_json::from_str(text).expect("the vectors");
    let mut wrong = Vec::new();
    for v in &vectors {
        let path = v["path"].as_str().expect("a path");
        let name = parse(path);
        let number = |key: &str| v.get(key).and_then(serde_json::Value::as_i64);
        let mut check = |what: &str, ok: bool| {
            if !ok {
                wrong.push(format!("{path}: {what} (got {name:?})"));
            }
        };
        check("kind", name.kind == v["kind"].as_str().expect("a kind"));
        if let Some(title) = v.get("title").and_then(|t| t.as_str()) {
            check("title", name.title.as_deref() == Some(title));
        }
        if let Some(year) = number("year") {
            check("year", name.year.map(i64::from) == Some(year));
        }
        check("season", name.season.map(i64::from) == number("season"));
        let episodes: Vec<i64> = v
            .get("episodes")
            .and_then(|e| e.as_array())
            .map_or(Vec::new(), |e| {
                e.iter().filter_map(|n| n.as_i64()).collect()
            });
        check(
            "episodes",
            name.episodes
                .iter()
                .map(|e| i64::from(*e))
                .collect::<Vec<_>>()
                == episodes,
        );
        if let Some(title) = v.get("episode_title").and_then(|t| t.as_str()) {
            check(
                "episode title",
                name.episode_title.as_deref() == Some(title),
            );
        }
        check(
            "date",
            name.date.as_deref() == v.get("date").and_then(|d| d.as_str()),
        );
        check("disc", name.disc.map(i64::from) == number("disc"));
    }
    assert!(
        wrong.is_empty(),
        "{} of {} names misread:\n{}",
        wrong.len(),
        vectors.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_movie_is_known_by_its_title_and_year_and_claims_its_subtitles() {
    let siblings = [
        "Film Title (2010).mkv",
        "Film Title (2010).en.srt",
        "Film Title (2010).en.forced.srt",
        "Film Title (2010).srt",
        "Film Title (2010).nfo",
        "Film Title (2010)-trailer.mkv",
        "Film Title (2010)-trailer.en.srt",
        "Other Film (2011).en.srt",
    ];
    let r = recognise("Movies/Film Title (2010).mkv", &siblings);
    assert_eq!((r.item_kind.as_str(), r.confidence), (kind::MOVIE, 90));
    assert_eq!(
        r.parts,
        [
            "Film Title (2010).en.srt",
            "Film Title (2010).en.forced.srt",
            "Film Title (2010).srt"
        ]
    );
    assert_eq!(
        r.hints
            .get("title")
            .and_then(|v| String::from_value(v).ok())
            .as_deref(),
        Some("Film Title")
    );
    assert_eq!(
        r.hints.get("year").and_then(|v| i64::from_value(v).ok()),
        Some(2010)
    );
    assert!(r.group.is_none() && r.positions.is_empty());
}

#[test]
fn the_first_disc_claims_the_others() {
    let siblings = [
        "Film (2010)-cd1.avi",
        "Film (2010)-cd2.avi",
        "Film (2010)-CD3.avi",
        "Film (2010)-cd2.mkv",
        "Other (2010)-cd2.avi",
    ];
    let first = recognise("Film (2010)-cd1.avi", &siblings);
    assert_eq!(first.parts, ["Film (2010)-cd2.avi", "Film (2010)-CD3.avi"]);
    let second = recognise("Film (2010)-cd2.avi", &siblings);
    assert_eq!(
        (
            second.item_kind.as_str(),
            second.confidence,
            second.parts.len()
        ),
        (kind::MOVIE, 50, 0)
    );
}

#[test]
fn tags_after_a_films_year_are_no_part_of_its_name() {
    for (path, title, year) in [
        (
            "Heat - The Second Part (2015) [1080p,7.1].mkv",
            "Heat - The Second Part",
            2015,
        ),
        (
            "Heat Part 2 (2011) [EXTENDED] [BD,1080p].mkv",
            "Heat Part 2",
            2011,
        ),
        ("Heat 2049 (2017)[2160p].mkv", "Heat 2049", 2017),
        (
            "Heat Episode IV - A New Heat (1977) [1080p].mkv",
            "Heat Episode IV - A New Heat",
            1977,
        ),
    ] {
        let name = parse(path);
        assert_eq!(name.kind, "movie", "{path}");
        assert_eq!(name.title.as_deref(), Some(title), "{path}");
        assert_eq!(name.year, Some(year), "{path}");
    }
    for path in [
        "Show S01E02 (2010) [1080p].mkv",
        "Show - 12 (2010) [1080p].mkv",
    ] {
        assert_eq!(parse(path).kind, "episode", "{path}");
    }
}

#[test]
fn what_came_with_a_film_is_neither_a_film_nor_an_episode() {
    for (path, title) in [
        ("Heat (1995)/Extras/Concert.mkv", "Concert"),
        ("Heat (1995)/extras/Interview 2.mkv", "Interview 2"),
        (
            "Heat (1995)/Behind the Scenes/1995 The Making.mkv",
            "1995 The Making",
        ),
        (
            "Show/Season 1/Featurettes/Deep/Cast (2004).mkv",
            "Cast (2004)",
        ),
        ("Show (1998)/Specials/Music Clip.mkv", "Music Clip"),
        (
            "Show (1998)/Specials/Interview Part 1.mkv",
            "Interview Part 1",
        ),
        (
            "Show (2008)/Specials/Show S05 - Gag Reel.mkv",
            "Show S05 - Gag Reel",
        ),
        ("Heat (1995)/Heat (1995)-trailer.mov", "Heat (1995)-trailer"),
        (
            "Heat (1995) [720p]-Trailer.mp4",
            "Heat (1995) [720p]-Trailer",
        ),
        ("Heat (1995)/trailer.mp4", "trailer"),
        (
            "Show/Season 1/Show S01E02-behindthescenes.mkv",
            "Show S01E02-behindthescenes",
        ),
    ] {
        let name = parse(path);
        assert_eq!(name.kind, "video", "{path}");
        assert_eq!(name.title.as_deref(), Some(title), "{path}");
        assert_eq!((name.year, name.season), (None, None), "{path}");
        assert!(name.episodes.is_empty(), "{path}");
    }
    // A library's own folder of that name, a season of specials and a numbered episode are what they were.
    for (path, kind) in [
        ("Extras/Heat (1995).mkv", "movie"),
        ("Show/Specials/Show S00E01.mkv", "episode"),
        ("Show/Specials/Show - 02.mkv", "episode"),
        ("Show/Specials/Show The Film (2010).mkv", "movie"),
        ("Specials/Heat (1995).mkv", "movie"),
        ("Show/Extras/Show S00E02.mkv", "episode"),
        ("Trailer Park (2006).mkv", "movie"),
        ("The Interview (2014)/The Interview (2014).mkv", "movie"),
        ("Show/Season 1/Show S01E02 - Trailer.mkv", "episode"),
    ] {
        assert_eq!(parse(path).kind, kind, "{path}");
    }
}

#[test]
fn an_episode_is_titled_by_its_name_else_by_its_number() {
    let title = |name: &str| {
        recognise(name, &[])
            .hints
            .get("title")
            .and_then(|v| String::from_value(v).ok())
    };
    assert_eq!(
        title("Show/Season 1/Show S01E02 [SD,DTS].mkv").as_deref(),
        Some("Episode 2")
    );
    assert_eq!(
        title("Show/Season 2/Show S02E10E11.mkv").as_deref(),
        Some("Episodes 10-11")
    );
    assert_eq!(
        title("Show/Season 1/Show - S01E03 - The Storm.mkv").as_deref(),
        Some("The Storm")
    );
}

#[test]
fn an_episode_sits_in_its_season_and_series() {
    let in_folders = recognise("Show/Season 1/Show S01E02.mkv", &[]);
    let dotted = recognise("Show.1x02.mkv", &[]);
    for r in [&in_folders, &dotted] {
        assert_eq!(r.item_kind, kind::EPISODE);
        assert_eq!(
            places(r),
            [
                ("series".into(), "show".into(), "season".into(), "1".into()),
                (
                    "season".into(),
                    "show/1".into(),
                    "episode".into(),
                    "2".into()
                ),
            ]
        );
        let season = r.group.as_ref().expect("its season");
        assert_eq!(
            (
                season.kind.as_str(),
                season.key.as_str(),
                season.index.as_deref()
            ),
            ("season", "show/1", Some("1"))
        );
        let series = season.within.as_ref().expect("a season sits in its series");
        assert_eq!(
            (series.kind.as_str(), series.key.as_str()),
            ("series", "show")
        );
        assert_eq!(
            r.hints
                .get("series")
                .and_then(|v| String::from_value(v).ok())
                .as_deref(),
            Some("Show")
        );
    }
    let double = recognise("Show (2019)/Season 2/Show (2019) S02E10E11.mkv", &[]);
    let episodes: Vec<_> = places(&double)
        .into_iter()
        .skip(1)
        .map(|p| (p.1, p.3))
        .collect();
    assert_eq!(
        episodes,
        [
            ("show (2019)/2".to_string(), "10".to_string()),
            ("show (2019)/2".into(), "11".into())
        ]
    );
    let absolute = recognise("Anime/[Group] Anime - 12 [1080p].mkv", &[]);
    assert_eq!(
        places(&absolute),
        [(
            "series".into(),
            "anime".into(),
            "episode".into(),
            "12".into()
        )]
    );
}

#[test]
fn a_matroska_file_is_a_recorded_stream_of_its_tracks() {
    let probed = Video.probe(&mut MockStream::new(mkv("matroska"))).unwrap();
    let shape = probed.shape.clone().expect("a shape");
    assert_eq!(
        (shape.temporality.as_str(), shape.structure.as_str()),
        ("recorded", "stream")
    );
    let stream = shape.stream.as_ref().unwrap();
    assert_eq!(
        (stream.clock.as_str(), stream.duration_ms),
        ("media", Some(5_400_000))
    );
    assert_eq!(
        tracks(&shape),
        [
            ("video".into(), Some("hevc".into()), None),
            ("audio".into(), Some("opus".into()), Some("es".into())),
            ("subtitle".into(), Some("subrip".into()), Some("eng".into())),
        ]
    );
    let subtitle = &stream.tracks[2].detail;
    assert_eq!(
        subtitle
            .get("forced")
            .and_then(|v| bool::from_value(v).ok()),
        Some(true)
    );
    assert_eq!(
        stream.tracks[1]
            .detail
            .get("channels")
            .and_then(|v| u64::from_value(v).ok()),
        Some(6)
    );
    assert_eq!(
        file(&probed),
        VideoFile {
            format: "matroska".to_string(),
            width: Some(1920),
            height: Some(1080),
            duration_ms: Some(5_400_000),
        }
    );
    assert!(
        probed.facts.get("width").is_none(),
        "the size is the file row's"
    );
    let webm = Video.probe(&mut MockStream::new(mkv("webm"))).unwrap();
    assert_eq!(file(&webm).format, "webm");
}

/// The probe's one row of the file table.
fn file(probed: &areyto_api::kinds::content_type::Probed) -> VideoFile {
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, FILE_RECORD);
    let rows = probed.own[0].read::<VideoFile>().expect("a file row");
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn the_content_type_declares_the_file_table() {
    let info = Video.describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [FILE_RECORD]);
    assert!(info.records[0].key.is_empty(), "one row a video");
}

#[test]
fn an_mp4_is_read_from_its_movie_box_past_its_media() {
    let probed = Video
        .probe(&mut MockStream::new(mp4(2 * 1024 * 1024)))
        .unwrap();
    let shape = probed.shape.clone().expect("a shape");
    assert_eq!(shape.stream.as_ref().unwrap().duration_ms, Some(5_400_000));
    assert_eq!(
        tracks(&shape),
        [
            ("video".into(), Some("hevc".into()), None),
            ("audio".into(), Some("aac".into()), Some("spa".into()))
        ]
    );
    let audio = &shape.stream.as_ref().unwrap().tracks[1].detail;
    assert_eq!(
        audio.get("channels").and_then(|v| u64::from_value(v).ok()),
        Some(2)
    );
    assert_eq!(file(&probed).width, Some(1920));
}

#[test]
fn containers_are_told_by_their_first_bytes() {
    assert_eq!(sniff(&mkv("matroska")), Some(Container::Matroska));
    assert_eq!(sniff(&mkv("webm")), Some(Container::WebM));
    assert_eq!(sniff(&mp4(0)), Some(Container::Mp4));
    assert_eq!(sniff(b"RIFF\0\0\0\0AVI LIST"), Some(Container::Avi));
    assert_eq!(sniff(b"plain text"), None);
}

#[test]
fn what_is_not_a_video_is_left_or_refused() {
    for name in ["notes.txt", "Film Title (2010).en.srt", "song.m4a"] {
        let p = probe(name, b"plain text", &[]);
        assert_eq!(Video.recognise(p).unwrap().confidence, 0, "{name}");
    }
    assert_eq!(
        Video
            .recognise(probe("clip.mkv", b"plain text", &[]))
            .unwrap()
            .confidence,
        70,
        "by its name"
    );
    let status = |bytes: Vec<u8>| Video.probe(&mut MockStream::new(bytes)).unwrap_err().status;
    assert_eq!(
        status(b"plain text".to_vec()),
        Status::GUATIAO_ERR_BAD_VALUE
    );
    let mut huge = mp4(0)[..20].to_vec();
    huge.extend_from_slice(&u32::try_from(MAX_MOOV + 9).unwrap().to_be_bytes());
    huge.extend_from_slice(b"moov");
    assert_eq!(status(huge), Status::GUATIAO_ERR_REFUSED);
    let mut truncated = mkv("matroska");
    truncated.truncate(60);
    assert_eq!(status(truncated), Status::GUATIAO_ERR_BAD_VALUE);
    assert_eq!(names::axis::EPISODE, "episode");
}

/// The chapters a probe puts on the shape (title and slice); a probe reports no parts for them.
fn chapters_of(bytes: &[u8]) -> Vec<(String, Selector)> {
    let probed = Video
        .probe(&mut MockStream::new(bytes.to_vec()))
        .expect("a probe");
    assert!(probed.parts.is_empty(), "a chapter is not an entry");
    probed
        .shape
        .expect("a shape")
        .chapters()
        .into_iter()
        .map(|c| (c.title, c.selector))
        .collect()
}

fn chapter(title: &str, start: u64, end: Option<u64>) -> (String, Selector) {
    (title.to_string(), Selector::time(start, end))
}

#[test]
fn a_matroska_file_s_chapters_are_its_table_of_contents() {
    let bytes = mkv_chaptered(
        "matroska",
        &[
            (0, None, "Opening"),
            (600_000_000_000, Some(5_000_000_000_000), "The Rest"),
        ],
    );
    assert_eq!(
        chapters_of(&bytes),
        [
            chapter("Opening", 0, Some(600_000)),
            chapter("The Rest", 600_000, Some(5_000_000)),
        ]
    );
    assert!(chapters_of(&mkv("matroska")).is_empty());
}

#[test]
fn an_mp4_s_chapter_list_is_its_table_of_contents() {
    let bytes = mp4_chaptered(16, &[(0, "Cold Open"), (1_200_000_000, "Act One")]);
    assert_eq!(
        chapters_of(&bytes),
        [
            chapter("Cold Open", 0, Some(120_000)),
            chapter("Act One", 120_000, None),
        ]
    );
}

#[test]
fn an_untitled_chapter_is_numbered() {
    let bytes = mp4_chaptered(16, &[(0, ""), (1_200_000_000, "Act One")]);
    let titles: Vec<String> = chapters_of(&bytes).into_iter().map(|c| c.0).collect();
    assert_eq!(titles, ["Chapter 1", "Act One"]);
}

#[test]
fn a_video_is_cut_by_time_and_no_chapter_kind_is_declared() {
    let check = |kind: &str, s: Selector| Video.check_selector(kind.to_string(), s);
    assert_eq!(
        check(kind::MOVIE, Selector::time(0, Some(60_000))).ok(),
        Some(Selector::time(0, Some(60_000)))
    );
    for (kind, selector) in [
        ("chapter", Selector::time(0, None)),
        (kind::SERIES, Selector::time(0, None)),
        (kind::MOVIE, Selector::units(0, 1)),
    ] {
        let refused = check(kind, selector).expect_err("refused");
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE);
    }
}

/// A Matroska file holding `tracks`, as [`track`] writes them.
fn mkv_of(tracks: &[Vec<u8>]) -> Vec<u8> {
    let header = el(
        &[0x1a, 0x45, 0xdf, 0xa3],
        &[
            uint(&[0x42, 0x86], 1),
            uint(&[0x42, 0xf7], 1),
            uint(&[0x42, 0xf2], 4),
            uint(&[0x42, 0xf3], 8),
            text(&[0x42, 0x82], "matroska"),
            uint(&[0x42, 0x87], 4),
            uint(&[0x42, 0x85], 2),
        ]
        .concat(),
    );
    let info = el(
        &[0x15, 0x49, 0xa9, 0x66],
        &[
            uint(&[0x2a, 0xd7, 0xb1], 1_000_000),
            float(&[0x44, 0x89], 1000.0),
            text(&[0x4d, 0x80], "test"),
            text(&[0x57, 0x41], "test"),
        ]
        .concat(),
    );
    let tracks = el(&[0x16, 0x54, 0xae, 0x6b], &tracks.concat());
    let cluster = el(&[0x1f, 0x43, 0xb6, 0x75], &uint(&[0xe7], 0));
    [
        header,
        el(&[0x18, 0x53, 0x80, 0x67], &[info, tracks, cluster].concat()),
    ]
    .concat()
}

/// An `avcC` body: one parameter set of each kind, then, for a high profile, the bit depth.
fn avcc(profile: u8, level: u8, depth: u8) -> Vec<u8> {
    vec![
        1,
        profile,
        0,
        level,
        0xff,
        0xe1,
        0,
        2,
        0x67,
        profile,
        1,
        0,
        1,
        0x68,
        0xfc | 1,
        0xf8 | (depth - 8),
        0xf8,
        0,
    ]
}

/// An `hvcC` body for Main 10, level 5.1, holding its parameter sets or not.
fn hvcc(with_sets: bool) -> Vec<u8> {
    let mut out = vec![
        1,
        0x02,
        0x20,
        0,
        0,
        0,
        0xb0,
        0,
        0,
        0,
        0,
        0,
        153,
        0xf0,
        0,
        0xfc,
        0xfd,
        0xf8 | 2,
        0xf8 | 2,
        0,
        0,
        0x0f,
    ];
    if with_sets {
        out.push(3);
        for kind in [32_u8, 33, 34] {
            out.extend([0x80 | kind, 0, 1, 0, 1, 0x40]);
        }
    } else {
        out.push(0);
    }
    out
}

fn detail_text(detail: &areyto_api::guatiao::Map, key: &str) -> Option<String> {
    detail.get(key).and_then(|v| String::from_value(v).ok())
}

#[test]
fn codec_private_data_reads_as_the_codec_strings_a_client_compares() {
    use areyto_content_video::codecs;
    let high = codecs::avc_config(&avcc(100, 40, 8)).expect("avcC");
    assert_eq!(high.codecs.as_deref(), Some("avc1.640028"));
    assert_eq!(high.profile.as_deref(), Some("High"));
    assert_eq!(high.level.as_deref(), Some("4.0"));
    assert_eq!(high.bit_depth, Some(8));
    let ten = codecs::avc_config(&avcc(110, 51, 10)).expect("avcC");
    assert_eq!(ten.codecs.as_deref(), Some("avc1.6e0033"));
    assert_eq!(
        (ten.profile.as_deref(), ten.bit_depth),
        (Some("High 10"), Some(10))
    );

    let held = codecs::hevc_config(&hvcc(true)).expect("hvcC");
    assert_eq!(held.codecs.as_deref(), Some("hvc1.2.4.L153.B0"));
    assert_eq!(held.profile.as_deref(), Some("Main 10"));
    assert_eq!(
        (held.level.as_deref(), held.bit_depth),
        (Some("5.1"), Some(10))
    );
    let in_band = codecs::hevc_config(&hvcc(false)).expect("hvcC");
    assert_eq!(in_band.codecs.as_deref(), Some("hev1.2.4.L153.B0"));

    let av1 = codecs::av1_config(&[0x81, 0x08, 0x40, 0]).expect("av1C");
    assert_eq!(av1.codecs.as_deref(), Some("av01.0.08M.10"));
    let vp9 = codecs::vp9_private(Some(&[1, 1, 2, 2, 1, 31, 3, 1, 10]));
    assert_eq!(vp9.codecs.as_deref(), Some("vp09.02.31.10"));

    let mut sequence = vec![0, 0, 1, 0xb3, 0x2d, 0x01, 0xe0, 0x24];
    sequence.extend([0, 0, 1, 0xb5, 0x14, 0x80, 0x00, 0x01]);
    let mpeg2 = codecs::mpeg2_private(Some(&sequence));
    assert_eq!(mpeg2.interlaced, Some(true));
    assert_eq!(
        (mpeg2.profile.as_deref(), mpeg2.level.as_deref()),
        (Some("Main"), Some("Main"))
    );
    sequence[13] = 0x88;
    assert_eq!(
        codecs::mpeg2_private(Some(&sequence)).interlaced,
        Some(false)
    );

    let mut bitmap = vec![0_u8; 40];
    bitmap[16..20].copy_from_slice(b"WVC1");
    let vc1 = codecs::bitmap_info(Some(&bitmap));
    assert_eq!(
        (vc1.name.as_str(), vc1.codecs.as_deref()),
        ("vc1", Some("vc-1"))
    );
    assert_eq!(vc1.tag.as_deref(), Some("WVC1"));

    let mut wave = vec![0_u8; 18];
    wave[..2].copy_from_slice(&0x2000_u16.to_le_bytes());
    let ac3 = codecs::wave_format(Some(&wave));
    assert_eq!(
        (ac3.name.as_str(), ac3.codecs.as_deref()),
        ("ac3", Some("ac-3"))
    );
    let mut extensible = vec![0_u8; 40];
    extensible[..2].copy_from_slice(&0xfffe_u16.to_le_bytes());
    extensible[14..16].copy_from_slice(&24_u16.to_le_bytes());
    extensible[24..26].copy_from_slice(&1_u16.to_le_bytes());
    let pcm = codecs::wave_format(Some(&extensible));
    assert_eq!((pcm.name.as_str(), pcm.bit_depth), ("pcm", Some(24)));

    assert_eq!(
        codecs::aac_config(Some(&[0x12, 0x10]), "A_AAC")
            .codecs
            .as_deref(),
        Some("mp4a.40.2")
    );
    assert_eq!(
        codecs::aac_config(Some(&[0x2b, 0x92]), "A_AAC")
            .codecs
            .as_deref(),
        Some("mp4a.40.5")
    );
    assert_eq!(
        codecs::aac_config(None, "A_AAC/MPEG4/LC").codecs.as_deref(),
        Some("mp4a.40.2")
    );
    assert_eq!(
        codecs::matroska("A_DTS", None).codecs.as_deref(),
        Some("dtsc")
    );
    assert_eq!(
        codecs::matroska("A_TRUEHD", None).codecs.as_deref(),
        Some("mlpa")
    );
}

#[test]
fn a_matroska_probe_names_each_track_s_codec_and_an_interlaced_picture() {
    let video = el(
        &[0xe0],
        &[uint(&[0xb0], 1920), uint(&[0xba], 1080), uint(&[0x9a], 1)].concat(),
    );
    let mut bitmap = vec![0_u8; 40];
    bitmap[16..20].copy_from_slice(b"WVC1");
    let mut wave = vec![0_u8; 18];
    wave[..2].copy_from_slice(&0x2001_u16.to_le_bytes());
    let bytes = mkv_of(&[
        track(
            1,
            1,
            "V_MPEG4/ISO/AVC",
            &[
                el(&[0x63, 0xa2], &avcc(100, 40, 8)),
                uint(&[0x23, 0xe3, 0x83], 41_708_333),
                video,
            ],
        ),
        track(2, 2, "A_AC3", &[]),
        track(3, 1, "V_MS/VFW/FOURCC", &[el(&[0x63, 0xa2], &bitmap)]),
        track(4, 2, "A_MS/ACM", &[el(&[0x63, 0xa2], &wave)]),
    ]);
    let probed = Video.probe(&mut MockStream::new(bytes)).unwrap();
    let shape = probed.shape.expect("a shape");
    let tracks = &shape.stream.as_ref().expect("a stream").tracks;
    let codecs: Vec<(Option<String>, Option<String>)> = tracks
        .iter()
        .map(|t| (t.codec.clone(), detail_text(&t.detail, "codecs")))
        .collect();
    assert_eq!(
        codecs,
        [
            (Some("h264".into()), Some("avc1.640028".into())),
            (Some("ac3".into()), Some("ac-3".into())),
            (Some("vc1".into()), Some("vc-1".into())),
            (Some("dts".into()), Some("dtsc".into())),
        ]
    );
    let picture = &tracks[0].detail;
    assert_eq!(detail_text(picture, "profile").as_deref(), Some("High"));
    assert_eq!(detail_text(picture, "level").as_deref(), Some("4.0"));
    assert_eq!(
        picture
            .get("bit_depth")
            .and_then(|v| u64::from_value(v).ok()),
        Some(8)
    );
    assert_eq!(
        picture
            .get("interlaced")
            .and_then(|v| bool::from_value(v).ok()),
        Some(true)
    );
    let rate = picture
        .get("frame_rate")
        .and_then(|v| f64::from_value(v).ok())
        .expect("a rate");
    assert!((rate - 23.976).abs() < 0.001, "{rate}");
    assert_eq!(
        detail_text(&tracks[2].detail, "tag").as_deref(),
        Some("WVC1")
    );
    assert_eq!(Video.describe().unwrap().reader_version, Some(11));
}

#[test]
fn an_mp4_probe_names_its_aac_profile() {
    let probed = Video.probe(&mut MockStream::new(mp4(0))).unwrap();
    let shape = probed.shape.expect("a shape");
    let tracks = &shape.stream.as_ref().expect("a stream").tracks;
    let codecs: Vec<Option<String>> = tracks
        .iter()
        .map(|t| detail_text(&t.detail, "codecs"))
        .collect();
    assert_eq!(codecs[1].as_deref(), Some("mp4a.40.2"), "{codecs:?}");
    assert!(
        codecs[0].as_deref().is_some_and(|c| c.starts_with("hvc1.")),
        "{codecs:?}"
    );
}

// ---- An MP4 file that is odd or cut short ----

/// `bytes` with the first `from` in them written over by `to`, as long.
fn overwritten(mut bytes: Vec<u8>, from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = bytes
        .windows(from.len())
        .position(|w| w == from)
        .expect("the text");
    bytes[at..at + to.len()].copy_from_slice(to);
    bytes
}

fn box_of(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).expect("a small box");
    [&size.to_be_bytes()[..], kind, body].concat()
}

/// The boxes at the top of an MP4 file.
fn boxes(bytes: &[u8]) -> Vec<&[u8]> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        found.push(&bytes[at..at + size]);
        at += size;
    }
    found
}

fn probed_mp4(bytes: Vec<u8>) -> areyto_api::kinds::content_type::Probed {
    Video.probe(&mut MockStream::new(bytes)).expect("a probe")
}

fn said(probed: &areyto_api::kinds::content_type::Probed) -> Vec<&str> {
    probed.notices.iter().map(|n| n.text.as_str()).collect()
}

/// The MP4 file of [`mp4`] with `name` as each track's handler name.
fn named(name: &[u8; 7]) -> Vec<u8> {
    let mut bytes = mp4(16);
    let moov = bytes.len() - boxes(&bytes)[2].len();
    let mut found = 0;
    while let Some(at) = bytes[moov..].windows(7).position(|w| w == b"Handler") {
        bytes[moov + at..moov + at + 7].copy_from_slice(name);
        found += 1;
    }
    assert_eq!(found, 2);
    bytes
}

#[test]
fn text_of_a_movie_box_that_is_not_utf_8_costs_nothing_else() {
    let whole = probed_mp4(mp4(16));
    let latin = probed_mp4(named(b"Cam\xe9ra!"));
    assert_eq!(latin.shape, whole.shape);
    assert_eq!(said(&latin), [""; 0]);

    let chaptered = mp4_chaptered(16, &[(0, "Cold Open"), (1_200_000_000, "Act One")]);
    let latin = overwritten(chaptered, b"Cold Open", b"Cold \xd3pen");
    assert_eq!(
        chapters_of(&latin),
        [
            chapter("Cold ?pen", 0, Some(120_000)),
            chapter("Act One", 120_000, None),
        ]
    );
}

#[test]
fn user_data_that_cannot_be_read_is_passed_over_and_said() {
    // A tag of a kind whose text is not mended.
    let mut handler = vec![0; 8];
    handler.extend(b"mdir");
    handler.extend([0; 13]);
    let tags = box_of(b"ilst", &box_of(b"name", b"Caf\xe9\0"));
    let meta = [vec![0; 4], box_of(b"hdlr", &handler), tags].concat();
    let udta = box_of(b"udta", &box_of(b"meta", &meta));
    let bytes = mp4(16);
    let [ftyp, mdat, moov] = boxes(&bytes)[..] else {
        panic!("three boxes");
    };
    let moov = box_of(b"moov", &[&moov[8..], &udta].concat());
    let probed = probed_mp4([ftyp, mdat, &moov].concat());
    assert_eq!(probed.shape, probed_mp4(bytes.clone()).shape);
    assert_eq!(
        said(&probed),
        ["its user data could not be read: no chapters from it"]
    );
}

#[test]
fn an_mp4_cut_in_its_media_keeps_its_tracks_and_says_so() {
    let bytes = mp4(4_096);
    let [ftyp, mdat, moov] = boxes(&bytes)[..] else {
        panic!("three boxes");
    };
    let first = [ftyp, moov, mdat].concat();
    let cut = first.len() - 80;
    let probed = probed_mp4(first[..cut].to_vec());
    assert_eq!(probed.shape, probed_mp4(bytes.clone()).shape);
    let short = format!(
        "the file is cut short: it says it has {} bytes and has {cut}",
        first.len()
    );
    assert_eq!(said(&probed), [short.as_str()]);
    assert_eq!(said(&probed_mp4(first)), [""; 0]);
}

#[test]
fn an_mp4_cut_before_or_in_its_movie_box_is_refused_in_words() {
    let bytes = mp4(4_096);
    let refused = |length: usize| {
        let why = Video
            .probe(&mut MockStream::new(bytes[..length].to_vec()))
            .expect_err("cut");
        assert_eq!(why.status, Status::GUATIAO_ERR_BAD_VALUE);
        why.to_string()
    };
    let in_moov = refused(bytes.len() - 80);
    assert!(
        in_moov.contains("cut short inside its movie box"),
        "{in_moov}"
    );
    let before = refused(1_000);
    assert!(before.contains("it says it has"), "{before}");
}
