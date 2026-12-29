//! A Matroska file cut short or odd at one place gives what stands whole in it, from files made here.

use areyto_api::facets::Selector;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Status};
use areyto_api::kinds::content_type::Probed;
use areyto_api::kinds::source::ByteStream;
use areyto_api::shape::Track;
use areyto_api::testing::mocks::MockStream;
use areyto_api::{ContentType, names};
use areyto_content_video::Video;

const INFO: [u8; 4] = [0x15, 0x49, 0xa9, 0x66];
const TRACKS: [u8; 4] = [0x16, 0x54, 0xae, 0x6b];
const CHAPTERS: [u8; 4] = [0x10, 0x43, 0xa7, 0x70];
const CLUSTER: [u8; 4] = [0x1f, 0x43, 0xb6, 0x75];
const CUES: [u8; 4] = [0x1c, 0x53, 0xbb, 0x6b];
const TAGS: [u8; 4] = [0x12, 0x54, 0xc3, 0x67];
/// Bytes of one cluster's block.
const BLOCK: usize = 20_000;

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

fn track(number: u64, kind: u64, codec: &str, rest: &[u8]) -> Vec<u8> {
    let body = [
        uint(&[0xd7], number),
        uint(&[0x73, 0xc5], number),
        uint(&[0x83], kind),
        el(&[0x86], codec.as_bytes()),
        rest.to_vec(),
    ]
    .concat();
    el(&[0xae], &body)
}

/// How the film is written.
struct Film {
    /// Whether its information names what wrote it.
    writer: bool,
    title: &'static [u8],
    tags: bool,
    /// What stands between the information and the tracks.
    between: Vec<u8>,
    /// How often each cue point is written.
    points_each: usize,
}

impl Default for Film {
    fn default() -> Self {
        Film {
            writer: true,
            title: b"Film Title",
            tags: false,
            between: Vec::new(),
            points_each: 1,
        }
    }
}

/// A film's bytes and where its elements begin.
struct Made {
    bytes: Vec<u8>,
    /// The segment's data, where its seek head begins.
    data: usize,
    info: usize,
    tracks: usize,
    chapters: usize,
    clusters: Vec<usize>,
    cues: usize,
    tags: usize,
}

