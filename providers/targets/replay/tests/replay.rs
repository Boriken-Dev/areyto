//! The replay target without sending anything: its wire format, its timing, what it offers, and what it refuses
//! before a helper is started.

use core::time::Duration;
use std::path::PathBuf;
use std::time::Instant;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Status, ToValue, Value};
use areyto_api::kinds::play_target::{PlayRequest, SessionState};
use areyto_api::models::ItemRecord;
use areyto_api::{PlayEvents, PlayTarget, error, formats, names, needs};
use areyto_target_replay::{Options, Pacer, Replay, ReplayConfig, Timing, profile, wire};

/// A file laid out as `/proc/net/dev`, listing `lo`, `eth0` and `v0`.
struct Interfaces(PathBuf);

const NET_DEV: &str = "Inter-|   Receive                            |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets
    lo:       0       0    0    0    0     0          0         0        0       0
  eth0: 1234567    8901    0    0    0     0          0         0   234567    1234
    v0:       0       0    0    0    0     0          0         0        0       0
";

impl Interfaces {
    fn new(name: &str) -> Interfaces {
        let file =
            std::env::temp_dir().join(format!("areyto-replay-{name}-{}", std::process::id()));
        std::fs::write(&file, NET_DEV).expect("the interface list");
        Interfaces(file)
    }

    fn replay(&self) -> Replay {
        Replay::new("areyto-replay-not-started", vec!["v0".to_string()]).with_interfaces(&self.0)
    }
}

