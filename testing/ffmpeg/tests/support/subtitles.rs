//! The subtitle tracks of films made here, read a stretch at a time through FFmpeg's engine, by the server and by the
//! provider alone, and held against the times of the films' own pictures.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::time::Instant;

use areyto_api::ByteStream;
use areyto_api::cibucan::outlet::OutletInfo;
use areyto_api::cibucan::unit::{flags, unit_of_vec};
use areyto_api::cibucan::{Open, Run, Signal};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::output::{Engine, Lent, Output, OutputAsk, OutputItem, Wanted};
use areyto_api::testing::mocks::MockLent;
use areyto_content_streams::cues::{Stretch, UNIT_MS};
use areyto_content_video::CueOutput;
use areyto_core::Store as _;
use areyto_server::api::item_ref;
use cibucan_ffmpeg::steps::sample::{self, Cue, CueTrack, Drawn, Sample};
use cibucan_ffmpeg::{FfmpegConfig, FfmpegStep};
use cibucan_media::forms::{PacketDescription, TimeBase};
use ffmpeg_next as ffmpeg;
use serde_json::Value as Json;

use super::{Folder, Lab, library_of};

/// The id of the output that gives subtitles.
const OUTPUT: &str = "areyto_output_video_cues";
/// How long the films are, and their pictures a second.
const SECONDS: u32 = 100;
const RATE: u32 = 25;
/// When each subtitle event begins and how long it lasts, in milliseconds on the pictures' clock.
const SAID: [(u64, u64); 5] = [
    (2_000, 2_000),
    (12_000, 2_000),
    (28_000, 5_000),
    (45_000, 2_000),
    (92_000, 2_000),
];
const ENGLISH: [&str; 5] = ["one", "two", "across", "four", "five"];
const SPANISH: [&str; 5] = ["uno", "dos", "cruza", "cuatro", "cinco"];
const GERMAN: [&str; 5] = ["eins", "zwei", "quer", "vier", "drei"];
/// Which of the events each of the film's units shows.
const UNITS: [&[usize]; 4] = [&[0, 1, 2], &[2, 3], &[], &[4]];

/// The worker program, started through a link in `folder`, where it looks for what a test tells it.
pub fn worker_in(folder: &Path) -> PathBuf {
    let real = Path::new(env!("CARGO_BIN_EXE_areyto-ffmpeg-tests-worker"));
    std::fs::create_dir_all(folder).expect("a folder");
    let linked = folder.join(real.file_name().expect("a program"));
    // A link: a copy just written may not be started while another test's process holds it open.
    #[cfg(unix)]
    std::os::unix::fs::symlink(real, &linked).expect("a link");
    #[cfg(not(unix))]
    std::fs::copy(real, &linked).expect("a copy");
    linked
}

/// Where the picture of the `at`-th event is drawn, which tells the pictures apart.
fn left(at: usize) -> u16 {
    10 + 20 * at as u16
}

/// A track of text in `codec` saying `words`.
fn worded(codec: &str, language: &str, words: &[&str; 5]) -> CueTrack {
    let cues: Vec<Cue> = SAID
        .iter()
        .zip(words)
        .map(|(&(at, lasts), text)| Cue {
            at_ms: at as i64,
            for_ms: lasts as u32,
            text: (*text).to_string(),
            drawn: Vec::new(),
        })
        .collect();
    let mut track = sample::cue_track(codec, (320, 180), &cues).expect("a track of text");
    track.description.language = Some(language.to_string());
    track
}

