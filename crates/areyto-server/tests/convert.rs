//! Films and sound converted as they are watched: the choices `POST /api/v1/items/{id}/playback` offers for them, and
//! the playlist and segments under `/api/v1/items/{id}/content/{ticket}/{output}/{key}/`. The engine is the tests' own, which hands
//! on what each block of a film holds, so these run where there is no real one.

extern crate alloc;

mod support;

use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::source::{Entry, EntryPage, SourceInfo};
use areyto_api::testing::mocks::{MemorySource, MockStream};
use areyto_api::{ByteStream, Source};
use areyto_content_streams::testing::{Film, Films, begun};
use areyto_server::config::Convert;
use areyto_server::plugins::PluginHost;
use cibucan::{Edges, Open, Run, Signal, Step};
use serde_json::{Value as Json, json};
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

/// The film `held` serves, and whether its reading waits: a disk so slow that nothing is made while a test looks.
static HELD: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static WAITS: Mutex<bool> = Mutex::new(false);
static GOES_ON: Condvar = Condvar::new();
/// How often `held` was read.
static READS: AtomicU64 = AtomicU64::new(0);
/// The tests of `held`, one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn hold(waits: bool) {
    *WAITS.lock().expect("the gate") = waits;
    GOES_ON.notify_all();
}

/// Lets the reading go on when a test ends, however it does: a conversion still reading would never end.
struct LetGo;

impl Drop for LetGo {
    fn drop(&mut self) {
        *WAITS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        GOES_ON.notify_all();
    }
}

/// A source whose one file is read only while nobody holds it.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Source, crate = ::areyto_api::guatiao, id = "test_held", name = "Held")]
struct Held;

impl Held {
    fn inner() -> MemorySource {
        let film = HELD.lock().expect("the film");
        MemorySource::with_files([("film.mkv", film.as_slice())])
    }
}

impl Source for Held {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Held::inner().describe()
    }
    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        Held::inner().list(cursor)
    }
    fn stat(&self, key: &str) -> Result<Entry, ProviderError> {
        Held::inner().stat(key)
    }
    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let _ = key;
        let mut inner = MockStream::new(HELD.lock().expect("the film").clone());
        inner.seek(offset)?;
        Ok(HeldStream(inner).into_object())
    }
}

struct HeldStream(MockStream);

impl ByteStream for HeldStream {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let waits = WAITS.lock().expect("the gate");
        drop(GOES_ON.wait_while(waits, |waits| *waits).expect("the gate"));
        READS.fetch_add(1, Ordering::SeqCst);
        self.0.read(dst)
    }
    fn size(&mut self) -> Result<i64, ProviderError> {
        self.0.size()
    }
    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.0.seek(offset)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-convert-tests",
    version = "0.0.0",
    providers = [Films, Halting, Held]
);

fn link(host: &mut PluginHost) {
    host.register_local("convert-tests", library)
        .expect("linked");
}

static PROBES: AtomicU64 = AtomicU64::new(0);
static STARTS: AtomicU64 = AtomicU64::new(0);

#[derive(Default, Provider)]
#[provider(Step, crate = ::areyto_api::guatiao, id = "counted_films", name = "Counted films")]
struct CountedFilms;

impl Step for CountedFilms {
    fn edges(&self) -> Result<Edges, ProviderError> {
        PROBES.fetch_add(1, Ordering::Relaxed);
        Films.edges()
    }

    fn open(&self, open: Open, wake: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError> {
        STARTS.fetch_add(1, Ordering::Relaxed);
        Films.open(open, wake)
    }
}

mod counted {
    use super::CountedFilms;

