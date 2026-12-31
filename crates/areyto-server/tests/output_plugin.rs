//! What an output lists in pieces is handed out through an outlet loaded from its own library, here the one for HLS.
//! The output is made for the test, as are its bytes: transport packets of nothing but stuffing.

mod support;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{
    Lent, Making, Next, Offer, Offers, Output, OutputAsk, OutputInfo, OutputItem, given,
};
use areyto_server::plugins::PluginHost;
use cibucan::Signal;
use cibucan::outlet::{Item, Listing, Piece, Pieces, Rendition};
use cibucan::receivers::{
    Command, Found, FoundEvents, FoundWatch, Media, Receiver, Receivers, ReceiversInfo, Remote,
    RemoteEvents, RemoteState, Takes,
};
use cibucan::testing::receivers::MockReceivers;
use core::time::Duration;
use std::time::Instant;
use support::Lab;

const PIECES: u64 = 3;
const PACKET: &str = "video/mp2t";

/// Two stuffing packets, their counters saying which piece they are of.
fn bytes_of(number: u64) -> Vec<u8> {
    (0..2)
        .flat_map(|at| {
            let mut packet = [0xff; 188];
            packet[..4].copy_from_slice(&[0x47, 0x1f, 0xff, 0x10 | (number * 2 + at) as u8]);
            packet
        })
        .collect()
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "test_ticks", name = "Stuffing in pieces")]
struct Ticks;

impl Output for Ticks {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo {
            id: "test-ticks".to_string(),
            title: "Stuffing in pieces".to_string(),
            takes: vec!["*".to_string()],
            gives: vec![PACKET.to_string()],
            pieces: true,
            ..OutputInfo::default()
        })
    }

    fn offers(
        &self,
        _: OutputItem,
        ask: OutputAsk,
        _: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        // The key follows from whether anything was said to be taken, as a plan for codecs would.
        let key = if let Some(key) = ask.key.as_deref() {
            if !matches!(key, "ticks" | "ticks-asked") {
                return Ok(Offers::default());
            }
            key
        } else if ask.takes.is_empty() {
            "ticks"
        } else {
            "ticks-asked"
        };
        Ok(Offers {
            offers: vec![Offer {
                key: key.to_string(),
                format: PACKET.to_string(),
                how: "converted".to_string(),
                played: true,
                given: given::PIECES.to_string(),
                through: Some("cibucan_hls".to_string()),
                ..Offer::default()
            }],
            ..Offers::default()
        })
    }

    fn listing(
        &self,
        _: OutputItem,
        _: String,
        _: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        Ok(Listed.into_object())
    }

    fn make(
        &self,
        _: OutputItem,
        _: String,
        _: String,
        first: u64,
        _: Object<dyn Lent>,
        _: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        Ok(From(first).into_object())
    }
}

struct Listed;

impl Listing for Listed {
    fn item(&mut self) -> Result<Item, ProviderError> {
        Ok(Item {
            length_ms: Some(PIECES * 1500),
            renditions: vec![Rendition {
                id: "only".to_string(),
                format: PACKET.to_string(),
                ..Rendition::default()
            }],
            ..Item::default()
        })
    }

    fn pieces(&mut self, _: &str) -> Result<Pieces, ProviderError> {
        Ok(Pieces {
            pieces: (0..PIECES)
                .map(|number| Piece {
                    number,
                    start_ms: number * 1500,
                    length_ms: 1500,
                    ..Piece::default()
                })
                .collect(),
            longest_ms: Some(1500),
            ..Pieces::default()
        })
    }
}

/// The next piece to make.
struct From(u64);