impl Film {
    /// 90 minutes of HEVC 1920x1080, Spanish Opus 5.1 and English subtitles, two chapters, four clusters, their cues
    /// and, where asked, tags, with a seek head naming them.
    fn make(&self) -> Made {
        let header = el(
            &[0x1a, 0x45, 0xdf, 0xa3],
            &[
                uint(&[0x42, 0xf2], 4),
                uint(&[0x42, 0xf3], 8),
                el(&[0x42, 0x82], b"matroska"),
                uint(&[0x42, 0x87], 4),
                uint(&[0x42, 0x85], 2),
            ]
            .concat(),
        );
        let mut info = vec![
            uint(&[0x2a, 0xd7, 0xb1], 1_000_000),
            float(&[0x44, 0x89], 5_400_000.0),
            el(&[0x7b, 0xa9], self.title),
        ];
        if self.writer {
            info.push(el(&[0x4d, 0x80], b"test"));
            info.push(el(&[0x57, 0x41], b"test"));
        }
        let info = el(&INFO, &info.concat());
        let video = el(
            &[0xe0],
            &[uint(&[0xb0], 1920), uint(&[0xba], 1080)].concat(),
        );
        let audio = el(
            &[0xe1],
            &[float(&[0xb5], 48_000.0), uint(&[0x9f], 6)].concat(),
        );
        let tracks = el(
            &TRACKS,
            &[
                track(1, 1, "V_MPEGH/ISO/HEVC", &video),
                track(
                    2,
                    2,
                    "A_OPUS",
                    &[el(&[0x22, 0xb5, 0x9c], b"spa"), audio].concat(),
                ),
                track(3, 0x11, "S_TEXT/UTF8", &el(&[0x22, 0xb5, 0x9c], b"eng")),
            ]
            .concat(),
        );
        let atom = |uid, start, title: &str| {
            let display = el(&[0x80], &el(&[0x85], title.as_bytes()));
            el(
                &[0xb6],
                &[uint(&[0x73, 0xc4], uid), uint(&[0x91], start), display].concat(),
            )
        };
        let atoms = [atom(1, 0, "Open"), atom(2, 60_000_000_000, "Act One")].concat();
        let chapters = el(&CHAPTERS, &el(&[0x45, 0xb9], &atoms));
        let clusters: Vec<Vec<u8>> = (0..4u64)
            .map(|at| {
                let mut block = vec![0x81, 0, 0, 0x80];
                block.resize(BLOCK, 0x5a);
                el(
                    &CLUSTER,
                    &[uint(&[0xe7], at * 10_000), el(&[0xa3], &block)].concat(),
                )
            })
            .collect();
        let tags = match self.tags {
            true => {
                let simple = el(
                    &[0x67, 0xc8],
                    &[
                        el(&[0x45, 0xa3], b"COMMENT"),
                        el(&[0x44, 0x87], &[b'x'; 200]),
                    ]
                    .concat(),
                );
                el(&TAGS, &el(&[0x73, 0x73], &simple))
            }
            false => Vec::new(),
        };

        let entry = |id: [u8; 4], at: usize| {
            let fields = [el(&[0x53, 0xab], &id), uint(&[0x53, 0xac], at as u64)].concat();
            el(&[0x4d, 0xbb], &fields)
        };
        let seek_head = |places: [usize; 5]| {
            let ids = [INFO, TRACKS, CHAPTERS, CUES, TAGS];
            let entries: Vec<u8> = ids
                .iter()
                .zip(places)
                .take(if self.tags { 5 } else { 4 })
                .flat_map(|(id, at)| entry(*id, at))
                .collect();
            el(&[0x11, 0x4d, 0x9b, 0x74], &entries)
        };
        // Places are counted from the segment's data.
        let info_at = seek_head([0; 5]).len();
        let tracks_at = info_at + info.len() + self.between.len();
        let chapters_at = tracks_at + tracks.len();
        let mut cluster_at = Vec::new();
        let mut next = chapters_at + chapters.len();
        for cluster in &clusters {
            cluster_at.push(next);
            next += cluster.len();
        }
        let points: Vec<u8> = cluster_at
            .iter()
            .zip(0u64..)
            .flat_map(|(at, n)| {
                let place = [uint(&[0xf7], 1), uint(&[0xf1], *at as u64)].concat();
                let point = [uint(&[0xb3], n * 10_000), el(&[0xb7], &place)].concat();
                el(&[0xbb], &point).repeat(self.points_each)
            })
            .collect();
        let cues = el(&CUES, &points);
        let cues_at = next;
        let tags_at = cues_at + cues.len();
        let segment = [
            seek_head([info_at, tracks_at, chapters_at, cues_at, tags_at]),
            info,
            self.between.clone(),
            tracks,
            chapters,
            clusters.concat(),
            cues,
            tags,
        ]
        .concat();
        let bytes = [header.clone(), el(&[0x18, 0x53, 0x80, 0x67], &segment)].concat();
        let data = bytes.len() - segment.len();
        Made {
            data,
            info: data + info_at,
            tracks: data + tracks_at,
            chapters: data + chapters_at,
            clusters: cluster_at.iter().map(|at| data + at).collect(),
            cues: data + cues_at,
            tags: data + tags_at,
            bytes,
        }
    }
}

/// What a probe gave, as far as these tests compare it.
#[derive(Debug, Clone, PartialEq)]
struct Read {
    tracks: Vec<Track>,
    duration_ms: Option<u64>,
    chapters: Vec<(String, Selector)>,
    title: Option<String>,
    notices: Vec<String>,
}

