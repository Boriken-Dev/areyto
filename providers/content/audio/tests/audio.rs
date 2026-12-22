//! Audio recognised by its first bytes, probed for its tags and parts and drawn by its cover, from files made here: a
//! FLAC with its cue sheet beside it, in a comment or in a block, an M4B with chapters, and covers in tags.

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::facets::{Part, Selector, id};
use areyto_api::guatiao::{Bytes, FromValue, Status};
use areyto_api::kinds::content_type::{Probe, Probed, Recognition};
use areyto_api::testing::mocks::{MemorySource, MockStream};
use areyto_api::testing::suites;
use areyto_api::{ByteStream, ContentType, names};
use areyto_content_audio::{Audio, AudioFile, Container, FILE_RECORD, kind, sniff};
use areyto_core::library::Library;
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use areyto_metadata_cue::Cue;
use mp4_atom::{
    Audio as AudioEntry, Chpl, ChplEntry, Codec, Encode, Esds, FixedPoint, Ftyp, Hdlr, Mdhd, Mdia,
    Minf, Moov, Mp4a, Mvhd, Smhd, Stbl, Stsd, Tkhd, Trak, Udta,
};

const RATE: u64 = 44_100;

const SHEET: &str = "PERFORMER \"The Band\"
TITLE \"An Album\"
FILE \"Album.wav\" WAVE
  TRACK 01 AUDIO
    TITLE \"First\"
    PERFORMER \"Ana\"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE \"Second\"
    PERFORMER \"Bo\"
    INDEX 01 04:00:00
  TRACK 03 AUDIO
    TITLE \"Third\"
    PERFORMER \"Cy\"
    INDEX 01 08:30:00
";

fn block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len())
        .expect("a short block")
        .to_be_bytes();
    let mut out = vec![kind | if last { 0x80 } else { 0 }];
    out.extend_from_slice(&length[1..]);
    out.extend_from_slice(body);
    out
}

/// A FLAC of ten minutes at 44.1 kHz with no frames: STREAMINFO, the comments, and when given a
/// CUESHEET block of the tracks (number, start in samples).
fn flac(comments: &[&str], cue: Option<&[(u8, u64)]>) -> Vec<u8> {
    let mut info = vec![0x10, 0x00, 0x10, 0x00, 0, 0, 0, 0, 0, 0];
    let packed = (RATE << 44) | (1 << 41) | (15 << 36) | (RATE * 600);
    info.extend_from_slice(&packed.to_be_bytes());
    info.extend_from_slice(&[0; 16]);
    let mut vorbis = Vec::new();
    vorbis.extend_from_slice(&4u32.to_le_bytes());
    vorbis.extend_from_slice(b"test");
    vorbis.extend_from_slice(&u32::try_from(comments.len()).expect("few").to_le_bytes());
    for comment in comments {
        vorbis.extend_from_slice(&u32::try_from(comment.len()).expect("short").to_le_bytes());
        vorbis.extend_from_slice(comment.as_bytes());
    }
    let mut out = b"fLaC".to_vec();
    out.extend(block(0, false, &info));
    out.extend(block(4, cue.is_none(), &vorbis));
    if let Some(tracks) = cue {
        let mut sheet = vec![0; 128];
        sheet.extend_from_slice(&0u64.to_be_bytes());
        sheet.push(0x80);
        sheet.extend_from_slice(&[0; 258]);
        sheet.push(u8::try_from(tracks.len() + 1).expect("few"));
        let lead_out = (170, RATE * 600);
        for (number, offset) in tracks.iter().copied().chain([lead_out]) {
            sheet.extend_from_slice(&offset.to_be_bytes());
            sheet.push(number);
            sheet.extend_from_slice(&[0; 12 + 1 + 13]);
            if number == 170 {
                sheet.push(0);
            } else {
                // Index 0 a second early, then index 1, then index 2: the track starts at index 1.
                sheet.push(3);
                for (index, at) in [(0u8, 0u64), (1, RATE), (2, 2 * RATE)] {
                    sheet.extend_from_slice(&at.to_be_bytes());
                    sheet.push(index);
                    sheet.extend_from_slice(&[0; 3]);
                }
            }
        }
        out.extend(block(5, true, &sheet));
    }
    // A frame after the last block, whose first byte would read as a CUESHEET block's header.
    out.extend_from_slice(&[0x05, 0x00, 0x00, 0x08, 0xff, 0xf8, 0x69, 0x18, 0, 0, 0, 0]);
    out
}