impl Making for From {
    fn next(&mut self) -> Result<Next, ProviderError> {
        let number = self.0;
        if number >= PIECES {
            return Ok(Next::Ended);
        }
        self.0 += 1;
        Ok(Next::Piece {
            number,
            bytes: bytes_of(number).into(),
        })
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        self.0 = PIECES;
        Ok(())
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-output-plugin-tests",
    version = "0.0.0",
    providers = [Ticks]
);

fn link(host: &mut PluginHost) {
    host.register_local("output-plugin-tests", library)
        .expect("linked");
}

#[test]
fn a_listing_is_served_through_the_loaded_hls_outlet() {
    let lab = Lab::with_library("hls-node", "cibucan_hls_plugin", link);
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.scan();
    let id = lab.ids("kind:capture").remove(0);
    let item = format!("/api/v1/items/{}", support::item_ref(&id));

    let listed = lab.get(&format!("{item}/outputs"));
    assert_eq!(listed.status, 200, "{}", listed.text());
    let listed = listed.json();
    let offer = &listed["offers"][0];
    assert_eq!(offer["through"], "cibucan_hls", "{listed}");
    let format = offer["outlet"]["format"]
        .as_str()
        .expect("the outlet's format");
    // The address the list gives leads to the offer it was listed for.
    let followed = lab.get(offer["path"].as_str().expect("an address"));
    assert_eq!(followed.status, 303, "{}", followed.text());
    let named = followed.header("location").expect("an entry");
    assert!(named.contains("/test-ticks/ticks/"), "{named}");

    let asked = lab.get_as(
        &format!("{item}/content"),
        Some(&lab.admin),
        &[("Accept", format)],
    );
    assert_eq!(asked.status, 303, "{}", asked.text());
    let entry = asked.header("location").expect("the entry").to_string();
    let playlist = lab.get_as(&entry, None, &[]);
    assert_eq!(playlist.status, 200, "{}", playlist.text());
    assert_eq!(playlist.header("content-type"), Some(format));
    let playlist = playlist.text();
    assert!(playlist.starts_with("#EXTM3U\n"), "{playlist}");
    assert_eq!(playlist.matches("#EXTINF:1.500").count(), 3, "{playlist}");

    let folder = &entry[..=entry.rfind('/').expect("a path")];
    let names: Vec<&str> = playlist
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    assert_eq!(names.len(), 3, "{playlist}");
    let head = lab.head(&format!("{folder}{}", names[2]));
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), Some(PACKET));
    assert!(head.body.is_empty());
    for (number, name) in (0..).zip(names) {
        let piece = lab.get_as(&format!("{folder}{name}"), None, &[]);
        assert_eq!(piece.status, 200, "{name}: {}", piece.text());
        assert_eq!(piece.header("content-type"), Some(PACKET));
        assert_eq!(piece.body, bytes_of(number), "{name}");
    }
}

/// The local receiver fixture is scoped to the one end-to-end cast test.
#[derive(Default)]
struct ReceiverCase {
    direct: bool,
    /// The device answers nothing yet.
    asleep: bool,
    /// The device cannot be reached.
    unreachable: bool,
    mock: Option<MockReceivers>,
    loads: Vec<Media>,
}

/// Connects the local Guatiao provider and its test, without a discovery socket.
static RECEIVER_CASE: std::sync::Mutex<ReceiverCase> = std::sync::Mutex::new(ReceiverCase {
    direct: true,
    asleep: false,
    unreachable: false,
    mock: None,
    loads: Vec::new(),
});

const DEVICE: &str = "screen";
const ORIGINAL: &str = areyto_api::formats::PCAP;
const LIST: &str = "application/vnd.apple.mpegurl";

#[derive(Debug, Default, Provider)]
#[provider(Receivers, crate = ::areyto_api::guatiao, id = "test_receivers", name = "Test receivers")]
struct ReceiverFixture;

impl ReceiverFixture {
    fn mock() -> MockReceivers {
        RECEIVER_CASE
            .lock()
            .expect("receiver fixture")
            .mock
            .clone()
            .expect("the mock")
    }
}

impl Receivers for ReceiverFixture {
    fn describe(&self) -> Result<ReceiversInfo, ProviderError> {
        Self::mock().describe()
    }

    fn found(&self) -> Result<Found, ProviderError> {
        let mut found = Self::mock().found()?;
        if !RECEIVER_CASE.lock().expect("receiver fixture").direct {
            for receiver in &mut found.receivers {
                receiver.takes.retain(|take| take.piece_format.is_some());
            }
        }
        Ok(found)
    }

    fn watch(
        &self,
        events: Object<dyn FoundEvents>,
    ) -> Result<Object<dyn FoundWatch>, ProviderError> {
        Self::mock().watch(events)
    }

    fn add(&self, address: &str) -> Result<Receiver, ProviderError> {
        Self::mock().add(address)
    }

