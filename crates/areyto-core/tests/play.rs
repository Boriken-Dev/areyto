//! The play broker: a target is offered when it accepts the item, the person holds its right and
//! the profile allows its needs; opening one that is not `render` writes one audit line, and a
//! part's request carries its slice.

extern crate alloc;

mod common;

use alloc::sync::Arc;
use std::sync::Mutex;

use areyto_api::facets::Selector;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Map, Value};
use areyto_api::kinds::play_target::{
    Destination, Fit, Input, PlayRequest, SessionState, TargetInfo,
};
use areyto_api::models::ItemRecord;
use areyto_api::testing::mocks::MockTarget;
use areyto_api::{PlayEvents, PlaySession, PlayTarget, Source as _, formats, names, needs};
use areyto_core::play::{self, Opening, PlayProfile};
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Error, Item, Store, parts};
use common::index::*;
use common::store;

/// A render target that keeps the item each `fit` is asked about.
#[derive(Default)]
struct Witness(Arc<Mutex<Vec<Map>>>);

impl PlayTarget for Witness {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        let mut info = MockTarget::new(names::mode::RENDER).describe()?;
        info.id = "witness".to_string();
        Ok(info)
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        self.0.lock().expect("seen").push(item.clone());
        MockTarget::new(names::mode::RENDER).fit(item, destination)
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        MockTarget::new(names::mode::RENDER).open(request, events)
    }
}

/// Records what the session tells it.
#[derive(Default)]
struct Events(Arc<Mutex<Vec<String>>>);

impl PlayEvents for Events {
    fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError> {
        self.0.lock().expect("events").push(state.state);
        Ok(())
    }

    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError> {
        self.0.lock().expect("events").push(format!("{done}/{of}"));
        Ok(())
    }

    fn ended(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }

    fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
        self.0.lock().expect("events").push(reason.to_string());
        Ok(())
    }
}

fn events() -> Object<dyn PlayEvents> {
    Events::default().into_object()
}

/// A stream target that keeps the requests it is opened with, and takes only the mock format.
#[derive(Default)]
struct Keeper(Arc<Mutex<Vec<PlayRequest>>>);

impl PlayTarget for Keeper {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: "keeper".to_string(),
            title: "Keeper".to_string(),
            mode: names::mode::STREAM.to_string(),
            runs_in: names::runs_in::SERVER.to_string(),
            needs: vec![needs::NET_LISTEN.to_string()],
            right: names::right::STREAM.to_string(),
            ..TargetInfo::default()
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        MockTarget::new(names::mode::STREAM).fit(item, destination)
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        self.0.lock().expect("requests").push(request.clone());
        MockTarget::new(names::mode::STREAM).open(request, events)
    }
}

struct World {
    store: DbStore,
    providers: Providers,
    clip: Item,
    requests: Arc<Mutex<Vec<PlayRequest>>>,
}

fn world() -> World {
    let src = source(&[("clip.mock", "red fox"), ("page.mock", "")]);
    let mut providers = providers(&src);
    for mode in names::mode::ALL {
        providers
            .add_target(Arc::new(MockTarget::new(mode)))
            .expect("a target");
    }
    let keeper = Keeper::default();
    let requests = Arc::clone(&keeper.0);
    providers.add_target(Arc::new(keeper)).expect("the keeper");
    let mut store = store();
    run_scan(&mut store, &providers, &library());
    let clip = store
        .item(&id_of(&store, "clip.mock"))
        .expect("a lookup")
        .expect("the clip");
    World {
        store,
        providers,
        clip,
        requests,
    }
}

fn rights(list: &[&str]) -> Vec<String> {
    list.iter().map(|r| (*r).to_string()).collect()
}

fn raw_profile() -> PlayProfile {
    let mut profile = PlayProfile::default();
    profile.needs.push(needs::NET_RAW.to_string());
    profile
}

/// A profile that also lets bytes leave this node, as streaming and casting do.
fn wide_profile() -> PlayProfile {
    let mut profile = raw_profile();
    profile.needs.push(needs::SENDS_CONTENT.to_string());
    profile
}