fn encode(atom: &impl Encode) -> Vec<u8> {
    let mut out = Vec::new();
    atom.encode(&mut out).expect("an atom");
    out
}

/// An M4B of an hour of AAC with a chapter list (start in 100 ns units, title).
fn m4b(chapters: &[(u64, &str)]) -> Vec<u8> {
    let ftyp = Ftyp {
        major_brand: b"M4B ".into(),
        minor_version: 0,
        compatible_brands: vec![b"M4B ".into(), b"isom".into()],
    };
    let aac = Codec::Mp4a(Mp4a {
        audio: AudioEntry {
            data_reference_index: 1,
            channel_count: 2,
            sample_size: 16,
            sample_rate: FixedPoint::from(44_100),
        },
        esds: Esds::default(),
        btrt: None,
        taic: None,
    });
    let trak = Trak {
        tkhd: Tkhd {
            track_id: 1,
            enabled: true,
            ..Tkhd::default()
        },
        mdia: Mdia {
            mdhd: Mdhd {
                timescale: 44_100,
                duration: 44_100 * 3600,
                language: "eng".to_string(),
                ..Mdhd::default()
            },
            hdlr: Hdlr {
                handler: b"soun".into(),
                name: String::new(),
            },
            minf: Minf {
                smhd: Some(Smhd::default()),
                stbl: Stbl {
                    stsd: Stsd { codecs: vec![aac] },
                    ..Stbl::default()
                },
                ..Minf::default()
            },
        },
        ..Trak::default()
    };
    let moov = Moov {
        mvhd: Mvhd {
            timescale: 1000,
            duration: 3_600_000,
            ..Mvhd::default()
        },
        trak: vec![trak],
        udta: Some(Udta {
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
    [encode(&ftyp), encode(&moov)].concat()
}

fn probe_of(name: &str, bytes: &[u8], siblings: &[&str]) -> Probe {
    Probe {
        name: name.to_string(),
        key: name.to_string(),
        size: Some(bytes.len() as u64),
        head: Some(Bytes::from(bytes[..bytes.len().min(65_536)].to_vec())),
        siblings: siblings.iter().map(|s| (*s).to_string()).collect(),
        ..Probe::default()
    }
}

fn recognise(name: &str, bytes: &[u8], siblings: &[&str]) -> Recognition {
    Audio
        .recognise(probe_of(name, bytes, siblings))
        .expect("an answer")
}

fn probed(bytes: &[u8]) -> Probed {
    Audio
        .probe(&mut MockStream::new(bytes.to_vec()))
        .expect("a probe")
}

fn summary(parts: &[Part]) -> Vec<(String, String, String, Selector)> {
    parts
        .iter()
        .map(|p| {
            let people = p
                .facets
                .iter()
                .find(|f| f.facet == id::PEOPLE)
                .and_then(|f| String::from_value(&f.value).ok())
                .unwrap_or_default();
            (
                p.item_kind.clone(),
                p.title.clone(),
                people,
                p.selector.clone(),
            )
        })
        .collect()
}

fn sheet_parts() -> Vec<(String, String, String, Selector)> {
    let t = |title: &str, people: &str, start: u64, end: Option<u64>| {
        (
            "track".to_string(),
            title.to_string(),
            people.to_string(),
            Selector::time(start, end),
        )
    };
    vec![
        t("First", "Ana", 0, Some(240_000)),
        t("Second", "Bo", 240_000, Some(510_000)),
        t("Third", "Cy", 510_000, None),
    ]
}

#[test]
fn passes_the_content_type_suite() {
    let probes = [
        probe_of(
            "Album.flac",
            &flac(&["TITLE=An Album"], None),
            &["Album.cue"],
        ),
        probe_of("Book.m4b", &m4b(&[(0, "Opening")]), &[]),
    ];
    suites::content_type(&Audio, &probes).assert_ok();
}

#[test]
fn containers_are_told_by_their_first_bytes() {
    assert_eq!(sniff(b"fLaC\0\0\0\x22"), Some(Container::Flac));
    assert_eq!(sniff(b"ID3\x04\0\0"), Some(Container::Mpeg));
    assert_eq!(sniff(&[0xff, 0xfb, 0x90, 0x00]), Some(Container::Mpeg));
    assert_eq!(
        sniff(&[0xff, 0xf1, 0x50, 0x80]),
        None,
        "ADTS AAC is not MPEG audio"
    );
    assert_eq!(
        sniff(b"\0\0\0\x20ftypM4A \0\0\0\0"),
        Some(Container::Mp4 { book: false })
    );
    assert_eq!(
        sniff(b"\0\0\0\x20ftypM4B \0\0\0\0"),
        Some(Container::Mp4 { book: true })
    );
    assert_eq!(sniff(b"\0\0\0\x20ftypisom\0\0\0\0"), None, "a video's MP4");
    let ogg = |first: &[u8]| [b"OggS".as_slice(), &[0; 24], first].concat();
    assert_eq!(sniff(&ogg(b"OpusHead")), Some(Container::Opus));
    assert_eq!(sniff(&ogg(b"\x01vorbis\0")), Some(Container::Vorbis));
    assert_eq!(sniff(&ogg(b"\x80theora\0")), None);
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), Some(Container::Wav));
    assert_eq!(sniff(b"RIFF\0\0\0\0AVI LIST"), None);
}

#[test]
fn a_file_is_an_album_when_a_sheet_sits_beside_it_or_inside_it() {
    let plain = flac(&["TITLE=Song"], None);
    assert_eq!(recognise("Song.flac", &plain, &[]).item_kind, kind::TRACK);
    assert_eq!(
        recognise("Album.flac", &plain, &["Other.cue", "Album.CUE"]).item_kind,
        kind::ALBUM
    );
    assert_eq!(
        recognise("Album.flac", &plain, &["Album.flac.cue"]).item_kind,
        kind::ALBUM
    );
    let comment = flac(&[&format!("CUESHEET={SHEET}")], None);
    assert_eq!(
        recognise("Album.flac", &comment, &[]).item_kind,
        kind::ALBUM
    );
    let block = flac(&[], Some(&[(1, 0), (2, RATE * 240)]));
    assert_eq!(recognise("Album.flac", &block, &[]).item_kind, kind::ALBUM);
    assert_eq!(
        recognise("Book.m4b", &m4b(&[]), &[]).item_kind,
        kind::AUDIOBOOK
    );
    let found = recognise("Album.flac", &plain, &[]);
    assert_eq!(found.confidence, 90);
}

#[test]
fn what_is_not_audio_is_left() {
    let mine = |name: &str, head: Option<&[u8]>| {
        Audio
            .recognise(Probe {
                name: name.to_string(),
                head: head.map(|h| Bytes::from(h.to_vec())),
                ..Probe::default()
            })
            .expect("an answer")
            .confidence
    };
    assert_eq!(mine("notes.txt", Some(b"hello")), 0);
    assert_eq!(mine("fake.flac", Some(b"hello")), 0, "the bytes say no");
    assert_eq!(
        mine("song.flac", None),
        60,
        "the name alone, with no bytes to read"
    );
    assert_eq!(mine("notes.txt", None), 0);
}

#[test]
fn an_embedded_sheet_gives_the_album_its_tracks_as_parts() {
    let bytes = flac(
        &[
            "TITLE=An Album",
            "ARTIST=The Band",
            "ALBUM=An Album",
            "DATE=2010",
            "GENRE=Folk",
            &format!("CUESHEET={SHEET}"),
        ],
        None,
    );
    let probed = probed(&bytes);
    assert_eq!(summary(&probed.parts), sheet_parts());
    assert!(
        probed
            .parts
            .iter()
            .flat_map(|p| &p.facets)
            .all(|f| f.source == "type:audio")
    );
    assert!(
        probed.facets.is_empty() && probed.facts.is_empty(),
        "the tags and the container are the file row's"
    );
    let file = file_row(&probed);
    assert_eq!(
        (file.title, file.artist, file.album, file.genre, file.year),
        (
            Some("An Album".to_string()),
            Some("The Band".to_string()),
            Some("An Album".to_string()),
            Some("Folk".to_string()),
            Some(2010)
        )
    );
    assert_eq!(file.format, "audio/flac");
    let stream = probed.shape.and_then(|s| s.stream).expect("a stream");
    assert_eq!(
        stream.duration_ms,
        Some(600_000),
        "the length is the shape's"
    );
    assert_eq!(stream.tracks[0].kind, "audio");
    let detail = |name: &str| {
        stream.tracks[0]
            .detail
            .get(name)
            .and_then(|v| u64::from_value(v).ok())
    };
    assert_eq!(
        (detail("sample_rate"), detail("channels")),
        (Some(RATE), Some(2))
    );
}

/// The probe's one row of the file table.
fn file_row(probed: &Probed) -> AudioFile {
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, FILE_RECORD);
    let rows = probed.own[0].read::<AudioFile>().expect("a file row");
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

/// An MP3 as some taggers leave it: an ID3v2.3 tag naming its title, then `gap` (bytes past the tag's
/// declared end, before the audio), then MPEG-1 Layer III frames at 128 kbit/s and 44.1 kHz, 417 bytes each.
fn mp3_after(gap: &[u8]) -> Vec<u8> {
    let title = b"\x00Ya no hay";
    let mut frame = b"TIT2".to_vec();
    frame.extend_from_slice(&u32::try_from(title.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(title);
    let mut out = b"ID3\x03\x00\x00\x00\x00\x00".to_vec();
    out.push(u8::try_from(frame.len()).unwrap());
    out.extend_from_slice(&frame);
    out.extend_from_slice(gap);
    for _ in 0..40 {
        let mut audio = vec![0u8; 417];
        audio[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.extend_from_slice(&audio);
    }
    out
}

#[test]
fn an_mp3_is_read_past_padding_left_after_its_tag() {
    // More than 1 KiB of zeros between the tag and the first frame.
    let zeros = vec![0u8; 2000];
    // A stray sync in the padding whose layer bits are those of ADTS AAC.
    let mut stray = vec![0u8; 700];
    stray[100..102].copy_from_slice(&[0xFF, 0xF0]);
    for gap in [zeros, stray] {
        let file = file_row(&probed(&mp3_after(&gap)));
        assert_eq!(file.format, "audio/mpeg");
        assert_eq!(file.title.as_deref(), Some("Ya no hay"));
        assert_eq!(file.bitrate_kbps, Some(128));
    }
}

#[test]
fn the_content_type_declares_the_file_table() {
    let info = Audio.describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [FILE_RECORD]);
    let decl = &info.records[0];
    assert!(decl.key.is_empty(), "one row a file");
    assert_eq!(decl.version, 1);
    let schema = decl.schema.to_string();
    for facet in [
        "\"title\"",
        "\"people\"",
        "\"album\"",
        "\"genre\"",
        "\"year\"",
    ] {
        assert!(schema.contains(facet), "{facet} in {schema}");
    }
}

#[test]
fn a_scanned_files_row_reads_back_from_its_table_each_value_kept_once() {
    let bytes = flac(
        &[
            "TITLE=One",
            "ARTIST=The Band",
            "ALBUM=An Album",
            "GENRE=Folk",
            "DATE=2010",
            "TRACKNUMBER=3",
        ],
        None,
    );
    let (store, item) = scanned(&[("Album.flac", &bytes)]);
    let table = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .find(|t| t.name == "areyto:type:audio/file")
        .expect("the file table");
    assert_eq!(
        (table.layer.as_str(), table.record.as_str(), table.key.len()),
        ("type:audio", FILE_RECORD, 0)
    );
    let record = store
        .record(&item, "type:audio")
        .expect("a read")
        .expect("the type's record");
    assert!(
        record.fields.is_empty(),
        "nothing of the probe's is a field of the layer"
    );
    let rows = record
        .own
        .iter()
        .find(|o| o.record == FILE_RECORD)
        .expect("the file rows")
        .read::<AudioFile>()
        .expect("file rows");
    assert_eq!(
        rows,
        [AudioFile {
            format: "audio/flac".to_string(),
            bitrate_kbps: rows[0].bitrate_kbps,
            track: Some(3),
            title: Some("One".to_string()),
            artist: Some("The Band".to_string()),
            album: Some("An Album".to_string()),
            genre: Some("Folk".to_string()),
            year: Some(2010),
        }]
    );
    let mut values: Vec<(String, String)> = store
        .values(&item)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "type:audio")
        .map(|v| (v.facet, v.value.to_string().replace('"', "")))
        .collect();
    values.sort();
    assert_eq!(
        values,
        [
            ("album", "An Album"),
            ("genre", "Folk"),
            ("people", "The Band"),
            ("title", "One"),
            ("year", "2010"),
        ]
        .map(|(f, v)| (f.to_string(), v.to_string())),
        "each tag a facet value once, the container's facts none"
    );
}

#[test]
fn a_cuesheet_block_gives_untitled_tracks_at_their_first_index() {
    let bytes = flac(
        &["TITLE=An Album"],
        Some(&[(1, 0), (2, RATE * 239), (3, RATE * 509)]),
    );
    let parts = probed(&bytes).parts;
    let selectors: Vec<Selector> = parts.iter().map(|p| p.selector.clone()).collect();
    assert_eq!(
        selectors,
        [
            Selector::time(1000, Some(240_000)),
            Selector::time(240_000, Some(510_000)),
            Selector::time(510_000, None),
        ]
    );
    let titles: Vec<&str> = parts.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Track 1", "Track 2", "Track 3"]);
    let with_comment = flac(
        &[&format!("CUESHEET={SHEET}")],
        Some(&[(1, 0), (2, RATE * 100)]),
    );
    assert_eq!(
        summary(&probed(&with_comment).parts),
        sheet_parts(),
        "the comment, with its titles, wins"
    );
}

/// `bytes` with its `chpl` box rewritten as version 0, which has no reserved word.
fn chpl_version_0(bytes: &[u8]) -> Vec<u8> {
    let find = |kind: &[u8]| bytes.windows(4).position(|w| w == kind).expect("the box") - 4;
    let mut out = bytes.to_vec();
    for kind in [b"moov", b"udta", b"chpl"] {
        let at = find(kind);
        let size = u32::from_be_bytes(out[at..at + 4].try_into().expect("a size")) - 4;
        out[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    let chpl = find(b"chpl");
    assert_eq!(out[chpl + 8], 1, "mp4-atom writes version 1");
    out[chpl + 8] = 0;
    out.drain(chpl + 12..chpl + 16);
    out
}

#[test]
fn an_audiobook_s_chapters_are_its_table_of_contents_not_parts() {
    let bytes = m4b(&[(0, "Opening"), (9_000_000_000, "The Middle")]);
    let probed = probed(&bytes);
    assert!(probed.parts.is_empty(), "a chapter is not an entry");
    let chapters = |p: &Probed| -> Vec<(String, Selector)> {
        p.shape
            .as_ref()
            .expect("a shape")
            .chapters()
            .into_iter()
            .map(|c| (c.title, c.selector))
            .collect()
    };
    assert_eq!(
        chapters(&probed),
        [
            ("Opening".to_string(), Selector::time(0, Some(900_000))),
            ("The Middle".to_string(), Selector::time(900_000, None)),
        ]
    );
    let version_0 = Audio
        .probe(&mut MockStream::new(chpl_version_0(&bytes)))
        .expect("a probe");
    assert_eq!(chapters(&version_0), chapters(&probed));
}

#[test]
fn a_part_is_cut_by_time_only() {
    let check = |kind: &str, s: Selector| Audio.check_selector(kind.to_string(), s);
    assert_eq!(
        check(
            kind::ALBUM,
            Selector {
                kind: "time".to_string(),
                value: "0010-20".to_string()
            }
        )
        .ok(),
        Some(Selector::time(10, Some(20)))
    );
    for (kind, selector) in [
        (kind::ALBUM, Selector::units(0, 1)),
        ("chapter", Selector::time(0, None)),
        (kind::TRACK, Selector::time(10, Some(5)).with_value("10-5")),
    ] {
        let refused = check(kind, selector).expect_err("refused");
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE);
    }
    assert!(
        Audio
            .select(
                kind::ALBUM.to_string(),
                MockStream::new(Vec::new()).into_object(),
                Selector::time(0, None)
            )
            .is_err(),
        "a part plays by its time: no bytes are cut"
    );
}

trait WithValue {
    fn with_value(self, value: &str) -> Selector;
}

impl WithValue for Selector {
    fn with_value(self, value: &str) -> Selector {
        Selector {
            value: value.to_string(),
            ..self
        }
    }
}

/// A scan of a FLAC with its cue sheet beside it, by the audio type and the cue provider.
fn scanned(files: &[(&str, &[u8])]) -> (DbStore, String) {
    let source = MemorySource::with_files(files.iter().copied());
    let mut providers = Providers::default();
    providers
        .add_source("disk", Arc::new(source))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Audio), 0)
        .expect("the type");
    providers.add_metadata(Arc::new(Cue)).expect("the sheets");
    let mut store = DbStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    areyto_core::scan::scan(&mut store, &providers, &Library::new("music", &["disk"]))
        .expect("a scan");
    let album = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("Album.flac"))
        .expect("the album");
    (store, album)
}