    fn open(
        &self,
        id: &str,
        events: Object<dyn RemoteEvents>,
    ) -> Result<Object<dyn Remote>, ProviderError> {
        if RECEIVER_CASE.lock().expect("receiver fixture").unreachable {
            return Err(areyto_api::error::refused("no answer"));
        }
        while RECEIVER_CASE.lock().expect("receiver fixture").asleep {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(RecordLoads(Self::mock().open(id, events)?).into_object())
    }
}

struct RecordLoads(Object<dyn Remote>);

impl Remote for RecordLoads {
    fn load(&mut self, media: Media) -> Result<(), ProviderError> {
        RECEIVER_CASE
            .lock()
            .expect("receiver fixture")
            .loads
            .push(media.clone());
        self.0.load(media)
    }

    fn next(&mut self, media: Media) -> Result<(), ProviderError> {
        self.0.next(media)
    }

    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        self.0.command(command)
    }

    fn state(&mut self) -> Result<RemoteState, ProviderError> {
        self.0.state()
    }

    fn leave(&mut self, stop: bool) -> Result<(), ProviderError> {
        self.0.leave(stop)
    }
}

fn receiver() -> Receiver {
    Receiver {
        id: DEVICE.to_string(),
        name: "Our screen".to_string(),
        takes: [
            Takes {
                format: ORIGINAL.to_string(),
                ..Takes::default()
            },
            Takes {
                format: "image/png".to_string(),
                ..Takes::default()
            },
            Takes {
                format: LIST.to_string(),
                piece_format: Some(PACKET.to_string()),
                ..Takes::default()
            },
        ]
        .to_vec(),
        ..Receiver::default()
    }
}

#[test]
fn the_mock_receiver_obeys_the_cibucan_contract() {
    let device = MockReceivers::new(receiver(), 2000);
    let _ = device.found().expect("discover the mock");
    cibucan::testing::receivers::suite(
        &device,
        DEVICE,
        Media {
            address: "https://example.invalid/item".to_string(),
            format: ORIGINAL.to_string(),
            length_ms: Some(10_000),
            id: Some("contract-item".to_string()),
            ..Media::default()
        },
        || {},
    );
}

const ORIGIN: &str = "https://receiver.example";

fn cors(lab: &Lab, method: &str, path: &str, status: u16) -> support::Answer {
    let answer = lab.request(
        method,
        path,
        None,
        &[
            ("Origin", ORIGIN),
            ("Access-Control-Request-Method", "GET"),
            ("Access-Control-Request-Headers", "Range"),
        ],
        &serde_json::Value::Null,
    );
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(answer.header("access-control-allow-origin"), Some("*"));
    assert_eq!(
        answer.header("access-control-expose-headers"),
        Some("Content-Range, Content-Length, Accept-Ranges")
    );
    assert_eq!(answer.header("access-control-allow-credentials"), None);
    if method == "OPTIONS" {
        assert_eq!(
            answer.header("access-control-allow-methods"),
            Some("GET, HEAD, OPTIONS")
        );
        assert!(
            answer
                .header("access-control-allow-headers")
                .is_some_and(|h| h.contains("Range"))
        );
    }
    answer
}

fn loaded() -> Media {
    RECEIVER_CASE
        .lock()
        .expect("receiver fixture")
        .loads
        .last()
        .expect("an item was loaded")
        .clone()
}

/// What the node says of `session` once its device has answered.
fn settled(lab: &Lab, session: &str) -> serde_json::Value {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let listed = lab.get("/api/v1/sessions").json();
        let state = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|kept| kept["session"] == session)
            .unwrap_or_else(|| panic!("no session {session}: {listed}"))["state"]
            .clone();
        if state["state"] != "starting" {
            return state;
        }
        assert!(Instant::now() < until, "{state}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn local<'a>(lab: &Lab, address: &'a str) -> &'a str {
    address
        .strip_prefix(&lab.server.url())
        .expect("the node's public address")
}