fn offered(w: &World, item: &Item, rights_held: &[&str], profile: &PlayProfile) -> Vec<String> {
    let mut ids: Vec<String> =
        play::offers(&w.store, &w.providers, item, &rights(rights_held), profile)
            .expect("offers")
            .into_iter()
            .map(|o| o.target)
            .collect();
    ids.sort();
    ids.dedup();
    ids
}

const ALL_RIGHTS: [&str; 6] = [
    names::right::PLAY,
    names::right::CAST,
    names::right::REPLAY,
    names::right::STREAM,
    names::right::SHARE,
    names::right::EXPORT,
];

#[test]
fn a_clip_is_offered_to_the_targets_that_take_it() {
    let w = world();
    assert_eq!(
        offered(
            &w,
            &w.clip,
            &[
                names::right::PLAY,
                names::right::REPLAY,
                names::right::EXPORT
            ],
            &raw_profile()
        ),
        ["mock-export", "mock-render", "mock-replay"]
    );
    assert_eq!(
        offered(
            &w,
            &w.clip,
            &[names::right::PLAY, names::right::EXPORT],
            &raw_profile()
        ),
        ["mock-export", "mock-render"],
        "without play.replay, no replay"
    );
}

#[test]
fn a_target_needing_raw_frames_waits_for_a_profile_that_names_it() {
    let w = world();
    let by_default = offered(&w, &w.clip, &ALL_RIGHTS, &PlayProfile::default());
    assert!(
        !by_default.contains(&"mock-replay".to_string()),
        "{by_default:?}"
    );
    assert!(
        !by_default.contains(&"mock-cast".to_string()),
        "casting sends content away: not by default"
    );
    assert!(by_default.contains(&"mock-export".to_string()));
    assert!(offered(&w, &w.clip, &ALL_RIGHTS, &raw_profile()).contains(&"mock-replay".to_string()));
    let mut hiding = raw_profile();
    hiding.hidden.push("mock-replay".to_string());
    assert!(!offered(&w, &w.clip, &ALL_RIGHTS, &hiding).contains(&"mock-replay".to_string()));
}

#[test]
fn targets_only_take_the_items_they_describe() {
    let w = world();
    let mut foreign = w.clip.clone();
    foreign.content_type = "other".to_string();
    assert!(
        offered(&w, &foreign, &ALL_RIGHTS, &raw_profile())
            .iter()
            .all(|t| t == "keeper")
    );
}

fn opening(target: &str, destination: &str) -> Opening {
    Opening {
        person: "person:ana".to_string(),
        rights: rights(&ALL_RIGHTS),
        profile: wide_profile(),
        target: target.to_string(),
        destination: destination.to_string(),
        format: formats::MOCK.to_string(),
        input: Input {
            url: "/api/v1/items/x/stream?ticket=t".to_string(),
            expires_s: Some(60),
        },
        ..Opening::default()
    }
}

fn destination_of(w: &World, target: &str) -> String {
    play::offers(
        &w.store,
        &w.providers,
        &w.clip,
        &rights(&ALL_RIGHTS),
        &wide_profile(),
    )
    .expect("offers")
    .into_iter()
    .find(|o| o.target == target)
    .map(|o| o.destination.id)
    .expect("offered")
}

#[test]
fn every_opening_but_render_is_audited() {
    let mut w = world();
    let clip = w.clip.clone();
    for target in ["mock-render", "mock-replay", "mock-export", "mock-stream"] {
        let destination = destination_of(&w, target);
        let mut session = play::open(
            &mut w.store,
            &w.providers,
            &clip,
            opening(target, &destination),
            events(),
        )
        .expect("opened");
        assert_eq!(
            session.state().expect("a state").state,
            names::state::PLAYING
        );
    }
    let lines = w.store.audit(Some(&clip.id)).expect("the audit");
    let audited: Vec<(&str, &str, &str)> = lines
        .iter()
        .map(|l| (l.target.as_str(), l.mode.as_str(), l.person.as_str()))
        .collect();
    assert_eq!(
        audited,
        [
            ("mock-replay", "replay", "person:ana"),
            ("mock-export", "export", "person:ana"),
            ("mock-stream", "stream", "person:ana"),
        ]
    );
    assert_eq!(lines[0].destination, destination_of(&w, "mock-replay"));
    assert!(
        w.store
            .audit(Some("another"))
            .expect("the audit")
            .is_empty()
    );
    assert_eq!(w.store.audit(None).expect("the audit").len(), 3);
}

