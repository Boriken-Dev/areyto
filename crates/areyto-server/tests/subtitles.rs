//! A film's subtitle tracks through a node: what a client is offered of them and asks for, how the film's own choices
//! stay as they are, and how many are read at once. The engines are the tests' own.

extern crate alloc;

mod support;

use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex};

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_content_streams::cues::{FORMAT, Stretch};
use areyto_content_streams::testing::{Cued, Film, Films, Said};
use areyto_server::config::Convert;
use areyto_server::plugins::PluginHost;
use cibucan::{Edges, Open, Run, Signal, Step};
use serde_json::{Value as Json, json};
use support::{Answer, Lab};

/// How often the engine of screens was run, and whether its runs wait to begin.
static RUNS: AtomicU64 = AtomicU64::new(0);
static WAITS: Mutex<bool> = Mutex::new(false);
static GOES_ON: Condvar = Condvar::new();

fn hold(waits: bool) {
    *WAITS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = waits;
    GOES_ON.notify_all();
}

/// Lets the runs begin when a test ends, however it does.
struct LetGo;

impl Drop for LetGo {
    fn drop(&mut self) {
        hold(false);
    }
}

#[derive(Default, Provider)]
#[provider(Step, crate = ::areyto_api::guatiao, id = "gated_cues", name = "Gated cues")]
struct GatedCues;

impl Step for GatedCues {
    fn edges(&self) -> Result<Edges, ProviderError> {
        Cued::default().edges()
    }

    fn open(&self, open: Open, wake: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError> {
        RUNS.fetch_add(1, Ordering::SeqCst);
        let waits = WAITS.lock().expect("the gate");
        drop(GOES_ON.wait_while(waits, |waits| *waits).expect("the gate"));
        Cued::default().open(open, wake)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-subtitle-tests",
    version = "0.0.0",
    providers = [Films, GatedCues]
);

fn link(host: &mut PluginHost) {
    host.register_local("subtitle-tests", library)
        .expect("linked");
}

mod without {
    use super::Films;

    areyto_api::guatiao::local_providers!(
        id = "areyto-no-subtitle-tests",
        version = "0.0.0",
        providers = [Films]
    );
}

fn link_without(host: &mut PluginHost) {
    host.register_local("no-subtitle-tests", without::library)
        .expect("linked");
}

/// A minute and a half of film with two text tracks.
fn film() -> Vec<u8> {
    let mut film = Film::common(90_000);
    let said = |words: &[(u64, &str)]| Said {
        codec: "S_TEXT/UTF8",
        cues: words
            .iter()
            .map(|&(at, words)| (at, 2_000, words.to_string()))
            .collect(),
    };
    film.said = vec![
        said(&[(1_000, "one"), (31_000, "two"), (61_000, "three")]),
        said(&[(2_000, "uno")]),
    ];
    film.matroska()
}

/// A node with the film, and the film's address.
fn node(name: &str, link: fn(&mut PluginHost)) -> (Lab, String) {
    let convert = Convert {
        at_once: Some(1),
        ..Convert::default()
    };
    let lab = Lab::converting(name, convert, link);
    lab.library(&[("film.mkv", &film())]);
    lab.scan();
    let id = lab.ids("kind:video").remove(0);
    let item = format!("/api/v1/items/{}", support::item_ref(&id));
    (lab, item)
}

fn playback(lab: &Lab, item: &str, takes: &Json) -> Json {
    let answer = lab.post(&format!("{item}/playback"), &json!({ "takes": takes }));
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

/// The choices without their addresses, whose tickets and keys differ from node to node.
fn choices(body: &Json) -> Vec<Json> {
    body["choices"]
        .as_array()
        .expect("choices")
        .iter()
        .cloned()
        .map(|mut choice| {
            let choice_of = choice.as_object_mut().expect("a choice");
            choice_of.remove("path");
            choice_of.remove("url");
            choice
        })
        .collect()
}

fn offers(lab: &Lab, item: &str) -> Vec<Json> {
    let answer = lab.get(&format!("{item}/outputs"));
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["offers"]
        .as_array()
        .expect("offers")
        .iter()
        .filter(|offer| offer["provider"] == "areyto_output_video_cues")
        .cloned()
        .collect()
}

fn stretch(answer: &Answer) -> Vec<(u64, String)> {
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("content-type"), Some(FORMAT));
    Stretch::of(&answer.body)
        .expect("a stretch")
        .screens
        .iter()
        .map(|shown| (shown.at_ms, shown.screen.text()))
        .collect()
}

#[test]
fn a_film_plays_the_same_whether_or_not_its_subtitles_are_given() {
    let (with, item) = node("subtitles-choices", link);
    let (without, other) = node("subtitles-none", link_without);
    assert_eq!(offers(&with, &item).len(), 2);
    assert_eq!(offers(&without, &other), Vec::<Json>::new());
    let browser = json!([
        { "format": "video/mp4; codecs=\"avc1.640028,mp4a.40.2\"" },
        { "format": "application/vnd.apple.mpegurl; codecs=\"avc1.640028,mp4a.40.2\"" }
    ]);
    for takes in [browser, json!([]), json!([{ "format": "*/*" }])] {
        let asked = playback(&with, &item, &takes);
        assert_eq!(
            choices(&asked),
            choices(&playback(&without, &other, &takes)),
            "{takes}"
        );
        for choice in asked["choices"].as_array().expect("choices") {
            let path = choice["path"].as_str().expect("a path");
            assert!(!path.contains("areyto_output_video_cues"), "{path}");
        }
    }
    // Nor is one given to whoever names no output.
    let unnamed = with.get(&format!("{item}/content?format={FORMAT}"));
    assert_eq!(unnamed.status, 406, "{}", unnamed.text());
    let whole = with.get(&format!("{item}/content"));
    assert_eq!(whole.body, film());
}

#[test]
fn a_stretch_is_asked_for_by_its_offer_and_only_so_many_are_read_at_once() {
    let _let_go = LetGo;
    let (lab, item) = node("subtitles-units", link);
    let offers = offers(&lab, &item);
    assert_eq!(offers[0]["units"], 3, "{offers:?}");
    assert_eq!(offers[0]["format"], FORMAT);
    assert_eq!(offers[0]["given"], "units");
    let first = offers[0]["path"].as_str().expect("a path");
    let unit = |unit: u32| first.replace("&unit=0", &format!("&unit={unit}"));
    assert_eq!(
        stretch(&lab.get(first)),
        [(1_000, "one".to_string()), (3_000, String::new()),]
    );
    let past = lab.get(&unit(3));
    assert_eq!(past.status, 406, "{}", past.text());

    // The one place is taken by a run that does not begin.
    let before = RUNS.load(Ordering::SeqCst);
    hold(true);
    std::thread::scope(|threads| {
        let held = threads.spawn(|| lab.get(&unit(1)));
        while RUNS.load(Ordering::SeqCst) == before {
            std::thread::sleep(Duration::from_millis(10));
        }
        let waiting = threads.spawn(|| lab.get(&unit(2)));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!waiting.is_finished());
        assert_eq!(RUNS.load(Ordering::SeqCst), before + 1, "no second run");
        // What was made before waits for nobody.
        assert_eq!(stretch(&lab.get(first))[0].1, "one");
        hold(false);
        let held = stretch(&held.join().expect("asked"));
        assert_eq!(held[0], (31_000, "two".to_string()));
        let waited = stretch(&waiting.join().expect("asked"));
        assert_eq!(waited[0], (61_000, "three".to_string()));
    });
    assert_eq!(RUNS.load(Ordering::SeqCst), before + 2);
}