fn read_of(probed: Probed) -> Read {
    let shape = probed.shape.expect("a shape");
    assert!(
        probed
            .notices
            .iter()
            .all(|n| n.level == names::level::WARNING)
    );
    let stream = shape.stream.clone().expect("a stream");
    Read {
        tracks: stream.tracks,
        duration_ms: stream.duration_ms,
        chapters: shape
            .chapters()
            .into_iter()
            .map(|c| (c.title, c.selector))
            .collect(),
        title: probed
            .facts
            .get("title")
            .and_then(|v| String::from_value(v).ok()),
        notices: probed.notices.into_iter().map(|n| n.text).collect(),
    }
}

fn probe(bytes: &[u8]) -> Result<Read, ProviderError> {
    Video
        .probe(&mut MockStream::new(bytes.to_vec()))
        .map(read_of)
}

fn read(bytes: &[u8]) -> Read {
    probe(bytes).expect("probed")
}

fn short(said: usize, has: usize) -> String {
    format!("the file is cut short: it says it has {said} bytes and has {has}")
}

/// The whole film's reading, checked to be the film that was written.
fn whole(film: &Film) -> (Made, Read) {
    let made = film.make();
    let whole = read(&made.bytes);
    assert_eq!(whole.tracks.len(), 3);
    assert_eq!(whole.duration_ms, Some(5_400_000));
    assert_eq!(whole.chapters.len(), 2);
    assert_eq!(whole.title.as_deref(), Some("Film Title"));
    assert_eq!(whole.notices, [""; 0]);
    (made, whole)
}

/// `made` cut to `length` reads as the whole file, with its shortfall said.
fn cut_reads_as(made: &Made, whole: &Read, length: usize) {
    let read = read(&made.bytes[..length]);
    assert_eq!(read.notices, [short(made.bytes.len(), length)]);
    assert_eq!(
        Read {
            notices: Vec::new(),
            ..read
        },
        *whole,
        "cut to {length}"
    );
}

#[test]
fn a_film_cut_in_its_cues_reads_as_the_whole_one() {
    let (made, whole) = whole(&Film::default());
    let length = made.bytes.len() - 80;
    assert!(length > made.cues + 12, "the cut is in the cues");
    cut_reads_as(&made, &whole, length);
    // Cut where the cues begin, so none of them is there.
    cut_reads_as(&made, &whole, made.cues);
}

#[test]
fn a_film_cut_in_its_tags_or_a_cluster_reads_as_the_whole_one() {
    let (made, whole) = whole(&Film {
        tags: true,
        ..Film::default()
    });
    let length = made.bytes.len() - 80;
    assert!(length > made.tags + 12, "the cut is in the tags");
    cut_reads_as(&made, &whole, length);
    cut_reads_as(&made, &whole, made.clusters[2] + 100);
    cut_reads_as(&made, &whole, made.clusters[0] + 3);
    cut_reads_as(&made, &whole, made.clusters[0]);
}

#[test]
fn a_film_cut_in_its_chapters_keeps_its_tracks_and_length() {
    let (made, whole) = whole(&Film::default());
    let length = made.chapters + 20;
    let read = read(&made.bytes[..length]);
    assert_eq!(read.tracks, whole.tracks);
    assert_eq!(read.duration_ms, whole.duration_ms);
    assert_eq!(read.chapters, []);
    assert_eq!(read.notices, [short(made.bytes.len(), length)]);
}

#[test]
fn a_film_cut_in_its_tracks_or_its_information_is_refused_in_words() {
    let (made, _) = whole(&Film::default());
    for length in [made.tracks + 30, made.tracks, made.info + 20] {
        let failed = probe(&made.bytes[..length]).expect_err("cut");
        assert_eq!(failed.status, Status::GUATIAO_ERR_BAD_VALUE);
        let said = failed.to_string();
        assert!(said.contains(&short(made.bytes.len(), length)), "{said}");
    }
}

#[test]
fn information_that_names_no_writer_reads_as_any_other() {
    let (_, whole) = whole(&Film::default());
    let nameless = Film {
        writer: false,
        ..Film::default()
    };
    assert_eq!(read(&nameless.make().bytes), whole);
}

#[test]
fn a_title_that_is_not_utf_8_is_read_as_far_as_it_is() {
    let film = Film {
        title: b"Am\xe9lie",
        ..Film::default()
    };
    let read = read(&film.make().bytes);
    assert_eq!(read.title.as_deref(), Some("Am\u{fffd}lie"));
    assert_eq!(read.tracks.len(), 3);
}