/// A track of DVD pictures: a box at each event's place.
fn dvd() -> CueTrack {
    let (width, height) = (100, 20);
    let indices: Vec<u8> = (0..height)
        .flat_map(|row| {
            (0..width).map(move |column| {
                let border = row < 2 || column < 2 || row >= height - 2 || column >= width - 2;
                if border { 1 } else { 2 }
            })
        })
        .collect();
    let cues: Vec<Cue> = SAID
        .iter()
        .enumerate()
        .map(|(n, &(at, lasts))| Cue {
            at_ms: at as i64,
            for_ms: lasts as u32,
            text: String::new(),
            drawn: vec![Drawn {
                x: u32::from(left(n)),
                y: 150,
                width,
                height,
                colours: vec![[0, 0, 0, 0], [255, 255, 255, 255], [0, 0, 0, 255]],
                indices: indices.clone(),
                forced: false,
            }],
        })
        .collect();
    sample::cue_track("dvd_subtitle", (320, 180), &cues).expect("a track of pictures")
}

/// The segments of a Blu-ray display set (`hdmv_pgs_subtitle`): a white box of 100 by 20 at `x`, or with none,
/// nothing, which clears the screen. Each set carries all it needs.
fn display_set(number: u16, x: Option<u16>) -> Segments {
    let (width, height, y) = (100u16, 20u16, 150u16);
    let mut composition = Vec::new();
    composition.extend(320u16.to_be_bytes());
    composition.extend(180u16.to_be_bytes());
    composition.push(0x10);
    composition.extend(number.to_be_bytes());
    let begins = if x.is_some() { 0x80 } else { 0 };
    composition.extend([begins, 0, 0, u8::from(x.is_some())]);
    let mut windows = vec![u8::from(x.is_some())];
    if let Some(x) = x {
        // Object 0 in window 0, no flags.
        composition.extend([0, 0, 0, 0]);
        composition.extend(x.to_be_bytes());
        composition.extend(y.to_be_bytes());
        windows.push(0);
        for of in [x, y, width, height] {
            windows.extend(of.to_be_bytes());
        }
    }
    let mut segments = vec![(0x16, composition), (0x17, windows)];
    if x.is_some() {
        // Entry 1: white, opaque.
        segments.push((0x14, vec![0, 0, 1, 235, 128, 128, 255]));
        // Each row is one run of colour 1, then the end of the row.
        let [high, low] = width.to_be_bytes();
        let row = [0, 0xc0 | high, low, 1, 0, 0];
        let coded = row.repeat(usize::from(height));
        let mut object = vec![0, 0, 0, 0xc0];
        object.extend(&(coded.len() as u32 + 4).to_be_bytes()[1..]);
        object.extend(width.to_be_bytes());
        object.extend(height.to_be_bytes());
        object.extend(coded);
        segments.push((0x15, object));
    }
    segments.push((0x80, Vec::new()));
    segments
}

/// A display set's segments, each its type and its bytes.
type Segments = Vec<(u8, Vec<u8>)>;

/// Each display set of the events, and when it comes: one that shows, and one that clears.
fn display_sets() -> Vec<(u64, Segments)> {
    SAID.iter()
        .enumerate()
        .flat_map(|(n, &(at, lasts))| {
            let number = 2 * n as u16;
            [
                (at, display_set(number, Some(left(n)))),
                (at + lasts, display_set(number + 1, None)),
            ]
        })
        .collect()
}

/// A segment as it is carried: its kind, its length, itself.
fn segment(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend((payload.len() as u16).to_be_bytes());
    bytes.extend(payload);
    bytes
}

/// A track of Blu-ray pictures in a container, its packets `made` from each display set.
fn blu_ray(made: impl Fn(Vec<(u8, Vec<u8>)>) -> Vec<u8>) -> CueTrack {
    let packets = display_sets()
        .into_iter()
        .map(|(at, segments)| {
            let mut unit = unit_of_vec(made(segments));
            unit.set_place(at as i64, 0);
            unit.set_order(at as i64);
            unit.set_flags(unit.flags() | flags::BEGINS);
            unit
        })
        .collect();
    CueTrack {
        description: PacketDescription {
            codec: "hdmv_pgs_subtitle".to_string(),
            medium: "text".to_string(),
            time_base: TimeBase::of(1, 1000),
            ..PacketDescription::default()
        },
        packets,
    }
}

