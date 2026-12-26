//! Films and sound converted as they are watched: the choices `POST /api/v1/items/{id}/playback` offers for them, and
//! the playlist and segments under `/api/v1/items/{id}/hls/{ticket}/{way}/`. The engine is the tests' own, which hands
//! on what each block of a film holds, so these run where there is no real one.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::source::{Entry, EntryPage, SourceInfo};
use areyto_api::testing::mocks::{MemorySource, MockStream};
use areyto_api::{ByteStream, Source};
use areyto_server::config::Convert;
use areyto_server::plugins::PluginHost;
use serde_json::{Value as Json, json};
use support::films::{Film, Films, begun};
use support::{Answer, Lab};

/// The film `halting` serves, and the byte its reading fails at.
static HALTING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static FAILS_AT: AtomicU64 = AtomicU64::new(u64::MAX);

/// A source whose one file cannot be read past [`FAILS_AT`].
#[derive(Debug, Clone, Default, Provider)]
#[provider(Source, crate = ::areyto_api::guatiao, id = "test_halting", name = "Halting")]
struct Halting;

impl Halting {
    fn inner() -> MemorySource {
        let film = HALTING.lock().expect("the film");
        MemorySource::with_files([("film.mkv", film.as_slice())])
    }
}

impl Source for Halting {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Halting::inner().describe()
    }
    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        Halting::inner().list(cursor)
    }
    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        Halting::inner().stat(key)
    }
    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = key;
        let mut inner = MockStream::new(HALTING.lock().expect("the film").clone());
        inner.seek(offset)?;
        Ok(HaltingStream { inner, at: offset }.into_object())
    }
}

struct HaltingStream {
    inner: MockStream,
    at: u64,
}

impl ByteStream for HaltingStream {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let left = FAILS_AT.load(Ordering::SeqCst).saturating_sub(self.at);
        // The cues lie at the end: they are read, and only the film's middle is not.
        let past = self.at > FAILS_AT.load(Ordering::SeqCst).saturating_add(400_000);
        if left == 0 && !past {
            return Err(areyto_api::error::gone("the disk stopped"));
        }
        let room = match past {
            true => dst.len(),
            false => dst.len().min(usize::try_from(left).unwrap_or(usize::MAX)),
        };
        let got = self.inner.read(&mut dst[..room])?;
        self.at += got.unsigned_abs();
        Ok(got)
    }
    fn size(&mut self) -> Result<i64, ProviderError> {
        self.inner.size()
    }
    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.at = self.inner.seek(offset)?;
        Ok(self.at)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-convert-tests",
    version = "0.0.0",
    providers = [Films, Halting]
);

fn link(host: &mut PluginHost) {
    host.register_local("convert-tests", library)
        .expect("linked");
}