#[test]
fn a_cast_chooses_and_retries_ticketed_inputs_and_keeps_the_owners_place() {
    use areyto_api::guatiao::ToValue as _;
    use areyto_core::{Store as _, play::PlayProfile};
    use serde_json::{Value, json};

    let mock = MockReceivers::new(receiver(), 2000);
    RECEIVER_CASE.lock().expect("receiver fixture").mock = Some(mock.clone());
    let lab = Lab::with_library("cast-node", "cibucan_hls_plugin", link_receiver);
    let mut picture = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(
            &mut std::io::Cursor::new(&mut picture),
            image::ImageFormat::Png,
        )
        .expect("a picture");
    lab.library(&[
        ("one.pcap", &support::capture(false)),
        ("still.png", &picture),
    ]);
    lab.scan();
    let id = lab.ids("kind:capture").remove(0);
    let item = format!("/api/v1/items/{}", support::item_ref(&id));
    let path = format!("{item}/play");
    let targets = format!("{item}/targets");
    let body = json!({ "target": "test_receivers", "destination": DEVICE, "start": { "ms": 20 } });
    let offered = |key: &str| {
        lab.get_as(&targets, Some(key), &[]).json()["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|offer| offer["mode"] == "cast")
            .cloned()
    };

    // The default profile is enough; one without `net.connect` hides the device.
    assert!(offered(&lab.admin).is_some());
    let access = &lab.node.access;
    let admin = access.by_key(&lab.admin).unwrap().unwrap().person;
    let reader = access.add_key("reader", &["readers"]).unwrap();
    access
        .grant("group:readers", &["read", "play", "play.stream"])
        .unwrap();
    let caster = access.add_key("caster", &["casters"]).unwrap();
    access
        .grant("group:casters", &["read", "play.cast"])
        .unwrap();
    let profile = |needs: Vec<String>| {
        let profile = PlayProfile {
            needs,
            ..PlayProfile::default()
        };
        lab.node
            .store()
            .put_setting("play_profile", &admin, &profile.to_value().unwrap())
            .unwrap();
    };
    profile(Vec::new());
    assert!(offered(&lab.admin).is_none());
    profile(PlayProfile::default().needs);
    {
        let mut store = lab.node.store();
        let mut capture = store.item(&id).unwrap().unwrap();
        capture.shape.stream = Some(areyto_api::shape::StreamShape {
            duration_ms: Some(5000),
            ..Default::default()
        });
        store.put_item(&capture).unwrap();
    }
    assert!(offered(&reader).is_none());
    let refused = lab.send_as("POST", &path, &reader, &body);
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(refused.text().contains("play.cast"));
    assert!(RECEIVER_CASE.lock().unwrap().loads.is_empty());
    assert_eq!(offered(&lab.admin).unwrap()["destination"]["id"], DEVICE);

    let start = |path: &str| {
        let response = lab.post(path, &body);
        assert_eq!(response.status, 201, "{}", response.text());
        let session = response.json()["session"].as_str().unwrap().to_string();
        settled(&lab, &session);
        session
    };
    let session = start(&path);
    let direct = loaded();
    assert_eq!(direct.id.as_deref(), Some(session.as_str()));
    assert_eq!(direct.format, ORIGINAL);
    assert_eq!(direct.title.as_deref(), Some("one"));
    assert_eq!(direct.range.as_ref().unwrap().start, 20);
    assert!(!direct.paused);
    let address = local(&lab, &direct.address);
    let got = cors(&lab, "GET", address, 200);
    assert_eq!(got.body, support::capture(false));
    cors(&lab, "HEAD", address, 200);
    cors(&lab, "OPTIONS", address, 204);
    let stream = format!("{item}/stream");
    let keyed = lab.get_as(&stream, Some(&lab.admin), &[("Origin", ORIGIN)]);
    assert_eq!(keyed.status, 200);
    assert_eq!(keyed.header("access-control-allow-origin"), None);
    let options = lab.request(
        "OPTIONS",
        &stream,
        Some(&lab.admin),
        &[("Origin", ORIGIN)],
        &Value::Null,
    );
    assert_eq!(options.header("access-control-allow-origin"), None);
    let second = lab
        .ids("")
        .into_iter()
        .find(|id| id.ends_with("still.png"))
        .unwrap();
    let still = format!("/api/v1/items/{}", support::item_ref(&second));
    let forged = format!("{still}/stream?{}", address.split_once('?').unwrap().1);
    assert_eq!(lab.get_as(&forged, None, &[]).status, 401);
    let range = lab.get_as(address, None, &[("Origin", ORIGIN), ("Range", "bytes=0-1")]);
    assert_eq!(range.status, 206);
    assert_eq!(range.header("access-control-allow-origin"), Some("*"));
    assert!(range.header("content-range").is_some());

    let commands = format!("/api/v1/sessions/{session}/commands");
    assert_eq!(
        lab.send_as("POST", &commands, &reader, &json!({"name":"pause"}))
            .status,
        404
    );
    for command in [
        json!({"name":"pause"}),
        json!({"name":"seek","value":1000}),
        json!({"name":"volume","value":400}),
        json!({"name":"mute","value":true}),
    ] {
        let response = lab.post(&commands, &command);
        assert_eq!(response.status, 204, "{}", response.text());
    }
    let listed = lab.get("/api/v1/sessions").json()["sessions"][0].clone();
    assert_eq!(listed["target"], "test_receivers");
    assert_eq!(listed["destination"]["id"], DEVICE);
    assert_eq!(listed["destination"]["name"], receiver().name);
    assert_eq!(listed["yours"], true);
    assert!(listed["age_ms"].is_number());
    let state = listed["state"].clone();
    assert_eq!(state["position_ms"], 1000);
    assert_eq!(state["state"], "paused");
    assert_eq!(state["volume"], 400);
    assert_eq!(state["muted"], true);
    assert_eq!(state["seekable"]["end"], 5000);
    assert!(state["position_unix_ms"].is_number());
    assert!(state["can"].as_array().unwrap().contains(&json!("play")));
    let unavailable = lab.post(&commands, &json!({"name":"go_live"}));
    assert_eq!(unavailable.status, 409);
    assert!(unavailable.text().contains("cannot do that now"));
    let personal = format!("{item}/state");
    assert_eq!(lab.get(&personal).json()["position_ms"], 1000);
    assert_eq!(state["away"], false);
    assert_eq!(state["live"], false);
    let stands = |away: bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let state = lab.get("/api/v1/sessions").json()["sessions"][0]["state"].clone();
            if state["away"] == json!(away) {
                return state;
            }
            assert!(Instant::now() < until, "{state}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    mock.away();
    let state = stands(true);
    assert_eq!(state["state"], "paused", "what it said last");
    assert_eq!(state["position_ms"], 1000);
    mock.back();
    stands(false);
    assert_eq!(lab.post(&commands, &json!({"name":"play"})).status, 204);
    mock.advance(5000);
    let ended = lab.get("/api/v1/sessions").json();
    assert_eq!(ended["sessions"][0]["state"]["state"], "ended");
    assert_eq!(lab.get(&personal).json()["played"], 1);
    assert_eq!(lab.get_as(address, None, &[]).status, 401);

    let picture_session = start(&format!("{still}/play"));
    let loaded_picture = loaded();
    let artwork = local(&lab, &loaded_picture.artwork[0]);
    cors(&lab, "GET", artwork, 200);
    cors(&lab, "OPTIONS", artwork, 204);
    let still_path = local(&lab, &loaded_picture.address);
    assert_eq!(
        lab.get_as(
            &format!(
                "{}/artwork/thumb?{}",
                still,
                still_path.split_once('?').unwrap().1
            ),
            None,
            &[],
        )
        .status,
        401
    );
    assert_eq!(
        lab.delete_as(
            &format!("/api/v1/sessions/{picture_session}"),
            Some(&lab.admin)
        )
        .status,
        204
    );

    RECEIVER_CASE.lock().unwrap().direct = false;
    assert!(
        offered(&lab.admin).unwrap()["notice"]
            .as_str()
            .unwrap()
            .contains("prepare")
    );
    let mut standing = body.clone();
    standing["paused"] = json!(true);
    let converted = lab.post(&path, &standing);
    assert_eq!(converted.status, 201, "{}", converted.text());
    let converted = converted.json()["session"].as_str().unwrap().to_string();
    settled(&lab, &converted);
    assert_eq!(loaded().format, LIST);
    assert!(loaded().paused);
    assert_eq!(
        lab.delete_as(&format!("/api/v1/sessions/{converted}"), Some(&lab.admin))
            .status,
        204
    );

    let casting = lab.send_as("POST", &path, &caster, &body);
    assert_eq!(casting.status, 201, "{}", casting.text());
    let casting = casting.json()["session"].as_str().unwrap().to_string();
    settled(&lab, &casting);
    let listed = loaded();
    cors(&lab, "GET", local(&lab, &listed.address), 200);
    assert_eq!(
        lab.delete_as(&format!("/api/v1/sessions/{casting}"), Some(&caster))
            .status,
        204
    );

    RECEIVER_CASE.lock().unwrap().direct = true;
    RECEIVER_CASE.lock().unwrap().asleep = true;
    let asleep = lab.post(&path, &body);
    assert_eq!(asleep.status, 201, "{}", asleep.text());
    let asleep = asleep.json()["session"].as_str().unwrap().to_string();
    let waiting = lab.get("/api/v1/sessions").json();
    assert_eq!(waiting["sessions"][0]["state"]["state"], "starting");
    let early = lab.post(
        &format!("/api/v1/sessions/{asleep}/commands"),
        &json!({"name": "pause"}),
    );
    assert_eq!(early.status, 409, "{}", early.text());
    RECEIVER_CASE.lock().unwrap().asleep = false;
    assert_eq!(settled(&lab, &asleep)["state"], "playing");
    assert_eq!(
        lab.delete_as(&format!("/api/v1/sessions/{asleep}"), Some(&lab.admin))
            .status,
        204
    );

    RECEIVER_CASE.lock().unwrap().unreachable = true;
    let failed = lab.post(&path, &body);
    assert_eq!(failed.status, 201, "{}", failed.text());
    let failed = settled(&lab, failed.json()["session"].as_str().unwrap());
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["reason"], "the receiver could not be opened");
    RECEIVER_CASE.lock().unwrap().unreachable = false;

    mock.refuse(ORIGINAL);
    let mut events = lab.node.listen();
    let session = start(&path);
    let fallback = loaded();
    assert_eq!(fallback.format, LIST);
    assert_eq!(fallback.piece_format.as_deref(), Some(PACKET));
    assert_eq!(fallback.id.as_deref(), Some(session.as_str()));
    let entry = local(&lab, &fallback.address);
    let list = cors(&lab, "GET", entry, 200).text();
    cors(&lab, "OPTIONS", entry, 204);
    let filename = list
        .lines()
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap();
    let piece = format!("{}/{filename}", entry.rsplit_once('/').unwrap().0);
    assert_eq!(cors(&lab, "GET", &piece, 200).body, bytes_of(0));
    cors(&lab, "HEAD", &piece, 200);
    cors(&lab, "OPTIONS", &piece, 204);
    let mut retries = 0;
    while let Ok(event) = events.try_recv() {
        assert!(!event.text.contains(&fallback.address));
        if event.text.contains("trying the next choice") {
            retries += 1;
        }
    }
    assert_eq!(retries, 1);
    mock.by_others(RemoteState {
        phase: cibucan::receivers::Phase::Playing,
        media: Some(cibucan::receivers::Playing {
            id: Some("somebody-elses-item".to_string()),
            ..Default::default()
        }),
        can: vec![cibucan::receivers::Action::Stop],
        ..RemoteState::default()
    });
    assert_eq!(
        lab.delete_as(&format!("/api/v1/sessions/{session}"), Some(&lab.admin))
            .status,
        204
    );
    assert_eq!(
        mock.open(DEVICE, Quiet.into_object())
            .unwrap()
            .state()
            .unwrap()
            .media
            .unwrap()
            .id
            .as_deref(),
        Some("somebody-elses-item")
    );
    assert_eq!(lab.get_as(entry, None, &[]).status, 401);
    assert_eq!(lab.get_as(&piece, None, &[]).status, 401);
}

struct Quiet;

impl RemoteEvents for Quiet {
    fn changed(&mut self, _: RemoteState) -> Result<(), ProviderError> {
        Ok(())
    }
    fn away(&mut self, _: &str) {}
    fn back(&mut self, _: RemoteState) -> Result<(), ProviderError> {
        Ok(())
    }
    fn gone(&mut self, _: &str) {}
}

mod receiver_library {
    use super::ReceiverFixture;
    areyto_api::guatiao::local_providers!(
        id = "areyto-receiver-tests",
        version = "0.0.0",
        providers = [ReceiverFixture]
    );
}

fn link_receiver(host: &mut PluginHost) {
    link(host);
    host.register_local("receiver-tests", receiver_library::library)
        .expect("linked");
}