#[test]
fn an_opening_the_gate_refuses_writes_nothing() {
    let mut w = world();
    let clip = w.clip.clone();
    let destination = destination_of(&w, "mock-replay");
    let mut without = opening("mock-replay", &destination);
    without.rights = rights(&[names::right::PLAY]);
    let refused = play::open(&mut w.store, &w.providers, &clip, without, events());
    assert!(matches!(refused, Err(Error::Invalid(_))));
    let mut default = opening("mock-replay", &destination);
    default.profile = PlayProfile::default();
    assert!(play::open(&mut w.store, &w.providers, &clip, default, events()).is_err());
    let unknown = play::open(
        &mut w.store,
        &w.providers,
        &clip,
        opening("nobody", ""),
        events(),
    );
    assert!(matches!(unknown, Err(Error::NotFound(_))));
    assert!(w.store.audit(None).expect("the audit").is_empty());
}

#[test]
fn a_part_plays_its_slice() {
    let mut w = world();
    let clip = w.clip.clone();
    let part = parts::create(
        &mut w.store,
        &w.providers,
        "person:ana",
        &clip.id,
        "The middle",
        Selector::time(1000, Some(2000)),
    )
    .expect("a part");
    play::open(
        &mut w.store,
        &w.providers,
        &part,
        opening("keeper", ""),
        events(),
    )
    .expect("opened");
    play::open(
        &mut w.store,
        &w.providers,
        &clip,
        opening("keeper", ""),
        events(),
    )
    .expect("opened");
    let requests = w.requests.lock().expect("requests");
    assert_eq!(requests[0].selector, Some(Selector::time(1000, Some(2000))));
    assert_eq!(requests[0].item.id, part.id);
    assert_eq!(requests[0].format, clip.format.clone().unwrap_or_default());
    assert_eq!(requests[0].input.url, "/api/v1/items/x/stream?ticket=t");
    assert_eq!(requests[1].selector, None);
}

#[test]
fn a_target_is_registered_once_with_needs_from_the_closed_list() {
    let mut providers = Providers::default();
    providers
        .add_target(Arc::new(MockTarget::new(names::mode::CAST)))
        .expect("a target");
    assert!(matches!(
        providers.add_target(Arc::new(MockTarget::new(names::mode::CAST))),
        Err(Error::Invalid(_))
    ));
    struct Odd;
    impl PlayTarget for Odd {
        fn describe(&self) -> Result<TargetInfo, ProviderError> {
            Ok(TargetInfo {
                id: "odd".to_string(),
                needs: vec!["teleport".to_string()],
                ..TargetInfo::default()
            })
        }
        fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
            Ok(Vec::new())
        }
        fn fit(&self, _: &Map, _: &str) -> Result<Fit, ProviderError> {
            Ok(Fit::default())
        }
        fn open(
            &self,
            _: PlayRequest,
            _: Object<dyn PlayEvents>,
        ) -> Result<Object<dyn PlaySession>, ProviderError> {
            Err(areyto_api::error::unsupported("odd"))
        }
    }
    assert!(matches!(
        providers.add_target(Arc::new(Odd)),
        Err(Error::Invalid(_))
    ));
}

fn read(mut stream: Object<dyn areyto_api::ByteStream>) -> Vec<u8> {
    areyto_core::access::read_up_to(&mut *stream, 1 << 20).expect("the bytes")
}