/// A clock the test moves.
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn on(lab: &Lab) -> Clock {
        let clock = Arc::new(AtomicI64::new(lab.node.now()));
        let held = Arc::clone(&clock);
        lab.node
            .set_clock(Arc::new(move || held.load(Ordering::SeqCst)));
        Clock(clock)
    }

    fn pass(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

/// A lab converting at most `at_once` things, its library of `films`.
fn lab(name: &str, at_once: u32, films: &[(&str, &Film)]) -> Lab {
    let settings = Convert {
        at_once: Some(at_once),
        ..Convert::default()
    };
    let lab = Lab::converting(name, settings, link);
    let made: Vec<(&str, Vec<u8>)> = films.iter().map(|(n, f)| (*n, f.matroska())).collect();
    let files: Vec<(&str, &[u8])> = made.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    lab.library(&files);
    lab.scan();
    lab
}

/// What a browser with its own playlists says it plays.
fn browser() -> Json {
    json!([
        { "format": "video/mp4; codecs=\"avc1.640028,mp4a.40.2\"" },
        { "format": "application/vnd.apple.mpegurl; codecs=\"avc1.640028,mp4a.40.2\"" }
    ])
}

fn ask(lab: &Lab, id: &str, body: &Json) -> Json {
    let path = format!("/api/v1/items/{}/playback", support::item_ref(id));
    let answer = lab.post(&path, body);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

/// The first choice a browser takes of `id`.
fn choice(lab: &Lab, id: &str) -> Json {
    let body = ask(lab, id, &json!({ "takes": browser() }));
    taken(&body)
}

fn taken(body: &Json) -> Json {
    body["choices"]
        .as_array()
        .expect("choices")
        .iter()
        .find(|c| c["takes"] == true)
        .unwrap_or_else(|| panic!("nothing is taken: {body}"))
        .clone()
}

fn path_of(choice: &Json) -> String {
    choice["path"].as_str().expect("a path").to_string()
}

/// A way of an item as somebody watches it: its playlist's address, which its segments lie beside.
struct Watched<'a> {
    lab: &'a Lab,
    index: String,
}

impl<'a> Watched<'a> {
    fn of(lab: &'a Lab, choice: &Json) -> Watched<'a> {
        Watched {
            lab,
            index: path_of(choice),
        }
    }

    /// The length of each segment listed, in milliseconds.
    fn lengths(&self) -> Vec<u64> {
        let answer = self.lab.get_as(&self.index, None, &[]);
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(
            answer.header("content-type"),
            Some("application/vnd.apple.mpegurl")
        );
        let text = answer.text();
        assert!(text.starts_with("#EXTM3U\n"), "{text}");
        assert!(text.contains("#EXT-X-PLAYLIST-TYPE:VOD\n"), "{text}");
        assert!(text.ends_with("#EXT-X-ENDLIST\n"), "{text}");
        let named: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        let numbered: Vec<String> = (0..named.len()).map(|n| format!("{n}.ts")).collect();
        assert_eq!(named, numbered);
        text.lines()
            .filter_map(|l| l.strip_prefix("#EXTINF:")?.strip_suffix(','))
            .map(|s| (s.parse::<f64>().expect("seconds") * 1_000.0).round() as u64)
            .collect()
    }

    fn ask(&self, number: usize) -> Answer {
        let path = self.index.replace("index.m3u8", &format!("{number}.ts"));
        self.lab.get_as(&path, None, &[])
    }

    fn segment(&self, number: usize) -> Vec<u8> {
        let answer = self.ask(number);
        assert_eq!(answer.status, 200, "segment {number}: {}", answer.text());
        assert_eq!(answer.header("content-type"), Some("video/mp2t"));
        assert_eq!(answer.body[0], 0x47, "whole packets");
        answer.body
    }
}

fn running(lab: &Lab) -> usize {
    lab.node.conversions().expect("conversions").running()
}

/// Waits until `count` conversions run: those told to end are over within a moment.
fn come_to(lab: &Lab, count: usize) {
    let started = Instant::now();
    while running(lab) != count {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{} conversions run, not {count}",
            running(lab)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn sound_a_browser_lacks_is_converted_and_the_picture_handed_on() {
    let film = Film::common(60_000);
    let lab = lab("convert-common", 2, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let body = ask(&lab, &id, &json!({ "takes": browser() }));
    let choices = body["choices"].as_array().expect("choices");
    assert_eq!(choices[1]["how"], "original", "{body}");
    assert_eq!(choices[1]["takes"], false);
    let sound = &choices[0];
    assert_eq!(sound["how"], "converted", "{body}");
    assert_eq!(sound["takes"], true);
    assert_eq!(sound["seek"], "time");
    assert_eq!(
        sound["format"],
        "application/vnd.apple.mpegurl; codecs=\"avc1.640028,mp4a.40.2\""
    );
    assert_eq!(
        sound["changes"],
        json!([
            "sound converted from AC-3 to AAC",
            "sound mixed from 5.1 to stereo"
        ])
    );
    assert_eq!(sound["limits"]["max_height"], 1080);
    assert_eq!(sound["limits"]["max_channels"], 2);
    assert!(path_of(sound).contains("/v0copy-a0aac-c2/"), "{sound}");

    // The playlist is of the whole film, from its places, and begins nothing.
    let watched = Watched::of(&lab, sound);
    let lengths = watched.lengths();
    assert_eq!(lengths.iter().sum::<u64>(), film.duration_ms);
    assert!(lengths[..lengths.len() - 1].iter().all(|l| *l >= 2_000));
    assert_eq!(running(&lab), 0);

    // The first, the last and a middle one, then all: by two people, out of order.
    let last = lengths.len() - 1;
    let other = Watched::of(&lab, &choice(&lab, &id));
    let mut made = vec![Vec::new(); lengths.len()];
    for number in [0, last, last / 2] {
        made[number] = watched.segment(number);
    }
    for number in (0..=last).rev() {
        assert_eq!(other.segment(number), watched.segment(number), "{number}");
        made[number] = other.segment(number);
    }
    let whole = made.concat();
    assert_eq!(begun(&whole, true), film.times(), "every picture once");
    assert_eq!(begun(&whole, false), film.times(), "every sound once");

    // Begun at the start and watched through, the segments are the same.
    let again = self::lab("convert-common-again", 1, &[("film.mkv", &film)]);
    let id = again.ids("kind:video").remove(0);
    let through = Watched::of(&again, &choice(&again, &id));
    for (number, bytes) in made.iter().enumerate() {
        assert_eq!(&through.segment(number), bytes, "{number}");
    }
}

#[test]
fn a_picture_no_browser_has_is_encoded_and_cut_every_two_seconds() {
    let film = Film::on_the_grid(Some("V_MPEG2"), "A_MPEG/L2", 21_000);
    let lab = lab("convert-mpeg2", 2, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let first = choice(&lab, &id);
    assert_eq!(first["how"], "converted");
    let changes = first["changes"].to_string();
    assert!(
        changes.contains("picture converted from MPEG-2 to H.264"),
        "{changes}"
    );
    let watched = Watched::of(&lab, &first);
    let lengths = watched.lengths();
    assert_eq!(lengths.len(), 11);
    assert!(lengths[..10].iter().all(|l| *l == 2_000));
    assert_eq!(lengths[10], 1_000);
    let mut made = vec![Vec::new(); lengths.len()];
    for number in [10, 4, 0, 1, 2, 3, 5, 6, 7, 8, 9] {
        made[number] = watched.segment(number);
    }
    assert_eq!(begun(&made.concat(), true), film.times());

    // A smaller picture only when it is asked for.
    let less = ask(
        &lab,
        &id,
        &json!({ "takes": browser(), "limits": { "max_height": 480, "max_rate_kbps": 1500 } }),
    );
    let less = taken(&less);
    assert_eq!(less["limits"]["max_height"], 480, "{less}");
    assert_eq!(less["limits"]["max_rate_kbps"], 1500);
    assert!(path_of(&less).contains("-h480-r1500"), "{less}");
}

#[test]
fn sound_alone_is_converted_too() {
    let film = Film::on_the_grid(None, "A_AC3", 11_000);
    let lab = lab("convert-sound", 1, &[("concert.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let first = taken(&ask(
        &lab,
        &id,
        &json!({ "takes": [{ "format": "application/vnd.apple.mpegurl; codecs=\"mp4a.40.2\"" }] }),
    ));
    assert!(path_of(&first).contains("/a0aac/"), "{first}");
    let watched = Watched::of(&lab, &first);
    assert_eq!(
        watched.lengths(),
        [2_000, 2_000, 2_000, 2_000, 2_000, 1_000]
    );
    let whole: Vec<u8> = (0..6).flat_map(|n| watched.segment(n)).collect();
    assert_eq!(begun(&whole, false), film.times());
}

#[test]
fn another_sound_track_is_another_way() {
    let mut film = Film::common(12_000);
    film.sounds = vec![("A_AC3", 6), ("A_DTS", 2)];
    let lab = lab("convert-tracks", 1, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let second = taken(&ask(
        &lab,
        &id,
        &json!({ "takes": browser(), "tracks": { "sound": 1 } }),
    ));
    assert!(path_of(&second).contains("-a1aac"), "{second}");
    assert!(
        second["changes"].to_string().contains("from DTS"),
        "{second}"
    );
    assert_eq!(Watched::of(&lab, &second).ask(0).status, 200);
}

#[test]
fn one_conversion_serves_who_watches_near_and_a_seek_far_ahead_ends_it() {
    let film = Film::common(300_000);
    let lab = lab("convert-seek", 3, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let ana = Watched::of(&lab, &choice(&lab, &id));
    let bea = Watched::of(&lab, &choice(&lab, &id));
    ana.segment(0);
    bea.segment(1);
    ana.segment(2);
    assert_eq!(running(&lab), 1, "both watch one conversion");
    // Ana goes far ahead: Bea's goes on.
    ana.segment(60);
    come_to(&lab, 2);
    bea.segment(3);
    // Bea follows: nobody watches the first.
    bea.segment(61);
    come_to(&lab, 1);
    // Back at the start, what was made is there still.
    ana.segment(0);
    assert_eq!(running(&lab), 1, "a kept segment begins nothing");
}

#[test]
fn a_conversion_runs_a_little_ahead_and_ends_when_nobody_asks() {
    let film = Film::common(300_000);
    let lab = lab("convert-idle", 1, &[("film.mkv", &film)]);
    let clock = Clock::on(&lab);
    let id = lab.ids("kind:video").remove(0);
    let watched = Watched::of(&lab, &choice(&lab, &id));
    watched.segment(0);
    let kept = || {
        std::fs::read_dir(lab.state.0.join("segments"))
            .expect("the cache")
            .count()
    };
    // It goes on by itself to 30 s ahead, about a dozen segments, and stops there.
    let started = Instant::now();
    let mut before = (kept(), Instant::now());
    while before.1.elapsed() < Duration::from_millis(500) {
        assert!(started.elapsed() < Duration::from_secs(20), "still going");
        std::thread::sleep(Duration::from_millis(50));
        if kept() != before.0 {
            before = (kept(), Instant::now());
        }
    }
    assert!((8..20).contains(&before.0), "{} segments", before.0);
    clock.pass(29);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(running(&lab), 1, "still wanted");
    clock.pass(2);
    come_to(&lab, 0);
    // Asked again it goes on from where it was.
    watched.segment(before.0 + 1);
    assert_eq!(running(&lab), 1);
}

#[test]
fn at_the_bound_a_conversion_nobody_asked_lately_makes_room() {
    let film = Film::common(300_000);
    let mut other = film.clone();
    other.mark = 9;
    let lab = lab("convert-bound", 1, &[("a.mkv", &film), ("b.mkv", &other)]);
    let clock = Clock::on(&lab);
    let ids = lab.ids("kind:video");
    let first = Watched::of(&lab, &choice(&lab, &ids[0]));
    let second = Watched::of(&lab, &choice(&lab, &ids[1]));
    first.segment(0);
    clock.pass(4);
    let refused = second.ask(0);
    assert_eq!(refused.status, 503, "{}", refused.text());
    assert_eq!(refused.header("retry-after"), Some("6"));
    clock.pass(6);
    second.segment(0);
    come_to(&lab, 1);
    assert_eq!(first.ask(60).status, 503, "now the other is watched");
}

#[test]
fn a_file_that_changed_is_converted_anew() {
    let film = Film::common(20_000);
    let lab = lab("convert-changed", 1, &[("film.mkv", &film)]);
    let clock = Clock::on(&lab);
    let id = lab.ids("kind:video").remove(0);
    let watched = Watched::of(&lab, &choice(&lab, &id));
    let before = watched.segment(1);
    let mut changed = film.clone();
    changed.mark = 9;
    changed.duration_ms = 22_000;
    lab.media.file("film.mkv", &changed.matroska());
    clock.pass(6);
    let after = watched.segment(1);
    assert_ne!(before, after);
    assert!(after.windows(64).any(|w| w == [9; 64]), "the new film's");
}

#[test]
fn a_ticket_opens_its_own_item_while_it_and_its_session_last() {
    let film = Film::common(60_000);
    let lab = lab(
        "convert-tickets",
        1,
        &[("a.mkv", &film), ("b.mkv", &Film::common(30_000))],
    );
    let ids = lab.ids("kind:video");
    let index = path_of(&choice(&lab, &ids[0]));
    let elsewhere = index.replace(&support::item_ref(&ids[0]), &support::item_ref(&ids[1]));
    assert_eq!(lab.get_as(&elsewhere, None, &[]).status, 401);

    // A sign-in that ended stops the next segment.
    lab.node
        .access
        .add_password("ana", "a long secret phrase", &["watchers"])
        .expect("an account");
    lab.node
        .access
        .grant("group:watchers", &["read", "play.stream"])
        .expect("a grant");
    let signed = lab.request(
        "POST",
        "/api/v1/sign-in",
        None,
        &[],
        &json!({ "name": "ana", "password": "a long secret phrase" }),
    );
    let token = signed.json()["token"].as_str().expect("a token").to_owned();
    let watching = |key: &str| {
        let path = format!("/api/v1/items/{}/playback", support::item_ref(&ids[0]));
        let answer = lab.send_as("POST", &path, key, &json!({ "takes": browser() }));
        assert_eq!(answer.status, 200, "{}", answer.text());
        Watched::of(&lab, &taken(&answer.json()))
    };
    let ana = watching(&token);
    ana.segment(0);
    assert_eq!(lab.delete_as("/api/v1/sign-in", Some(&token)).status, 204);
    assert_eq!(ana.ask(1).status, 401);

    // So does a key that was removed.
    let key = lab
        .node
        .access
        .add_key("tablet", &["watchers"])
        .expect("a key");
    let tablet = watching(&key);
    tablet.segment(0);
    lab.node.access.remove_key("tablet").expect("removed");
    assert_eq!(tablet.ask(1).status, 401);

    // And a ticket whose time is over.
    let clock = Clock::on(&lab);
    clock.pass(3 * 86_400);
    assert_eq!(lab.get_as(&index, None, &[]).status, 401);
}

#[test]
fn a_way_or_a_segment_the_item_has_not_is_not_found() {
    let film = Film::common(20_000);
    let lab = lab("convert-ways", 1, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let first = choice(&lab, &id);
    let watched = Watched::of(&lab, &first);
    let count = watched.lengths().len();
    assert_eq!(watched.ask(count).status, 404);
    for way in [
        "v0copy-a1aac-c2",
        "v1copy-a0aac-c2",
        "v0copy-a0aac",
        "v0copy-a0aac-c2-h480",
        "v0copy-a0aac-h480-c2",
        "a0aac-c2-v0copy",
        "v0vp9-a0aac-c2",
        "original",
        "%2e%2e",
        "v0copy-a0aac-c2%20-vf",
    ] {
        let path = path_of(&first).replace("v0copy-a0aac-c2", way);
        assert_eq!(lab.get_as(&path, None, &[]).status, 404, "{way}");
    }
    for file in ["index.m3u", "0.mp4", "00.ts", "-1.ts"] {
        let path = path_of(&first).replace("index.m3u8", file);
        assert_eq!(lab.get_as(&path, None, &[]).status, 404, "{file}");
    }
    assert_eq!(running(&lab), 0);
}

#[test]
fn a_source_that_fails_half_way_is_said_and_no_segment_is_cut_short() {
    let film = Film::common(60_000);
    let bytes = film.matroska();
    let middle = bytes.len() as u64 / 2;
    *HALTING.lock().expect("the film") = bytes;
    let lab = Lab::converting("convert-halting", Convert::default(), link);
    let put = lab.put(
        "/api/v1/sources/halting",
        &json!({ "provider": "test_halting", "settings": {} }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["halting"] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    let watched = Watched::of(&lab, &choice(&lab, &id));
    let count = watched.lengths().len();
    FAILS_AT.store(middle, Ordering::SeqCst);
    let mut whole = Vec::new();
    let mut failed = None;
    for number in 0..count {
        let answer = watched.ask(number);
        if answer.status != 200 {
            failed = Some((number, answer));
            break;
        }
        whole.extend(answer.body);
    }
    let (number, answer) = failed.expect("a segment that failed");
    assert_eq!(answer.status, 502, "{}", answer.text());
    assert!(answer.text().contains("disk stopped"), "{}", answer.text());
    assert!(number > 3, "what was read before was served");
    let times = begun(&whole, true);
    assert_eq!(times, film.times()[..times.len()], "none missing before");
    let ended: u64 = watched.lengths()[..number].iter().sum();
    assert_eq!(times.len() as u64, ended / 500, "each segment whole");
    FAILS_AT.store(u64::MAX, Ordering::SeqCst);
}

#[test]
fn what_cannot_be_converted_says_why() {
    let off = Convert {
        enabled: false,
        ..Convert::default()
    };
    let lab = Lab::linking("convert-off", link);
    let conversions = areyto_server::convert::Conversions::new(off, &lab.state.0.join("segments"))
        .expect("a folder");
    lab.node.set_conversions(conversions);
    let broken = [0x1a, 0x45, 0xdf, 0xa3, 0xff, 0xff];
    lab.library(&[
        ("film.mkv", &Film::common(10_000).matroska()),
        ("broken.mkv", &broken),
    ]);
    lab.scan();
    let why = |lab: &Lab, name: &str| {
        let ids = lab.ids("kind:video");
        let id = ids.iter().find(|id| id.contains(name)).expect("the item");
        let body = ask(lab, id, &json!({ "takes": browser() }));
        assert_eq!(body["choices"].as_array().expect("choices").len(), 1);
        body["why"].as_str().expect("why").to_string()
    };
    let said = why(&lab, "film.mkv");
    assert!(said.contains("set to convert nothing"), "{said}");

    let on = Lab::converting("convert-unknown", Convert::default(), link);
    on.library(&[("broken.mkv", &broken)]);
    on.scan();
    let said = why(&on, "broken.mkv");
    assert!(said.contains("nothing is known of its tracks"), "{said}");

    let engine = on.get("/api/v1/conversions").json();
    assert_eq!(
        engine["conversions"].as_array().map(Vec::len),
        Some(2),
        "{engine}"
    );
}

#[test]
#[ignore = "needs FFmpeg's development files: cargo test --manifest-path testing/ffmpeg/Cargo.toml"]
fn real_films_with_the_ffmpeg_engine() {
    let there = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testing/ffmpeg/Cargo.toml"
    );
    let ran = std::process::Command::new(env!("CARGO"))
        .args(["test", "--manifest-path", there])
        .status()
        .expect("cargo");
    assert!(ran.success(), "{ran}");
}