#[test]
fn a_flac_with_a_sheet_beside_it_is_an_album_of_three_tracks() {
    let bytes = flac(&["TITLE=An Album"], None);
    let (store, album) = scanned(&[("Album.flac", &bytes), ("Album.cue", SHEET.as_bytes())]);
    let item = store.item(&album).expect("a lookup").expect("the album");
    assert_eq!(item.item_kind, kind::ALBUM);
    let parts = store.parts(&album).expect("parts");
    let found: Vec<(String, Selector, String)> = parts
        .iter()
        .filter_map(|p| {
            let of = p.part_of.as_ref()?;
            Some((p.item_kind.clone(), of.selector.clone(), of.layer.clone()))
        })
        .collect();
    let expected: Vec<(String, Selector, String)> = sheet_parts()
        .into_iter()
        .map(|(kind, _, _, selector)| (kind, selector, "metadata:cue".to_string()))
        .collect();
    assert_eq!(found, expected);
    let titles: Vec<Option<String>> = parts.iter().map(|p| p.title.clone()).collect();
    assert_eq!(
        titles,
        [
            Some("First".into()),
            Some("Second".into()),
            Some("Third".into())
        ]
    );
    let people: Vec<String> = parts
        .iter()
        .flat_map(|p| store.values(&p.id).expect("values"))
        .filter(|v| v.facet == id::PEOPLE)
        .filter_map(|v| String::from_value(&v.value).ok())
        .collect();
    assert_eq!(people, ["Ana", "Bo", "Cy"]);
}