fn pgs() -> CueTrack {
    blu_ray(|segments| {
        segments
            .iter()
            .flat_map(|(kind, payload)| segment(*kind, payload))
            .collect()
    })
}

/// A film of [`SECONDS`] in `container` with `tracks`, written again as `muxer` so that it says its length and where
/// it can be begun.
fn film_of(container: &str, tracks: Vec<CueTrack>, muxer: &str) -> Vec<u8> {
    let sample = Sample {
        pictures: RATE * SECONDS,
        ..Sample::new(container, 320, 180)
    };
    let stream = sample::make_with(&library_of(), &sample, tracks).expect("a film");
    whole(&stream, muxer)
}

/// Files for FFmpeg to read and write, gone when done with.
fn scratch() -> (Folder, PathBuf) {
    let folder = Folder::new();
    let inside = folder.0.join("media");
    std::fs::create_dir_all(&inside).expect("a folder");
    (folder, inside)
}

/// `bytes`, a container, written again as `muxer` with every track it has.
pub fn whole(bytes: &[u8], muxer: &str) -> Vec<u8> {
    whole_with(bytes, muxer, &[])
}

/// As [`whole`], with `chapters`: each its title, and where it begins and ends in milliseconds.
pub fn whole_with(bytes: &[u8], muxer: &str, chapters: &[(&str, i64, i64)]) -> Vec<u8> {
    let (_folder, inside) = scratch();
    let (from, to) = (inside.join("from"), inside.join("to"));
    std::fs::write(&from, bytes).expect("written");
    let mut input = ffmpeg::format::input(&from).expect("read back");
    let mut output = ffmpeg::format::output_as(&to, muxer).expect("a muxer");
    let mut bases = Vec::new();
    for stream in input.streams() {
        let mut made = output
            .add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))
            .expect("a track");
        made.set_parameters(stream.parameters());
        made.set_time_base(stream.time_base());
        made.set_metadata(stream.metadata().to_owned());
        bases.push(stream.time_base());
    }
    for (number, (title, begins, ends)) in (1..).zip(chapters) {
        output
            .add_chapter(number, (1, 1000), *begins, *ends, title)
            .expect("a chapter");
    }
    output.write_header().expect("a header");
    let written: Vec<_> = output.streams().map(|stream| stream.time_base()).collect();
    for (stream, mut packet) in input.packets() {
        let at = stream.index();
        packet.rescale_ts(bases[at], written[at]);
        packet.set_position(-1);
        packet.set_stream(at);
        packet.write_interleaved(&mut output).expect("a packet");
    }
    output.write_trailer().expect("an end");
    drop(output);
    std::fs::read(&to).expect("read")
}

/// How far the film's clock is from the one its events were made on, in milliseconds: where its 501st picture is, less
/// the 20 s it was made at. A later picture than the first, which a container may leave at 0 while it moves the rest.
fn moved_by(film: &[u8]) -> f64 {
    let (_folder, inside) = scratch();
    let path = inside.join("film");
    std::fs::write(&path, film).expect("written");
    let mut input = ffmpeg::format::input(&path).expect("read back");
    let (picture, base) = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .map(|stream| (stream.index(), f64::from(stream.time_base())))
        .expect("a picture");
    let mut times: Vec<i64> = input
        .packets()
        .filter(|(stream, _)| stream.index() == picture)
        .filter_map(|(_, packet)| packet.pts())
        .collect();
    times.sort_unstable();
    assert_eq!(times.len(), (RATE * SECONDS) as usize, "every picture");
    times[500] as f64 * base * 1_000.0 - 20_000.0
}