#[test]
fn a_part_s_bytes_are_its_slice() {
    let mut w = world();
    let clip = w.clip.clone();
    let part = parts::create(
        &mut w.store,
        &w.providers,
        "person:ana",
        &clip.id,
        "The fox",
        Selector::time(4000, None),
    )
    .expect("a part");
    assert_eq!(
        read(play::bytes(&w.store, &w.providers, &clip).expect("the whole")),
        b"red fox"
    );
    assert_eq!(
        read(play::bytes(&w.store, &w.providers, &part).expect("the part")),
        b"fox"
    );
    let mut orphan = part.clone();
    orphan.parent = Some("gone".to_string());
    assert!(matches!(
        play::bytes(&w.store, &w.providers, &orphan),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn an_export_writes_the_slice_into_a_source_and_audits_it() {
    let mut w = world();
    let clip = w.clip.clone();
    let part = parts::create(
        &mut w.store,
        &w.providers,
        "person:ana",
        &clip.id,
        "Red",
        Selector::time(0, Some(3000)),
    )
    .expect("a part");
    let out = areyto_api::testing::mocks::MemorySource::default();
    w.providers
        .add_source("out", Arc::new(out.clone()))
        .expect("the out source");
    let entry = play::export(
        &mut w.store,
        &w.providers,
        &part,
        "person:ana",
        &rights(&[names::right::EXPORT]),
        "out",
        "red.mock",
    )
    .expect("exported");
    assert_eq!(entry.key, "red.mock");
    assert_eq!(read(out.open("red.mock", 0).expect("written")), b"red");
    let refused = play::export(
        &mut w.store,
        &w.providers,
        &part,
        "person:bo",
        &rights(&[names::right::PLAY]),
        "out",
        "again.mock",
    );
    assert!(matches!(refused, Err(Error::Invalid(_))));
    assert!(out.open("again.mock", 0).is_err());
    let lines = w.store.audit(Some(&part.id)).expect("the audit");
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (lines[0].target.as_str(), lines[0].destination.as_str()),
        (play::EXPORT_TO_SOURCE, "out:red.mock")
    );
}

/// A target answering one fixed fit at its one implicit destination; privileged when asked.
struct Fixed {
    id: &'static str,
    mode: &'static str,
    privileged: bool,
    fit: Fit,
}

impl PlayTarget for Fixed {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: self.id.to_string(),
            title: self.id.to_string(),
            mode: self.mode.to_string(),
            runs_in: names::runs_in::SERVER.to_string(),
            right: names::right::EXPORT.to_string(),
            privileged: self.privileged,
            ..TargetInfo::default()
        })
    }
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }
    fn fit(&self, _: &Map, _: &str) -> Result<Fit, ProviderError> {
        Ok(self.fit.clone())
    }
    fn open(
        &self,
        _: PlayRequest,
        _: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        Err(areyto_api::error::unsupported("not opened here"))
    }
}

#[test]
fn a_privileged_target_waits_to_be_named_and_one_that_cannot_play_is_never_offered() {
    let mut w = world();
    let direct = Fit {
        ask: Some(areyto_api::kinds::output::OutputAsk::taking(["*"])),
        ..Fit::default()
    };
    for target in [
        Fixed {
            id: "guarded",
            mode: names::mode::EXPORT,
            privileged: true,
            fit: direct.clone(),
        },
        Fixed {
            id: "never",
            mode: names::mode::EXPORT,
            privileged: false,
            fit: Fit::default(),
        },
        Fixed {
            id: "open",
            mode: names::mode::EXPORT,
            privileged: false,
            fit: direct,
        },
    ] {
        w.providers.add_target(Arc::new(target)).expect("a target");
    }
    let held = [names::right::EXPORT];
    let by_default = offered(&w, &w.clip, &held, &PlayProfile::default());
    assert!(by_default.contains(&"open".to_string()), "{by_default:?}");
    assert!(
        !by_default.contains(&"guarded".to_string()),
        "privileged and not named"
    );
    assert!(
        !by_default.contains(&"never".to_string()),
        "neither direct nor convertible"
    );
    let mut naming = PlayProfile::default();
    naming.privileged.push("guarded".to_string());
    assert!(offered(&w, &w.clip, &held, &naming).contains(&"guarded".to_string()));
}