#[test]
fn the_same_sheet_inside_the_flac_gives_the_same_tracks_from_the_type() {
    let bytes = flac(&[&format!("CUESHEET={SHEET}")], None);
    let (store, album) = scanned(&[("Album.flac", &bytes)]);
    let parts = store.parts(&album).expect("parts");
    let found: Vec<(Selector, String)> = parts
        .iter()
        .filter_map(|p| p.part_of.as_ref())
        .map(|o| (o.selector.clone(), o.layer.clone()))
        .collect();
    let expected: Vec<(Selector, String)> = sheet_parts()
        .into_iter()
        .map(|(_, _, _, selector)| (selector, "type:audio".to_string()))
        .collect();
    assert_eq!(found, expected);
    // Beside it too: one set of tracks, the type's.
    let (both, album) = scanned(&[("Album.flac", &bytes), ("Album.cue", SHEET.as_bytes())]);
    assert_eq!(both.parts(&album).expect("parts").len(), 3);
    let _ = names::selector::TIME;
}

/// A PNG of `width` by `height`, one colour.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([10, 120, 200]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
    .expect("a picture");
    out
}

/// An ID3v2.3 `APIC` frame holding `picture` (a PNG) of `kind` (3 is the front cover).
fn apic(kind: u8, picture: &[u8]) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(b"image/png\0");
    body.push(kind);
    body.push(0);
    body.extend_from_slice(picture);
    let mut frame = b"APIC".to_vec();
    frame.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&body);
    frame
}