/// What a stretch shows: each screen with something on it, its words or its pictures' places, when it begins, and when
/// it ends where the stretch tells: by its own end, else by the next screen.
fn shown(stretch: &Stretch) -> Vec<(String, u64, Option<u64>)> {
    stretch
        .screens
        .iter()
        .enumerate()
        .filter(|(_, shown)| !shown.screen.is_clear())
        .map(|(n, shown)| {
            let what = if shown.screen.pictures.is_empty() {
                shown.screen.text()
            } else {
                let places: Vec<String> = shown
                    .screen
                    .pictures
                    .iter()
                    .map(|picture| format!("picture at {}", picture.x))
                    .collect();
                places.join(" and ")
            };
            let next = stretch.screens.get(n + 1).map(|next| next.at_ms);
            (what, shown.at_ms, shown.end_ms.or(next))
        })
        .collect()
}

fn words(of: [&'static str; 5]) -> impl Fn(usize) -> String {
    move |n| of[n].to_string()
}

fn pictures(n: usize) -> String {
    format!("picture at {}", left(n))
}

/// Holds what `unit` answered to the events it shows, named by `what`, at their times moved by `moved`.
fn holds(unit: usize, body: &[u8], what: &dyn Fn(usize) -> String, moved: f64) {
    let stretch = Stretch::of(body).expect("a stretch");
    assert_eq!(stretch.from_ms, unit as u64 * UNIT_MS);
    let shown = shown(&stretch);
    let names: Vec<&str> = shown.iter().map(|(name, _, _)| name.as_str()).collect();
    let expected: Vec<String> = UNITS[unit].iter().map(|&n| what(n)).collect();
    assert_eq!(names, expected, "unit {unit}: {stretch:?}");
    if expected.is_empty() {
        assert!(stretch.screens.is_empty(), "{stretch:?}");
    }
    for ((name, at, end), &n) in shown.iter().zip(UNITS[unit]) {
        let (made_at, lasts) = SAID[n];
        let begins = made_at as f64 + moved;
        assert!(
            (*at as f64 - begins).abs() <= 2.0,
            "{name} of unit {unit} at {at}, the pictures say {begins}"
        );
        let ends = begins + lasts as f64;
        match end {
            // A DVD's picture says its end in steps of about 11 ms.
            Some(end) => assert!(
                (*end as f64 - ends).abs() <= 20.0,
                "{name} of unit {unit} ends at {end}, the pictures say {ends}"
            ),
            None => assert!(
                ends > stretch.to_ms as f64,
                "{name} of unit {unit} has no end: {stretch:?}"
            ),
        }
    }
}

/// The address of `unit` of an offer.
fn address(offer: &Json, unit: usize) -> String {
    let first = offer["path"].as_str().expect("a path");
    first.replace("&unit=0", &format!("&unit={unit}"))
}

impl Lab {
    /// A GET with the key: the addresses of outputs carry no ticket.
    pub fn read(&self, path: &str) -> (u16, Vec<u8>) {
        let mut answer = self
            .agent
            .get(&format!("{}{path}", self.server.url()))
            .header("Authorization", &format!("Bearer {}", self.key))
            .call()
            .expect("an answer");
        let body = answer.body_mut().read_to_vec().expect("a body");
        (answer.status().as_u16(), body)
    }

    /// The ref of the film named `name`.
    pub fn film_ref(&self, name: &str) -> String {
        item_ref(&format!("lab:lab:{name}"))
    }

    /// The subtitle offers of the film named `name`.
    fn subtitles(&self, name: &str) -> Vec<Json> {
        let (status, body) = self.read(&format!("/api/v1/items/{}/outputs", self.film_ref(name)));
        let said: Json = serde_json::from_slice(&body).expect("an answer in JSON");
        assert_eq!(status, 200, "{said}");
        said["offers"]
            .as_array()
            .expect("offers")
            .iter()
            .filter(|offer| offer["provider"] == OUTPUT)
            .cloned()
            .collect()
    }

    /// Asks `units` of `offer` in that order and holds each to what it shows; the bytes of each, by unit.
    fn units(
        &self,
        offer: &Json,
        units: [usize; 4],
        what: &dyn Fn(usize) -> String,
        moved: f64,
    ) -> [Vec<u8>; 4] {
        let mut bytes: [Vec<u8>; 4] = Default::default();
        for unit in units {
            let (status, body) = self.read(&address(offer, unit));
            assert_eq!(status, 200, "{unit}: {}", String::from_utf8_lossy(&body));
            holds(unit, &body, what, moved);
            bytes[unit] = body;
        }
        bytes
    }
}

#[test]
fn each_stretch_of_a_matroska_film_holds_what_shows_during_it() {
    let tracks = vec![
        worded("subrip", "eng", &ENGLISH),
        worded("ass", "spa", &SPANISH),
        pgs(),
        dvd(),
    ];
    let film = film_of("video/x-matroska", tracks, "matroska");
    let moved = moved_by(&film);
    let name = "Film (2010).mkv";
    let one = Lab::engine(&[(name, &film)], &[], true);
    let offers = one.subtitles(name);
    let said: Vec<_> = offers
        .iter()
        .map(|offer| {
            (
                offer["measures"]["track"].as_u64(),
                offer["measures"]["content"].as_str(),
                offer["units"].as_u64(),
            )
        })
        .collect();
    let four = Some(4);
    assert_eq!(
        said,
        [
            (Some(0), Some("text"), four),
            (Some(1), Some("text"), four),
            (Some(2), Some("pictures"), four),
            (Some(3), Some("pictures"), four),
        ],
        "{offers:?}"
    );
    assert_eq!(offers[0]["measures"]["language"], "eng");
    assert_eq!(offers[1]["measures"]["language"], "spa");

    let (english, spanish) = (words(ENGLISH), words(SPANISH));
    let what: [&dyn Fn(usize) -> String; 4] = [&english, &spanish, &pictures, &pictures];
    // Another node, asked in another order: what was asked before changes nothing.
    let other = Lab::engine(&[(name, &film)], &[], true);
    let again = other.subtitles(name);
    for ((offer, again), what) in offers.iter().zip(&again).zip(what) {
        // The second first: a jump into the middle of the event across the border.
        let first = one.units(offer, [1, 3, 0, 2], what, moved);
        let second = other.units(again, [2, 0, 3, 1], what, moved);
        assert!(first == second, "the units differ: {offer}");
    }
}

#[test]
fn each_stretch_of_an_mp4_film_keeps_the_pictures_times() {
    let tracks = vec![worded("mov_text", "eng", &ENGLISH)];
    let film = film_of("video/mp4", tracks, "mp4");
    let moved = moved_by(&film);
    let name = "Film (2011).mp4";
    let lab = Lab::engine(&[(name, &film)], &[], true);
    let offers = lab.subtitles(name);
    assert_eq!(offers.len(), 1, "{offers:?}");
    assert_eq!(offers[0]["measures"]["content"], "text");
    lab.units(&offers[0], [1, 3, 0, 2], &words(ENGLISH), moved);
}

/// `ms` as hours, minutes, seconds and milliseconds, the milliseconds after `mark`.
fn clock(ms: u64, mark: char) -> String {
    format!(
        "{:02}:{:02}:{:02}{mark}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000
    )
}

/// The same events as files beside a film, each in its format.
fn files() -> [(&'static str, Vec<u8>); 4] {
    let srt: String = SAID
        .iter()
        .zip(ENGLISH)
        .enumerate()
        .map(|(n, (&(at, lasts), text))| {
            let (from, to) = (clock(at, ','), clock(at + lasts, ','));
            format!("{}\n{from} --> {to}\n{text}\n\n", n + 1)
        })
        .collect();
    let mut ass = String::from(
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize\n\
         Style: Default,Arial,16\n\n[Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );
    for (&(at, lasts), text) in SAID.iter().zip(SPANISH) {
        let short = |ms: u64| {
            format!(
                "{}:{:02}:{:02}.{:02}",
                ms / 3_600_000,
                ms / 60_000 % 60,
                ms / 1_000 % 60,
                ms % 1_000 / 10
            )
        };
        let (from, to) = (short(at), short(at + lasts));
        ass.push_str(&format!("Dialogue: 0,{from},{to},Default,,0,0,0,,{text}\n"));
    }
    let mut vtt = String::from("WEBVTT\n\n");
    for (&(at, lasts), text) in SAID.iter().zip(GERMAN) {
        let (from, to) = (clock(at, '.'), clock(at + lasts, '.'));
        vtt.push_str(&format!("{from} --> {to}\n{text}\n\n"));
    }
    // A `.sup` file: each segment after its mark and its time, on a clock of 90 kHz.
    let sup: Vec<u8> = display_sets()
        .into_iter()
        .flat_map(|(at, segments)| {
            segments.into_iter().flat_map(move |(kind, payload)| {
                let mut bytes = b"PG".to_vec();
                bytes.extend((at as u32 * 90).to_be_bytes());
                bytes.extend([0; 4]);
                bytes.extend(segment(kind, &payload));
                bytes
            })
        })
        .collect();
    [
        ("Film (2012).en.srt", srt.into_bytes()),
        ("Film (2012).es.forced.ass", ass.into_bytes()),
        ("Film (2012).de.vtt", vtt.into_bytes()),
        ("Film (2012).fr.sup", sup),
    ]
}

#[test]
fn each_stretch_of_a_file_beside_a_film_holds_what_shows_during_it() {
    let film = film_of("video/x-matroska", Vec::new(), "matroska");
    let name = "Film (2012).mkv";
    let files = files();
    let mut media: Vec<(&str, &[u8])> = vec![(name, &film)];
    media.extend(files.iter().map(|(name, bytes)| (*name, bytes.as_slice())));
    let lab = Lab::engine(&media, &[], true);
    let offers = lab.subtitles(name);
    assert_eq!(offers.len(), 4, "{offers:?}");
    let (english, spanish, german) = (words(ENGLISH), words(SPANISH), words(GERMAN));
    let what: [&dyn Fn(usize) -> String; 4] = [&english, &spanish, &german, &pictures];
    for ((file, _), what) in files.iter().zip(what) {
        let offer = offers
            .iter()
            .find(|offer| offer["beside"] == *file)
            .unwrap_or_else(|| panic!("no offer for {file}: {offers:?}"));
        assert_eq!(
            offer["measures"]["forced"] == true,
            file.contains("forced"),
            "{offer}"
        );
        // A file's times are its own: it is beside the film, not in it.
        lab.units(offer, [1, 3, 0, 2], what, 0.0);
    }
}

#[test]
fn what_cannot_be_read_is_said_in_words() {
    let garbled = blu_ray(|_| vec![0x5a; 64]);
    let tracks = vec![worded("subrip", "eng", &ENGLISH), garbled];
    let film = film_of("video/x-matroska", tracks, "matroska");
    let other = film_of(
        "video/x-matroska",
        vec![worded("subrip", "eng", &ENGLISH)],
        "matroska",
    );
    let (name, second) = ("Film (2013).mkv", "Film (2014).mkv");
    let lab = Lab::engine(&[(name, &film), (second, &other)], &[], true);
    let offers = lab.subtitles(name);
    assert_eq!(offers.len(), 2, "{offers:?}");

    let refused = |path: &str| {
        let (status, body) = lab.read(path);
        let said: Json = serde_json::from_slice(&body).expect("a refusal in JSON");
        assert_eq!(status, 406, "{path}: {said}");
        assert_eq!(said["code"], "not_acceptable", "{said}");
        assert!(said["error"].as_str().is_some_and(|why| !why.is_empty()));
    };
    // A unit it does not have, a key of another film, a track that is not there.
    refused(&address(&offers[0], 4));
    let (here, there) = (lab.film_ref(name), lab.film_ref(second));
    refused(&address(&offers[0], 0).replace(&here, &there));
    refused(&address(&offers[0], 0).replace("%3At0.", "%3At7."));

    // The engine passes over what it cannot decode, so a track of nothing it can read shows nothing.
    let (status, body) = lab.read(&address(&offers[1], 0));
    println!(
        "a garbled track: {status} {}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(status, 200);
    assert_eq!(Stretch::of(&body).expect("a stretch").screens, []);

    // The film's middle and what follows is lost; its head and its index stay.
    let path = lab.folder().join("media").join(name);
    let mut damaged = std::fs::read(&path).expect("the film");
    let (from, to) = (damaged.len() * 45 / 100, damaged.len() * 75 / 100);
    damaged[from..to].fill(0);
    std::fs::write(&path, damaged).expect("written");
    let (status, body) = lab.read(&address(&offers[0], 2));
    let said = String::from_utf8_lossy(&body);
    println!("a damaged film: {status} {said}");
    assert_eq!(status, 502, "{said}");
    assert!(said.contains("could not be read"), "{said}");
}

/// Says a test ended however it did, so the worker is not left waiting on it.
struct LetGo(PathBuf);

impl Drop for LetGo {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("hold"));
        let _ = std::fs::remove_file(self.0.join("held"));
    }
}

#[test]
fn a_worker_ended_in_the_middle_of_a_stretch_is_said_in_words_and_the_server_goes_on() {
    let film = film_of(
        "video/x-matroska",
        vec![worded("subrip", "eng", &ENGLISH)],
        "matroska",
    );
    let moved = moved_by(&film);
    let name = "Film (2015).mkv";
    let lab = Lab::engine(&[(name, &film)], &[], true);
    let offer = lab.subtitles(name).remove(0);
    let folder = lab.folder().join("worker");
    let let_go = LetGo(folder.clone());
    std::fs::write(folder.join("hold"), b"").expect("written");

    std::thread::scope(|threads| {
        let asked = threads.spawn(|| lab.read(&address(&offer, 0)));
        let held = folder.join("held");
        let started = Instant::now();
        while !held.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(60) && !asked.is_finished(),
                "no worker began"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let id = std::fs::read_to_string(&held).expect("its process");
        let id = sysinfo::Pid::from_u32(id.parse().expect("a number"));
        let mut system = sysinfo::System::new();
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[id]), true);
        assert!(system.process(id).expect("the worker").kill(), "ended");
        let (status, body) = asked.join().expect("an answer");
        let said = String::from_utf8_lossy(&body);
        println!("a worker ended: {status} {said}");
        assert_eq!(status, 502, "{said}");
        assert!(said.contains("worker"), "{said}");
    });
    drop(let_go);
    let (status, body) = lab.read(&address(&offer, 0));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    holds(0, &body, &words(ENGLISH), moved);
}