impl Drop for Interfaces {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Quiet;

impl PlayEvents for Quiet {
    fn state_changed(&mut self, _: SessionState) -> Result<(), ProviderError> {
        Ok(())
    }
    fn progress(&mut self, _: u64, _: u64) -> Result<(), ProviderError> {
        Ok(())
    }
    fn ended(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }
    fn failed(&mut self, _: &str) -> Result<(), ProviderError> {
        Ok(())
    }
}

fn capture(format: &str) -> Map {
    let record = ItemRecord {
        id: "item:1".to_string(),
        content_type: "pcap".to_string(),
        item_kind: "capture".to_string(),
        format: Some(format.to_string()),
        ..ItemRecord::default()
    };
    record.to_map().expect("a record is a map")
}

fn request(destination: &str, options: &Options) -> PlayRequest {
    let options = Map::try_from(options.to_value().expect("options")).expect("options are a map");
    PlayRequest {
        destination: destination.to_string(),
        format: formats::PCAP.to_string(),
        options,
        ..PlayRequest::default()
    }
}

fn refused(replay: &Replay, destination: &str, options: Options) -> ProviderError {
    match replay.open(request(destination, &options), Quiet.into_object()) {
        Ok(_) => panic!("'{destination}' with {options:?} was opened"),
        Err(e) => e,
    }
}

#[test]
fn frames_cross_the_pipe_as_they_were_written() {
    let mut pipe = Vec::new();
    wire::write(&mut pipe, 7, b"first").expect("written");
    wire::write(&mut pipe, 1_500_000_000, b"").expect("written");
    let mut input = pipe.as_slice();
    let mut data = Vec::new();
    assert_eq!(wire::read(&mut input, &mut data).expect("read"), Some(7));
    assert_eq!(data, b"first");
    assert_eq!(
        wire::read(&mut input, &mut data).expect("read"),
        Some(1_500_000_000)
    );
    assert!(data.is_empty());
    assert_eq!(wire::read(&mut input, &mut data).expect("the end"), None);
    // The first frame whole, then 7 bytes of the second's 12-byte header.
    let mut cut = &pipe[..pipe.len() - 5];
    assert_eq!(wire::read(&mut cut, &mut data).expect("whole"), Some(7));
    let short = wire::read(&mut cut, &mut data).expect_err("a cut header");
    assert_eq!(short.kind(), std::io::ErrorKind::UnexpectedEof);
    let mut huge = Vec::new();
    huge.extend_from_slice(&0_u64.to_le_bytes());
    huge.extend_from_slice(&u32::MAX.to_le_bytes());
    let past = wire::read(&mut huge.as_slice(), &mut data).expect_err("a length past the limit");
    assert_eq!(past.kind(), std::io::ErrorKind::InvalidData);
    let big = vec![0_u8; wire::MAX_FRAME + 1];
    assert!(wire::write(&mut Vec::new(), 0, &big).is_err());
    assert!(wire::write(&mut Vec::new(), 0, &big[..wire::MAX_FRAME]).is_ok());
    assert_eq!(wire::nanos(2, 5), 2_000_000_005);
    assert_eq!(wire::nanos(-1, 5), 0);
}

#[test]
fn timings_read_as_they_are_written() {
    for text in ["original", "top", "multiplier=10", "pps=2.5"] {
        assert_eq!(Timing::parse(text).expect(text).to_string(), text);
    }
    for bad in [
        "",
        "fast",
        "multiplier=0",
        "multiplier=-2",
        "pps=x",
        "pps=NaN",
        "multiplier=1e9",
    ] {
        let e = Timing::parse(bad).expect_err(bad);
        assert!(e.status == Status::GUATIAO_ERR_BAD_VALUE, "{bad}: {e:?}");
    }
}

#[test]
fn a_pacer_keeps_the_recorded_gaps_or_its_own() {
    let now = Instant::now();
    let ms = |n: u64| n * 1_000_000;
    let at = |pacer: &mut Pacer, t: u64| pacer.due(t, now).expect("due").duration_since(now);
    let mut original = Pacer::new(Timing::Original);
    assert_eq!(at(&mut original, ms(1000)), Duration::ZERO);
    assert_eq!(at(&mut original, ms(1500)), Duration::from_millis(500));
    assert_eq!(
        at(&mut original, ms(900)),
        Duration::ZERO,
        "a frame before the first goes with it"
    );
    let mut faster = Pacer::new(Timing::Multiplier(10.0));
    at(&mut faster, ms(1000));
    assert_eq!(at(&mut faster, ms(1500)), Duration::from_millis(50));
    let mut rate = Pacer::new(Timing::Pps(4.0));
    assert_eq!(at(&mut rate, ms(9000)), Duration::ZERO);
    assert_eq!(at(&mut rate, ms(1)), Duration::from_millis(250));
    assert_eq!(at(&mut rate, ms(1)), Duration::from_millis(500));
    let mut top = Pacer::new(Timing::Top);
    at(&mut top, 0);
    assert_eq!(at(&mut top, ms(60_000)), Duration::ZERO);
    let mut slow = Pacer::new(Timing::Multiplier(0.001));
    slow.due(0, now);
    let far = slow.due(u64::MAX, now).expect("far, and still a time");
    assert!(far.duration_since(now) > Duration::from_secs(1_000_000_000));
}

#[test]
fn it_is_a_privileged_replay_of_captures_onto_this_node_s_interfaces() {
    let interfaces = Interfaces::new("describe");
    let replay = interfaces.replay();
    let info = replay.describe().expect("described");
    assert_eq!(info.mode, names::mode::REPLAY);
    assert_eq!(info.right, names::right::REPLAY);
    assert!(info.privileged);
    assert!(info.needs.contains(&needs::NET_RAW.to_string()));
    let destinations = replay.destinations().expect("destinations");
    let listed: Vec<(&str, Option<&Value>)> = destinations
        .iter()
        .map(|d| (d.id.as_str(), d.detail.get("isolated")))
        .collect();
    assert_eq!(
        listed,
        [
            ("eth0", Some(&Value::from(false))),
            ("lo", Some(&Value::from(false))),
            ("v0", Some(&Value::from(true))),
        ]
    );
    assert!(
        destinations
            .iter()
            .all(|d| d.kind == names::destination::INTERFACE)
    );
    assert!(
        replay
            .fit(&capture(formats::PCAPNG), "v0")
            .expect("a fit")
            .direct
    );
    assert!(
        replay
            .fit(&capture(formats::PCAP), "eth0")
            .expect("a fit")
            .direct
    );
    let other = replay.fit(&capture("video/mp4"), "v0").expect("a fit");
    assert!(!other.direct && other.reason.is_some());
    let missing = replay.fit(&capture(formats::PCAP), "wlan9").expect("a fit");
    assert!(
        !missing.direct && missing.needs_format.is_none(),
        "{missing:?}"
    );
    let gone = Replay::new("x", Vec::new()).with_interfaces(interfaces.0.join("none"));
    assert!(error::is_unsupported(
        &gone.destinations().expect_err("no interfaces")
    ));
}

#[test]
fn an_interface_not_marked_isolated_is_refused_under_the_isolated_profile() {
    let interfaces = Interfaces::new("refuse");
    let replay = interfaces.replay();
    let e = refused(&replay, "eth0", Options::default());
    assert!(e.status == Status::GUATIAO_ERR_REFUSED, "{e:?}");
    let e = refused(
        &replay,
        "eth0",
        Options {
            profile: Some(profile::ISOLATED.to_string()),
            ..Options::default()
        },
    );
    assert!(e.status == Status::GUATIAO_ERR_REFUSED, "{e:?}");
    let e = refused(&replay, "wlan9", Options::default());
    assert!(e.status == Status::GUATIAO_ERR_NOT_FOUND, "{e:?}");
    let e = refused(
        &replay,
        "v0",
        Options {
            timing: Some("warp".to_string()),
            ..Options::default()
        },
    );
    assert!(e.status == Status::GUATIAO_ERR_BAD_VALUE, "{e:?}");
    let e = refused(
        &replay,
        "v0",
        Options {
            profile: Some("everything".to_string()),
            ..Options::default()
        },
    );
    assert!(e.status == Status::GUATIAO_ERR_BAD_VALUE, "{e:?}");
    let e = refused(
        &replay,
        "eth0",
        Options {
            profile: Some(profile::ANY.to_string()),
            ..Options::default()
        },
    );
    assert!(
        e.status != Status::GUATIAO_ERR_REFUSED,
        "the profile `any` passes the gate, and only the missing helper stops it: {e:?}"
    );
}

#[test]
fn the_isolated_interfaces_are_set_by_name() {
    let set = |isolated: Option<Vec<&str>>| {
        Replay::try_from(ReplayConfig {
            isolated: isolated.map(|names| names.into_iter().map(String::from).collect()),
        })
    };
    let replay = set(Some(vec!["veth0"])).expect("set up");
    assert!(format!("{replay:?}").contains(r#"isolated: ["veth0"]"#));
    let refused = set(Some(vec!["veth0", " "])).expect_err("no name");
    assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE);
    assert!(set(None).is_ok(), "absent, the environment's");
}