    areyto_api::guatiao::local_providers!(
        id = "areyto-counted-convert-tests",
        version = "0.0.0",
        providers = [CountedFilms]
    );
}

fn link_counted(host: &mut PluginHost) {
    host.register_local("counted-convert-tests", counted::library)
        .expect("linked");
}

#[test]
fn piece_outputs_with_no_outlet_are_named_and_report_their_settings() {
    let lab = Lab::linking("convert-outlet-notice", link);
    let assert_notice = || {
        let plugins = lab.get("/api/v1/plugins").json();
        for id in ["areyto_output_video", "areyto_output_audio"] {
            let provider = plugins["providers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|provider| provider["id"] == id)
                .expect("loaded output");
            assert_eq!(provider["configured"], true, "{provider}");
            assert!(
                plugins["notices"].as_array().unwrap().iter().any(|notice| {
                    notice
                        .as_str()
                        .is_some_and(|notice| notice.contains(id) && notice.contains("no outlet"))
                }),
                "{plugins}"
            );
        }
    };
    assert_notice();
    lab.node.rebuild().expect("rebuilt");
    assert_notice();
}

#[test]
fn the_legacy_device_defaults_the_output_and_an_explicit_setting_wins() {
    let lab = Lab::converting(
        "convert-legacy-device",
        Convert {
            device: Some("software".to_string()),
            ..Convert::default()
        },
        link,
    );
    lab.library(&[("film.mkv", &Film::common(12_000).matroska())]);
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    let key = || {
        path_of(&choice(&lab, &id))
            .rsplit('/')
            .nth(1)
            .unwrap()
            .to_string()
    };
    let legacy = key();
    let set = |device| {
        let answer = lab.put(
            "/api/v1/providers/areyto_output_video/settings",
            &json!({"device": device}),
        );
        assert_eq!(answer.status, 204, "{}", answer.text());
    };
    set("software");
    assert_eq!(legacy, key());
    set("other");
    assert_ne!(legacy, key());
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
    lab_of_sizes(name, at_once, films, &[])
}

/// Sizes of `(name, height, rate)`.
fn set_sizes(lab: &Lab, of: &[(&str, u32, u64)]) {
    let sizes: Vec<_> = of.iter().map(|(name, height, rate_kbps)| {
        json!({ "name": name, "height": height, "rate_kbps": rate_kbps })
    }).collect();
    let answer = lab.put(
        "/api/v1/providers/areyto_output_video/settings",
        &json!({ "sizes": sizes }),
    );
    assert_eq!(answer.status, 204, "{}", answer.text());
    lab.wait_for_engines();
}

/// As [`lab`], its films offered in the sizes `of` too.
fn lab_of_sizes(name: &str, at_once: u32, films: &[(&str, &Film)], of: &[(&str, u32, u64)]) -> Lab {
    let settings = Convert {
        at_once: Some(at_once),
        ..Convert::default()
    };
    let lab = Lab::converting(name, settings, link);
    set_sizes(&lab, of);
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
        for (number, name) in named.iter().enumerate() {
            assert!(name.ends_with(&format!("seg-{number}.ts")), "{name}");
        }
        text.lines()
            .filter_map(|l| l.strip_prefix("#EXTINF:")?.strip_suffix(','))
            .map(|s| (s.parse::<f64>().expect("seconds") * 1_000.0).round() as u64)
            .collect()
    }

    fn ask(&self, number: usize) -> Answer {
        let (folder, _) = self.index.rsplit_once('/').expect("a playlist address");
        let last = folder.rsplit('/').next().expect("a key or rendition");
        let segment = format!("seg-{number}.ts");
        let path = match last.split_once(".one.") {
            Some((recipe, _)) => format!("{folder}/{recipe}/{segment}"),
            None => format!("{folder}/{segment}"),
        };
        self.lab.get_as(&path, None, &[])
    }

    fn segment(&self, number: usize) -> Vec<u8> {
        let answer = self.ask(number);
        assert_eq!(answer.status, 200, "segment {number}: {}", answer.text());
        assert_eq!(
            answer
                .header("content-type")
                .and_then(|mime| mime.split(';').next()),
            Some("video/mp2t")
        );
        assert_eq!(answer.body[0], 0x47, "whole packets");
        answer.body
    }
}

fn running(lab: &Lab) -> usize {
    lab.node.running_makings()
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
    assert!(path_of(sound).contains("/v0copy-a0aac-c2.one."), "{sound}");
    let item = format!("/api/v1/items/{}", support::item_ref(&id));
    let page = lab.get(&item).json()["page"].clone();
    assert_eq!(
        page["badges"],
        json!(["1080p", "H.264", "Dolby Digital 5.1"])
    );
    assert!(
        page["sections"]
            .as_array()
            .expect("page sections")
            .iter()
            .any(|section| section["title"] == "Sound 1")
    );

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
    assert!(path_of(&first).contains("/a0aac.one."), "{first}");
    let watched = Watched::of(&lab, &first);
    assert_eq!(
        watched.lengths(),
        [2_000, 2_000, 2_000, 2_000, 2_000, 1_000]
    );
    let whole: Vec<u8> = (0..6).flat_map(|n| watched.segment(n)).collect();
    assert_eq!(begun(&whole, false), film.times());
}

#[test]
fn an_end_with_no_picture_is_an_empty_segment_wherever_a_conversion_begins() {
    let mut film = Film::on_the_grid(Some("V_MPEG2"), "A_MPEG/L2", 20_000);
    film.past_ms = 500;
    let lab = lab("convert-tail", 1, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let watched = Watched::of(&lab, &choice(&lab, &id));
    let lengths = watched.lengths();
    assert_eq!((lengths.len(), lengths[10]), (11, 500));
    // Begun there, as by who goes to the very end.
    let last = watched.segment(10);
    assert_eq!(begun(&last, true), Vec::<u64>::new());
    let whole: Vec<u8> = (0..11).flat_map(|n| watched.segment(n)).collect();
    assert_eq!(begun(&whole, true), film.times());
}

#[test]
fn an_end_too_short_for_a_picture_is_no_segment_of_its_own() {
    let mut film = Film::on_the_grid(Some("V_MPEG2"), "A_MPEG/L2", 20_000);
    film.past_ms = 5;
    let lab = lab("convert-sliver", 1, &[("film.mkv", &film)]);
    let id = lab.ids("kind:video").remove(0);
    let watched = Watched::of(&lab, &choice(&lab, &id));
    let lengths = watched.lengths();
    assert_eq!((lengths.len(), lengths[9]), (10, 2_005));
    let whole: Vec<u8> = (0..10).flat_map(|n| watched.segment(n)).collect();
    assert_eq!(begun(&whole, true), film.times());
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
    // The file as it is would play its default sound: what has the track asked comes before it.
    let mut anything = browser();
    anything
        .as_array_mut()
        .expect("takes")
        .push(json!({ "format": "video/x-matroska" }));
    let both = ask(
        &lab,
        &id,
        &json!({ "takes": anything, "tracks": { "sound": 1 } }),
    );
    assert_eq!(both["choices"][0]["how"], "converted", "{both}");
    assert!(
        second["changes"].to_string().contains("from DTS"),
        "{second}"
    );
    assert_eq!(Watched::of(&lab, &second).ask(0).status, 200);
    let selected = path_of(&second);
    let key = selected
        .rsplit('/')
        .nth(1)
        .expect("the selected track's key");
    let item = format!("/api/v1/items/{}", support::item_ref(&id));
    let direct = lab.get(&format!("{item}/content?output=areyto_output_video:{key}"));
    assert_eq!(direct.status, 303, "{}", direct.text());
    let path = direct
        .header("location")
        .expect("an entry with its own ticket");
    assert_eq!(lab.get_as(path, None, &[]).status, 200);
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
    let earlier = ana.segment(2);
    assert_eq!(running(&lab), 1, "both watch one conversion");
    // Ana goes far ahead: Bea's goes on.
    ana.segment(60);
    come_to(&lab, 2);
    bea.segment(3);
    // Bea follows: nobody watches the first.
    bea.segment(61);
    come_to(&lab, 1);
    // Back to a later piece of the first making, what was made is there still.
    assert_eq!(ana.segment(2), earlier);
    assert_eq!(running(&lab), 1, "a kept segment begins nothing");
}

#[test]
fn a_later_piece_is_kept_across_a_restart() {
    let disabled = Lab::converting(
        "convert-unprobed",
        Convert {
            enabled: false,
            ..Convert::default()
        },
        link_counted,
    );
    assert_eq!(PROBES.load(Ordering::Relaxed), 0);
    assert_eq!(
        disabled.get("/api/v1/conversions").json(),
        json!({"conversions": []})
    );
    drop(disabled);

    let film = Film::common(20_000).matroska();
    let lab = Lab::with_video_library("convert-before-restart", true, None, link_counted);
    lab.library(&[("film.mkv", &film)]);
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    let before = Watched::of(&lab, &choice(&lab, &id));
    before.segment(0);
    let kept = before.segment(2);
    come_to(&lab, 0);
    assert_eq!(STARTS.load(Ordering::Relaxed), 1);
    let lab = Lab::with_video_library("convert-after-restart", true, Some(lab), link_counted);
    let after = Watched::of(&lab, &choice(&lab, &id));
    let count = std::fs::read_dir(lab.state.0.join("output-pieces"))
        .unwrap()
        .count();
    assert_eq!(after.segment(2), kept);
    assert_eq!(STARTS.load(Ordering::Relaxed), 1, "no new making");
    assert_eq!(running(&lab), 0);
    assert_eq!(
        std::fs::read_dir(lab.state.0.join("output-pieces"))
            .unwrap()
            .count(),
        count
    );
}

#[test]
fn reading_an_original_keeps_a_making_and_beginning_another_playlist_ends_it() {
    let film = Film::common(300_000);
    let lab = lab(
        "convert-content-visit",
        1,
        &[("a.mkv", &film), ("b.mkv", &film)],
    );
    let ids = lab.ids("kind:video");
    let first = Watched::of(&lab, &choice(&lab, &ids[0]));
    first.segment(0);
    let second_id = support::item_ref(&ids[1]);
    let path = format!("/api/v1/items/{second_id}/content");
    let read = lab.get_as(&path, Some(&lab.admin), &[("Range", "bytes=0-3")]);
    assert_eq!(read.status, 206);
    assert_eq!(running(&lab), 1, "reading an original leaves the making");
    Watched::of(&lab, &choice(&lab, &ids[1])).lengths();
    assert_eq!(
        running(&lab),
        0,
        "beginning another playlist leaves the first"
    );
}

#[test]
fn independent_segments_are_advertised_when_the_first_picture_starts_whole() {
    let whole = Film::common(20_000);
    let mut partial = whole.clone();
    partial.keys_ms.remove(0);
    let lab = lab(
        "convert-independent",
        1,
        &[("whole.mkv", &whole), ("partial.mkv", &partial)],
    );
    for id in lab.ids("kind:video") {
        let path = path_of(&choice(&lab, &id));
        let playlist = lab.get_as(&path, None, &[]);
        assert_eq!(playlist.status, 200, "{}", playlist.text());
        assert_eq!(
            playlist.text().contains("#EXT-X-INDEPENDENT-SEGMENTS"),
            id.contains("whole.mkv")
        );
    }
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
        std::fs::read_dir(lab.state.0.join("output-pieces"))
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
    let token = signed.json()["data"]["token"].clone();
    let token = token.as_str().expect("a token").to_owned();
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
    let (folder, _) = watched.index.rsplit_once('/').expect("entry");
    let key = folder.rsplit('/').next().expect("key");
    let content = format!("/api/v1/items/{}/content", support::item_ref(&id));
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
        let forged = key.replace("v0copy-a0aac-c2", way);
        let path = format!("{content}?output=areyto_output_video:{forged}");
        assert_eq!(lab.get(&path).status, 406, "{way}");
    }
    for file in ["index.m3u", "0.mp4", "00.ts", "-1.ts"] {
        let path = path_of(&first).replace("index.m3u8", file);
        assert_eq!(lab.get_as(&path, None, &[]).status, 404, "{file}");
    }
    assert_eq!(running(&lab), 0);
}

#[test]
fn another_items_key_and_a_full_length_forgery_make_nothing() {
    let film = Film::common(20_000);
    let lab = lab(
        "convert-foreign-key",
        1,
        &[("a.mkv", &film), ("b.mkv", &film)],
    );
    let ids = lab.ids("kind:video");
    let path = path_of(&choice(&lab, &ids[0]));
    let key = path.rsplit('/').nth(1).expect("offer key");
    let content = format!("/api/v1/items/{}/content", support::item_ref(&ids[1]));
    for key in [key.to_string(), "x".repeat(128)] {
        let path = format!("{content}?output=areyto_output_video:{key}");
        assert_eq!(lab.get(&path).status, 406, "{path}");
    }
    assert_eq!(running(&lab), 0);
}

#[test]
fn a_node_serves_the_original_without_video_and_converts_after_it_returns() {
    let film = Film::common(20_000).matroska();
    let lab = Lab::with_video_library("convert-kept", true, None, link);
    lab.library(&[("film.mkv", &film)]);
    lab.scan();
    let id = lab.ids("kind:video").remove(0);

    // Without its library the film is still in the catalog, offered only as it is.
    let lab = Lab::with_video_library("convert-unloaded", false, Some(lab), link);
    lab.scan();
    assert_eq!(lab.ids("kind:video"), core::slice::from_ref(&id));
    let item = format!("/api/v1/items/{}", support::item_ref(&id));
    let outputs = lab.get(&format!("{item}/outputs")).json();
    assert_eq!(outputs["offers"], json!([]), "{outputs}");
    assert_eq!(lab.get(&format!("{item}/content")).body, film);

    let lab = Lab::with_video_library("convert-restored", true, Some(lab), link);
    lab.scan();
    assert_eq!(lab.ids("kind:video"), core::slice::from_ref(&id));
    let choice = choice(&lab, &id);
    assert_eq!(choice["how"], "converted");
    Watched::of(&lab, &choice).segment(0);
}

#[test]
fn a_film_no_library_knew_is_read_by_the_next_scan_once_one_does() {
    let film = Film::common(20_000).matroska();
    let lab = Lab::with_video_library("convert-never", false, None, link);
    lab.library(&[("film.mkv", &film)]);
    let report = lab.scan();
    assert_eq!(report["unrecognised"], 1, "{report}");
    assert_eq!(report["new"], json!([]), "{report}");

    let lab = Lab::with_video_library("convert-added", true, Some(lab), link);
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    let choice = choice(&lab, &id);
    assert_eq!(choice["how"], "converted");
    Watched::of(&lab, &choice).segment(0);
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
    let lab = Lab::converting("convert-off", off, link);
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
    let listed = lab.get("/api/v1/conversions").json();
    assert_eq!(listed, json!({ "conversions": [] }));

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

/// The tests' films are 1080 lines at about 250 kilobits a second.
const SMALLER: [(&str, u32, u64); 2] = [("half", 720, 150), ("small", 480, 60)];

/// What a playlist of sizes lists: each size's attributes, and the address of its playlist.
fn listed(lab: &Lab, path: &str) -> Vec<(String, String)> {
    let answer = lab.get_as(path, None, &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.header("content-type"),
        Some("application/vnd.apple.mpegurl")
    );
    let text = answer.text();
    assert!(text.starts_with("#EXTM3U\n"), "{text}");
    let folder = path.rsplit_once('/').expect("a file").0;
    let lines: Vec<&str> = text.lines().collect();
    lines
        .windows(2)
        .filter_map(|pair| {
            let said = pair[0].strip_prefix("#EXT-X-STREAM-INF:")?;
            assert!(!pair[1].starts_with(['/', '.']), "a relative address");
            Some((said.to_string(), format!("{folder}/{}", pair[1])))
        })
        .collect()
}

/// The ways a playlist of sizes lists, by name.
fn ways_listed(lab: &Lab, path: &str) -> Vec<String> {
    listed(lab, path)
        .iter()
        .map(|(_, path)| path.rsplit('/').nth(1).expect("a way").to_string())
        .collect()
}

#[test]
fn a_film_is_listed_in_its_own_size_and_each_smaller_one() {
    let film = Film::common(60_000);
    let lab = lab_of_sizes(
        "sizes-listed",
        2,
        &[("film.mkv", &film)],
        &[
            ("larger", 2160, 100),
            ("as large", 1080, 120),
            ("as large and no less", 1080, 240),
            ("half", 720, 150),
            ("half and more than the film", 720, 9_000),
            ("small", 480, 60),
            ("the same again", 480, 60),
        ],
    );
    let id = lab.ids("kind:video").remove(0);
    let first = choice(&lab, &id);
    let path = path_of(&first);
    assert!(path.contains("/v0copy-a0aac-c2.sizes."), "{path}");
    let own = first["limits"]["max_rate_kbps"].as_u64().expect("a rate");
    assert!((240..=300).contains(&own), "{own}");

    let codecs = |level: &str| format!("CODECS=\"avc1.{level},mp4a.40.2\"");
    let bits = own * 1_000;
    let expected = [
        (
            format!("BANDWIDTH=60000,RESOLUTION=852x480,{}", codecs("64001f")),
            "v0h264-a0aac-h480-r60-c2",
        ),
        (
            format!("BANDWIDTH=150000,RESOLUTION=1280x720,{}", codecs("64001f")),
            "v0h264-a0aac-h720-r150-c2",
        ),
        (
            format!("BANDWIDTH=120000,RESOLUTION=1920x1080,{}", codecs("640028")),
            "v0h264-a0aac-r120-c2",
        ),
        (
            format!(
                "BANDWIDTH={bits},AVERAGE-BANDWIDTH={bits},RESOLUTION=1920x1080,{}",
                codecs("640028")
            ),
            "v0copy-a0aac-c2",
        ),
    ];
    let found = listed(&lab, &path);
    assert_eq!(found.len(), expected.len(), "{found:#?}");
    for ((said, address), (wanted, way)) in found.iter().zip(&expected) {
        // How often this film's pictures come is known from their lasting half a second.
        let said = said.trim_end_matches(",FRAME-RATE=2.000");
        assert_eq!(
            said.split(',').collect::<BTreeSet<_>>(),
            wanted.split(',').collect::<BTreeSet<_>>()
        );
        assert!(
            address.ends_with(&format!("/{way}/index.m3u8")),
            "{address}"
        );
    }

    // The choice says the same, by the names the settings give.
    let said: Vec<(&str, u64)> = first["sizes"]
        .as_array()
        .expect("sizes")
        .iter()
        .map(|size| {
            (
                size["name"].as_str().unwrap_or_default(),
                size["limits"]["max_height"].as_u64().expect("lines"),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("small", 480),
            ("half", 720),
            ("as large", 1080),
            ("", 1080)
        ]
    );

    // Each is watched as any way is, the converted ones cut on one grid.
    let lengths = |at: usize| {
        let index = found[at].1.clone();
        Watched { lab: &lab, index }.lengths()
    };
    assert_eq!(lengths(0), lengths(1));
    assert_eq!(lengths(0).len(), 30);
    assert_eq!(lengths(0).iter().sum::<u64>(), 60_000);
    assert_eq!(lengths(3).iter().sum::<u64>(), 60_000);
    assert_eq!(running(&lab), 0, "a list begins nothing");
}

#[test]
fn a_picture_encoded_in_its_own_size_is_held_to_a_rate_among_others() {
    let film = Film::on_the_grid(Some("V_MPEG2"), "A_MPEG/L2", 20_000);
    let lab = lab_of_sizes("sizes-encoded", 1, &[("film.mkv", &film)], &SMALLER);
    let id = lab.ids("kind:video").remove(0);
    let first = choice(&lab, &id);
    let path = path_of(&first);
    assert!(path.contains("/v0h264-a0aac.sizes."), "{first}");
    let own = first["limits"]["max_rate_kbps"].as_u64().expect("a rate");
    assert_eq!(
        ways_listed(&lab, &path),
        [
            "v0h264-a0aac-h480-r60".to_string(),
            "v0h264-a0aac-h720-r150".to_string(),
            format!("v0h264-a0aac-r{own}"),
        ]
    );
    assert!(own < 400, "no more than the film takes: {own}");
}

#[test]
fn a_client_is_given_no_more_than_it_asked_for() {
    let film = Film::common(20_000);
    let lab = lab_of_sizes("sizes-asked", 1, &[("film.mkv", &film)], &SMALLER);
    let id = lab.ids("kind:video").remove(0);
    let asked = |limits: Json, takes: Json| {
        taken(&ask(
            &lab,
            &id,
            &json!({ "takes": takes, "limits": limits }),
        ))
    };
    // One size asked for is that one: what the settings call it when it is one of theirs, and the same way.
    for (limits, way) in [
        (json!({ "max_height": 720 }), "v0h264-a0aac-h720-r150-c2"),
        (json!({ "max_height": 600 }), "v0h264-a0aac-h600-c2"),
        (json!({ "max_rate_kbps": 100 }), "v0h264-a0aac-r100-c2"),
        (
            json!({ "max_height": 720, "max_rate_kbps": 90 }),
            "v0h264-a0aac-h720-r90-c2",
        ),
    ] {
        let one = asked(limits.clone(), browser());
        assert!(
            path_of(&one).contains(&format!("/{way}.one.")),
            "{limits}: {one}"
        );
        assert_eq!(one["sizes"], json!([]), "{limits}");
    }
    // A bound the film is within asks for nothing less.
    let all = asked(json!({ "max_height": 1080 }), browser());
    assert!(path_of(&all).contains("/v0copy-a0aac-c2.sizes."));

    // A client whose H.264 ends at level 3.1 plays no 1080 lines, handed on or not.
    let little = json!([{
        "format": "application/vnd.apple.mpegurl; codecs=\"avc1.64001f,mp4a.40.2\"",
        "limits": { "max_height": 720 }
    }]);
    let less = asked(json!({}), little);
    assert!(
        path_of(&less).contains("/v0h264-a0aac-h720-r150-c2.one."),
        "{less}"
    );
}

#[test]
fn a_list_may_be_of_the_sizes_converted_to_so_many_lines() {
    let mut film = Film::common(20_000);
    film.avc_profile = 0x4d;
    let of = [("as large", 1080, 120), SMALLER[0], SMALLER[1]];
    let lab = lab_of_sizes("sizes-played", 1, &[("film.mkv", &film)], &of);
    let id = lab.ids("kind:video").remove(0);
    let plays = |codecs: &str| {
        taken(&ask(
            &lab,
            &id,
            &json!({ "takes": [
            { "format": format!("application/vnd.apple.mpegurl; codecs=\"{codecs},mp4a.40.2\"") }
        ] }),
        ))
    };
    let all = plays("avc1.4d0028,avc1.640028");
    assert_eq!(ways_listed(&lab, &path_of(&all)).len(), 4);
    // Main profile at level 4 still plays the original. The encoded sizes need High profile.
    let index = path_of(&plays("avc1.4d0028,avc1.64001f"));
    assert!(index.contains(".sizes-1079."), "{index}");
    assert_eq!(
        ways_listed(&lab, &index),
        [
            "v0h264-a0aac-h480-r60-c2",
            "v0h264-a0aac-h720-r150-c2",
            "v0copy-a0aac-c2"
        ]
    );
    // Fewer than two sizes is no list.
    let only = plays("avc1.4d0028");
    assert_eq!(only["sizes"], json!([]));
    assert!(!Watched::of(&lab, &only).lengths().is_empty());
}

#[test]
fn with_one_size_the_answer_is_the_playlist_itself() {
    let film = Film::common(20_000);
    let id_of = |lab: &Lab| lab.ids("kind:video").remove(0);
    let none = lab("sizes-none", 1, &[("film.mkv", &film)]);
    let larger = lab_of_sizes(
        "sizes-larger",
        1,
        &[("film.mkv", &film)],
        &[("larger", 2160, 100)],
    );
    for lab in [&none, &larger] {
        let first = choice(lab, &id_of(lab));
        let path = path_of(&first);
        assert!(path.contains("/v0copy-a0aac-c2.one."), "{path}");
        assert_eq!(first["sizes"], json!([]));
        let sizes = path.replace("index.m3u8", "sizes.m3u8");
        assert_eq!(lab.get_as(&sizes, None, &[]).status, 404);
    }
    // Sound alone has no sizes.
    let sound = Film::on_the_grid(None, "A_AC3", 10_000);
    let lab = lab_of_sizes("sizes-sound", 1, &[("concert.mkv", &sound)], &SMALLER);
    let first = taken(&ask(
        &lab,
        &id_of(&lab),
        &json!({ "takes": [{ "format": "application/vnd.apple.mpegurl; codecs=\"mp4a.40.2\"" }] }),
    ));
    assert!(path_of(&first).contains("/a0aac.one."), "{first}");
}

#[test]
fn sizes_of_a_way_the_item_has_not_are_not_found() {
    let film = Film::common(20_000);
    let lab = lab_of_sizes("sizes-ways", 1, &[("film.mkv", &film)], &SMALLER);
    let id = lab.ids("kind:video").remove(0);
    let path = path_of(&choice(&lab, &id));
    let key = path.rsplit('/').nth(1).expect("key");
    let content = format!("/api/v1/items/{}/content", support::item_ref(&id));
    for way in [
        "v0copy-a1aac-c2",
        "v1copy-a0aac-c2",
        "v0copy-a0aac-h480-c2",
        "v0h264-a0aac-h720-r150-c2",
        "a0aac-c2",
        "sizes",
    ] {
        let forged = key.replace("v0copy-a0aac-c2", way);
        let query = format!("{content}?output=areyto_output_video:{forged}");
        assert_eq!(lab.get(&query).status, 406, "{way}");
    }
    for cutoff in ["sizes-", "sizes-0720", "Sizes", "sizes-479", "sizes-1111"] {
        let forged = key.replace(".sizes.", &format!(".{cutoff}."));
        let query = format!("{content}?output=areyto_output_video:{forged}");
        assert_eq!(lab.get(&query).status, 406, "{cutoff}");
    }
    for file in ["sizes.mpd", "sizes-.m3u8", "sizes-0720.m3u8", "Sizes.m3u8"] {
        let path = path.replace("index.m3u8", file);
        assert_eq!(lab.get_as(&path, None, &[]).status, 404, "{file}");
    }
    assert_eq!(running(&lab), 0);
}

/// Every size of the first choice for `id`, the smallest first, as somebody of their own watches it.
fn watched_in_sizes<'a>(lab: &'a Lab, id: &str) -> Vec<Watched<'a>> {
    listed(lab, &path_of(&choice(lab, id)))
        .into_iter()
        .map(|(_, index)| Watched { lab, index })
        .collect()
}

#[test]
fn who_goes_on_to_another_size_has_one_conversion_and_two_who_watch_two_sizes_two() {
    let film = Film::common(300_000);
    let lab = lab_of_sizes("sizes-switch", 3, &[("film.mkv", &film)], &SMALLER);
    let id = lab.ids("kind:video").remove(0);
    let ana = watched_in_sizes(&lab, &id);
    let bea = watched_in_sizes(&lab, &id);
    let (small, half, own) = (&ana[0], &ana[1], &ana[2]);
    for n in 0..3 {
        small.segment(n);
    }
    assert_eq!(running(&lab), 1);
    // Up: the first asks may still be mixed with the last of the size before, and end neither.
    half.segment(3);
    small.segment(3);
    half.segment(4);
    assert_eq!(
        running(&lab),
        2,
        "the one left waits for a player to be done"
    );
    for n in 5..8 {
        half.segment(n);
    }
    come_to(&lab, 1);
    // To the film's own pictures, cut elsewhere, and down again.
    for n in 4..8 {
        own.segment(n);
    }
    come_to(&lab, 1);

    // Another person in another size has their own, which goes on whatever the first does.
    for n in 0..4 {
        bea[0].segment(n + 60);
        own.segment(n + 8);
    }
    come_to(&lab, 2);
}

#[test]
fn a_size_left_ends_by_itself_when_nothing_more_is_asked() {
    let film = Film::common(300_000);
    let lab = lab_of_sizes("sizes-left", 2, &[("film.mkv", &film)], &SMALLER);
    let clock = Clock::on(&lab);
    let id = lab.ids("kind:video").remove(0);
    let sizes = watched_in_sizes(&lab, &id);
    sizes[0].segment(0);
    clock.pass(5);
    sizes[1].segment(1);
    assert_eq!(running(&lab), 2);
    clock.pass(6);
    come_to(&lab, 1);
    // The one that is left is the one watched: it goes on.
    sizes[1].segment(2);
    assert_eq!(running(&lab), 1);
}

/// A library of the film `held` serves, in the sizes of [`SMALLER`].
fn held_lab(name: &str, at_once: u32) -> (Lab, String) {
    *HELD.lock().expect("the film") = Film::common(300_000).matroska();
    let settings = Convert {
        at_once: Some(at_once),
        ..Convert::default()
    };
    let lab = Lab::converting(name, settings, link);
    set_sizes(&lab, &SMALLER);
    let put = lab.put(
        "/api/v1/sources/held",
        &json!({ "provider": "test_held", "settings": {} }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["held"] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    (lab, id)
}

/// Asks for each of `asks` while the one before it is still waited for, a moment later each, then has the film read
/// on. Answers how many conversions ran at most, and each status.
fn asked_together(lab: &Lab, asks: &[(&Watched<'_>, usize)]) -> (usize, Vec<u16>) {
    // Held while it reads, a conversion could not end when told to.
    let mut read = READS.load(Ordering::SeqCst);
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = READS.load(Ordering::SeqCst);
        if now == read {
            break;
        }
        read = now;
    }
    hold(true);
    std::thread::scope(|scope| {
        let asked: Vec<_> = asks
            .iter()
            .map(|&(watched, number)| {
                let asked = scope.spawn(move || watched.ask(number).status);
                // Long enough to have arrived before the next does, on a busy machine too.
                std::thread::sleep(Duration::from_millis(500));
                asked
            })
            .collect();
        let mut most = 0;
        for _ in 0..50 {
            most = most.max(running(lab));
            std::thread::sleep(Duration::from_millis(30));
        }
        hold(false);
        let statuses = asked
            .into_iter()
            .map(|a| a.join().expect("asked"))
            .collect();
        (most, statuses)
    })
}

#[test]
fn a_segment_of_the_last_size_still_waited_for_and_the_next_size_do_not_end_each_other() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _let_go = LetGo;
    let (lab, id) = held_lab("sizes-together", 3);
    let sizes = watched_in_sizes(&lab, &id);
    // Two segments of the next size are asked for while the last one's is not made.
    let asks = [(&sizes[1], 0), (&sizes[0], 1), (&sizes[0], 2)];
    let (most, statuses) = asked_together(&lab, &asks);
    assert_eq!(statuses, [200, 200, 200]);
    assert_eq!(most, 2, "each begun once");
    sizes[0].segment(3);
    come_to(&lab, 1);

    // A place left in the same size is not gone back to: who asked for it is told to ask again.
    let (most, statuses) = asked_together(&lab, &[(&sizes[0], 60), (&sizes[0], 100)]);
    assert_eq!(statuses, [503, 200]);
    assert!(most <= 2, "{most} ran, the one left still reading");
    come_to(&lab, 1);
}

#[test]
fn where_one_conversion_may_run_the_next_size_waits_for_what_the_last_one_owes() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _let_go = LetGo;
    let (lab, id) = held_lab("sizes-one", 1);
    let sizes = watched_in_sizes(&lab, &id);
    let (most, statuses) = asked_together(&lab, &[(&sizes[1], 0), (&sizes[0], 1)]);
    assert_eq!(statuses, [200, 200]);
    assert_eq!(most, 1);
    come_to(&lab, 1);
    // One after another, as a player goes on.
    for n in 2..6 {
        sizes[n % 2].segment(n);
    }
    come_to(&lab, 1);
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