/// A loan of a film's bytes and of the engine, which counts what is read of the film.
#[derive(Clone)]
struct Loan {
    lent: MockLent,
    read: Arc<AtomicU64>,
}

impl Loan {
    fn of(film: &[u8]) -> Loan {
        let config = FfmpegConfig {
            mode: Some("library".to_string()),
            ..FfmpegConfig::default()
        };
        let step = FfmpegStep::try_from(config).expect("the engine");
        Loan {
            lent: MockLent::new(film.to_vec()).with_step("cues", Arc::new(step)),
            read: Arc::default(),
        }
    }

    fn lend(&self) -> Object<dyn Lent> {
        self.clone().into_object()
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
        self.lent.lend().run(engine, open, wake)
    }

    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(Vec::new())
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        self.lent.lend().recall(name)
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.lent.lend().remember(name, bytes)
    }
}

/// Each unit of every subtitle track of the film named `name`, asked of the provider alone: how much of the film was
/// read for it and how long it took.
fn counted(lab: &Lab, name: &str, film: &[u8]) -> Vec<(u64, usize, u64, Duration)> {
    let item = lab
        .node
        .store()
        .item(&format!("lab:lab:{name}"))
        .expect("read")
        .expect("the film");
    let item = OutputItem {
        id: item.id,
        content_type: item.content_type,
        item_kind: item.item_kind,
        format: item.format,
        shape: item.shape,
        facets: Map::new(),
        beside: Vec::new(),
    };
    let loan = Loan::of(film);
    let offers = CueOutput
        .offers(item.clone(), OutputAsk::default(), loan.lend())
        .expect("offers")
        .offers;
    let mut all = Vec::new();
    for (track, offer) in (0u64..).zip(&offers) {
        for unit in 0..offer.units.expect("units") {
            let before = loan.read.load(Ordering::Relaxed);
            let started = Instant::now();
            let wanted = Wanted {
                key: offer.key.clone(),
                unit: Some(unit),
                options: Map::new(),
            };
            let mut stream = CueOutput
                .open(item.clone(), wanted, loan.lend())
                .expect("a unit");
            let took = started.elapsed();
            let mut bytes = 0;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let got = stream.read(&mut buffer).expect("its bytes");
                if got <= 0 {
                    break;
                }
                bytes += got as usize;
            }
            let read = loan.read.load(Ordering::Relaxed) - before;
            println!(
                "track {track}, unit {unit}: {read} bytes of {} read, {bytes} answered, {} ms",
                film.len(),
                took.as_millis()
            );
            all.push((unit, bytes, read, took));
        }
    }
    all
}