#[test]
fn damage_after_the_tracks_costs_only_what_it_damages() {
    let (made, whole) = whole(&Film {
        tags: true,
        ..Film::default()
    });
    for (from, to) in [
        (made.tags + 12, made.bytes.len()),
        (made.cues + 12, made.tags),
    ] {
        for byte in [0x00, 0xff] {
            let mut damaged = made.bytes.clone();
            damaged[from..to].fill(byte);
            assert_eq!(read(&damaged), whole);
        }
    }
    // A chapter's title that is not text.
    let mut damaged = made.bytes.clone();
    let at = damaged
        .windows(7)
        .position(|w| w == b"Act One")
        .expect("a chapter");
    damaged[at] = 0xff;
    let read = read(&damaged);
    assert_eq!(read.tracks, whole.tracks);
    assert_eq!(read.duration_ms, whole.duration_ms);
    assert_eq!(read.chapters, []);
    assert_eq!(read.notices, ["its chapters could not be read"]);
}

#[test]
fn damaged_tracks_and_sizes_past_the_end_are_refused_in_words() {
    let (made, _) = whole(&Film::default());
    // A size of nearly 2^56 where the information, the tracks and a track's own field say theirs.
    let huge = [0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe];
    let mut tracks = made.bytes.clone();
    tracks[made.tracks + 4..made.tracks + 12].copy_from_slice(&huge);
    let mut info = made.bytes.clone();
    info[made.info + 4..made.info + 12].copy_from_slice(&huge);
    let mut field = made.bytes.clone();
    // The first track entry's first field, a byte of id behind the two headers.
    let at = made.tracks + 12 + 9 + 1;
    field[at..at + 8].copy_from_slice(&huge);
    // The segment claiming more than any disc holds still has all the file holds.
    let mut segment = made.bytes.clone();
    let data = segment
        .windows(4)
        .position(|w| w == [0x18, 0x53, 0x80, 0x67])
        .expect("a segment");
    segment[data + 4..data + 12].copy_from_slice(&huge);
    for damaged in [tracks, info, field] {
        let failed = probe(&damaged).expect_err("damaged");
        assert_eq!(failed.status, Status::GUATIAO_ERR_BAD_VALUE, "{failed}");
    }
    assert_eq!(read(&segment).tracks.len(), 3);
}

#[test]
fn a_thousand_empty_or_nested_elements_are_passed_over() {
    let (_, whole) = whole(&Film::default());
    let voids = [0xec, 0x80].repeat(1_000);
    let mut nested = vec![0xec, 0x80];
    for _ in 0..1_000 {
        nested = el(&[0xec], &nested);
    }
    // Zeros where the seek head stood: what is there is found by walking over them.
    let (made, _) = self::whole(&Film::default());
    let mut padded = made.bytes.clone();
    padded[made.data..made.info].fill(0);
    assert_eq!(read(&padded), whole);
    for between in [voids, nested, vec![0; 100]] {
        let film = Film {
            between,
            ..Film::default()
        };
        assert_eq!(read(&film.make().bytes), whole);
    }
}

/// A stream that counts the bytes read from it.
struct Counted {
    inner: MockStream,
    read: u64,
}

impl ByteStream for Counted {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let n = self.inner.read(dst)?;
        self.read += n as u64;
        Ok(n)
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        self.inner.size()
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.inner.seek(offset)
    }
}

#[test]
fn a_probe_reads_no_cluster_and_no_cues() {
    // Cues as large as a long film's.
    let made = Film {
        tags: true,
        points_each: 200,
        ..Film::default()
    }
    .make();
    for length in [made.bytes.len(), made.bytes.len() - 80] {
        let mut stream = Counted {
            inner: MockStream::new(made.bytes[..length].to_vec()),
            read: 0,
        };
        Video.probe(&mut stream).expect("probed");
        assert!(stream.read < BLOCK as u64 / 4, "{} read", stream.read);
    }
}