/// An MP3 whose ID3v2.3 tag holds `frames`, then MPEG-1 Layer III frames.
fn mp3_with(frames: &[Vec<u8>]) -> Vec<u8> {
    let tag = frames.concat();
    let size = u32::try_from(tag.len()).unwrap();
    // The tag's size is synchsafe: seven bits a byte.
    let synchsafe = [21, 14, 7, 0].map(|shift| u8::try_from((size >> shift) & 0x7f).unwrap());
    let mut out = b"ID3\x03\x00\x00".to_vec();
    out.extend_from_slice(&synchsafe);
    out.extend_from_slice(&tag);
    for _ in 0..40 {
        let mut audio = vec![0u8; 417];
        audio[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.extend_from_slice(&audio);
    }
    out
}

/// A FLAC of [`flac`] with a `PICTURE` block of `kind` holding `picture` (a PNG) after its comments.
fn flac_with_picture(kind: u32, picture: &[u8]) -> Vec<u8> {
    let mut out = flac(&["TITLE=Song"], None);
    // The comments block, after the marker and STREAMINFO, is no longer the last.
    out[4 + 4 + 34] &= 0x7f;
    let mut body = kind.to_be_bytes().to_vec();
    for text in [&b"image/png"[..], b""] {
        body.extend_from_slice(&u32::try_from(text.len()).unwrap().to_be_bytes());
        body.extend_from_slice(text);
    }
    body.extend_from_slice(&[0; 16]);
    body.extend_from_slice(&u32::try_from(picture.len()).unwrap().to_be_bytes());
    body.extend_from_slice(picture);
    let frame_at = out.len() - 12;
    out.splice(frame_at..frame_at, block(6, true, &body));
    out
}

/// The thumbnail's size, decoded.
fn thumbnail_size(bytes: &[u8], edge: u32) -> (u32, u32) {
    let image = Audio
        .thumbnail(&mut MockStream::new(bytes.to_vec()), edge)
        .expect("a thumbnail");
    let back = image::load_from_memory(image.bytes.as_ref()).expect("decoded");
    (back.width(), back.height())
}

#[test]
fn the_thumbnail_is_the_front_cover_else_the_first_picture() {
    assert!(Audio.describe().unwrap().thumbnails);
    let mp3 = mp3_with(&[apic(0, &png(40, 40)), apic(3, &png(200, 100))]);
    assert_eq!(thumbnail_size(&mp3, 64), (64, 32), "the front cover");
    let mp3 = mp3_with(&[apic(4, &png(30, 60))]);
    assert_eq!(
        thumbnail_size(&mp3, 64),
        (30, 60),
        "the only picture, not enlarged"
    );
    let flac = flac_with_picture(0, &png(300, 300));
    assert_eq!(thumbnail_size(&flac, 128), (128, 128));
}

#[test]
fn an_m4a_s_cover_is_its_thumbnail() {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Tag, TagExt, TagType};

    let mut file = std::io::Cursor::new(m4b(&[(0, "Opening")]));
    let mut tag = Tag::new(TagType::Mp4Ilst);
    tag.push_picture(
        Picture::unchecked(png(90, 45))
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to(&mut file, WriteOptions::default())
        .expect("the cover written");
    assert_eq!(thumbnail_size(&file.into_inner(), 64), (64, 32));
}

#[test]
fn a_file_without_a_picture_has_no_thumbnail() {
    let none = Audio
        .thumbnail(&mut MockStream::new(mp3_after(&[])), 64)
        .expect_err("no picture");
    assert_eq!(none.status, Status::GUATIAO_ERR_NOT_FOUND);
    let flac = flac(&["TITLE=Song"], None);
    assert!(Audio.thumbnail(&mut MockStream::new(flac), 64).is_err());
    assert!(
        Audio
            .thumbnail(&mut MockStream::new(b"not audio".to_vec()), 64)
            .is_err()
    );
}

/// A WAVE file of a tenth of a second of silence, 16-bit stereo PCM at 8 kHz.
fn wav() -> Vec<u8> {
    let data = vec![0_u8; 3200];
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    for (value, width) in [(1_u32, 2), (2, 2), (8000, 4), (32_000, 4), (4, 2), (16, 2)] {
        out.extend_from_slice(&value.to_le_bytes()[..width]);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[test]
fn the_probe_names_each_file_s_codec() {
    let codec = |bytes: &[u8]| {
        let probed = probed(bytes);
        let shape = probed.shape.expect("a shape");
        let track = shape.stream.expect("a stream").tracks.remove(0);
        let codecs = track
            .detail
            .get("codecs")
            .and_then(|v| String::from_value(v).ok());
        (track.codec, codecs)
    };
    let pair = |name: &str, codecs: &str| (Some(name.to_string()), Some(codecs.to_string()));
    assert_eq!(codec(&mp3_after(&[])), pair("mp3", "mp3"));
    assert_eq!(codec(&flac(&["TITLE=One"], None)), pair("flac", "flac"));
    assert_eq!(codec(&wav()), pair("pcm", "1"));
    assert_eq!(Audio.describe().unwrap().reader_version, Some(4));
}