#[test]
fn a_stretch_reads_only_what_is_around_it() {
    let film = film_of(
        "video/x-matroska",
        vec![worded("subrip", "eng", &ENGLISH)],
        "matroska",
    );
    let name = "Film (2016).mkv";
    let lab = Lab::engine(&[(name, &film)], &[], false);
    let units = counted(&lab, name, &film);
    assert_eq!(units.len(), 4);
    // The film is 100 s: the first reading ends at the event past it, and the empty one begins at its 50th second and
    // ends at the event at its 92nd.
    for (unit, _, read, _) in units {
        let most = film.len() as u64 * 60 / 100;
        assert!(read > 0 && read < most, "unit {unit} read {read}");
    }
}

#[test]
#[ignore = "measures: cargo test --release --manifest-path testing/ffmpeg/Cargo.toml -- --ignored --nocapture measure"]
fn measure_subtitles() {
    let sample = Sample {
        pictures: RATE * 120,
        bit_rate: Some(8_000_000),
        sound_encoder: "ac3".to_string(),
        channels: 6,
        ..Sample::new("video/x-matroska", 1920, 1080)
    };
    let tracks = vec![worded("subrip", "eng", &ENGLISH), pgs()];
    let stream = sample::make_with(&library_of(), &sample, tracks).expect("a film");
    let film = whole(&stream, "matroska");
    println!("1080p, {} MB a minute", film.len() / 2_000_000);
    let name = "Film (2017).mkv";
    let lab = Lab::engine(&[(name, &film)], &[], false);
    counted(&lab, name, &film);
    // As a client asks, with the engine in its worker.
    let lab = Lab::engine(&[(name, &film)], &[], true);
    let offer = lab.subtitles(name).remove(0);
    for unit in 0..4 {
        let started = Instant::now();
        let (status, _) = lab.read(&address(&offer, unit));
        assert_eq!(status, 200);
        let first = started.elapsed().as_millis();
        let started = Instant::now();
        lab.read(&address(&offer, unit));
        println!(
            "unit {unit} asked of the server: {first} ms, kept {} ms",
            started.elapsed().as_millis()
        );
    }
}