#[test]
fn a_device_that_cannot_take_an_item_is_offered_with_why() {
    let mut w = world();
    let target = Fixed {
        id: "receivers",
        mode: names::mode::CAST,
        privileged: false,
        fit: Fit {
            reason: Some("it plays sound only".to_string()),
            ..Fit::default()
        },
    };
    w.providers.add_target(Arc::new(target)).expect("a target");
    let offers = play::offers(
        &w.store,
        &w.providers,
        &w.clip,
        &rights(&[names::right::EXPORT]),
        &PlayProfile::default(),
    )
    .expect("the offers");
    let device = offers
        .iter()
        .find(|offer| offer.target == "receivers")
        .expect("the device");
    assert!(device.fit.ask.is_none());
    assert_eq!(device.fit.reason.as_deref(), Some("it plays sound only"));
}

#[test]
fn accepts_matches_each_list_it_names_and_any_item_when_empty() {
    use areyto_api::kinds::enricher::Applies;
    let w = world();
    let clip = &w.clip;
    assert!(play::accepts(&[], clip));
    assert!(play::accepts(&[Applies::default()], clip));
    let only = |f: fn(&mut Applies)| {
        let mut a = Applies::default();
        f(&mut a);
        play::accepts(&[a], clip)
    };
    assert!(!only(|a| a.content_types = vec!["other".to_string()]));
    assert!(only(|a| a.content_types = vec!["mock".to_string()]));
    assert!(!only(|a| a.item_kinds = vec!["mockstill".to_string()]));
    assert!(only(|a| a.item_kinds = vec!["mockclip".to_string()]));
    assert!(!only(|a| a.structures = vec!["sequence".to_string()]));
    assert!(!only(|a| a.temporalities = vec!["live".to_string()]));
    assert!(!only(|a| a.formats = vec!["video/*".to_string()]));
    assert!(only(
        |a| a.formats = vec![areyto_api::formats::MOCK.to_string()]
    ));
    let either = [
        Applies {
            content_types: vec!["other".to_string()],
            ..Applies::default()
        },
        Applies {
            content_types: vec!["mock".to_string()],
            ..Applies::default()
        },
    ];
    assert!(play::accepts(&either, clip), "any one of the list");
}

#[test]
fn a_target_sees_the_items_facts_and_merged_record_when_offered_and_opened() {
    let src = source(&[
        ("a.mock", "#title A fox\nbody"),
        ("a.mock.meta", "title = Red fox\nyear = 2026"),
    ]);
    let mut providers = providers(&src);
    providers
        .add_metadata(Arc::new(Scored::sidecar(100)))
        .expect("the sidecar");
    let witness = Witness::default();
    let seen = Arc::clone(&witness.0);
    providers
        .add_target(Arc::new(witness))
        .expect("the witness");
    let mut store = store();
    run_scan(&mut store, &providers, &library());
    let item = store
        .item(&id_of(&store, "a.mock"))
        .expect("a lookup")
        .expect("the item");
    let offers = play::offers(
        &store,
        &providers,
        &item,
        &rights(&ALL_RIGHTS),
        &wide_profile(),
    )
    .expect("offers");
    assert!(offers.iter().any(|o| o.target == "witness"));
    play::open(
        &mut store,
        &providers,
        &item,
        opening("witness", ""),
        events(),
    )
    .expect("opened");
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 2, "asked once to offer and once to open");
    for map in seen.iter() {
        let record = ItemRecord::from_map(map).expect("an item record");
        assert_eq!(
            record.facts.get("title"),
            Some(&Value::from("A fox")),
            "the probe's facts"
        );
        assert_eq!(
            record.record.fields.get("title"),
            Some(&Value::from("Red fox")),
            "the merged record"
        );
        assert_eq!(record.record.fields.get("year"), Some(&Value::from("2026")));
    }
}
