//! The helper and the target together. The replays run inside an unprivileged user and network
//! namespace (`unshare -rn`) holding a veth pair: the test process starts itself again there, sends
//! onto `v0` and reads `v1` with a raw socket.

// Off Linux the replays are ignored tests, and what only they use is left idle.
#![cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, unused_imports, clippy::needless_return)
)]

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::play_target::{Input, PlayRequest, SessionState};
use areyto_api::models::ItemRecord;
use areyto_api::{PlayEvents, PlayTarget, formats, names};
use areyto_target_replay::Replay;

const HELPER: &str = env!("CARGO_BIN_EXE_areyto-replay");

/// Set in the copy of the test process that runs inside the namespace.
const INSIDE: &str = "AREYTO_REPLAY_TEST_INSIDE";

/// The ethertype of the test frames (IEEE 802 local experimental), so nothing else the namespace
/// sends is counted.
const ETHERTYPE: [u8; 2] = [0x88, 0xb5];

/// Frame `n` of the test capture: broadcast, from `02:00:00:00:00:0n`, a numbered payload.
fn frame(n: u8) -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&[0x02, 0, 0, 0, 0, n]);
    f.extend_from_slice(&ETHERTYPE);
    f.extend_from_slice(format!("areyto replay frame {n}").as_bytes());
    f.resize(60, n);
    f
}

/// A legacy little-endian microsecond pcap of three Ethernet frames, 500 ms apart.
fn capture() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xa1b2_c3d4_u32.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&4_u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&65_535_u32.to_le_bytes());
    out.extend_from_slice(&1_u32.to_le_bytes());
    for (n, (seconds, micros)) in [(1, (1000_u32, 0_u32)), (2, (1000, 500_000)), (3, (1001, 0))] {
        let data = frame(n);
        let len = u32::try_from(data.len()).expect("a small frame");
        for word in [seconds, micros, len, len] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(&data);
    }
    out
}

/// Serves `body` once over HTTP on loopback, answering its URL.
fn serve(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!(
        "http://{}/capture",
        listener.local_addr().expect("an address")
    );
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut request = Vec::new();
        let mut byte = [0_u8; 1];
        while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            request.push(byte[0]);
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });
    url
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl PlayEvents for Log {
    fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError> {
        self.0.lock().expect("log").push(state.state);
        Ok(())
    }
    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError> {
        self.0.lock().expect("log").push(format!("{done}/{of}"));
        Ok(())
    }
    fn ended(&mut self) -> Result<(), ProviderError> {
        self.0.lock().expect("log").push("ended()".to_string());
        Ok(())
    }
    fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
        self.0
            .lock()
            .expect("log")
            .push(format!("failed({reason})"));
        Ok(())
    }
}

fn item() -> Map {
    ItemRecord {
        id: "item:1".to_string(),
        content_type: "pcap".to_string(),
        item_kind: "capture".to_string(),
        format: Some(formats::PCAP.to_string()),
        ..ItemRecord::default()
    }
    .to_map()
    .expect("a map")
}

/// A file laid out as `/proc/net/dev` listing the one interface `v0`.
struct Interfaces(PathBuf);

impl Interfaces {
    fn new(name: &str) -> Interfaces {
        let file =
            std::env::temp_dir().join(format!("areyto-helper-{name}-{}", std::process::id()));
        std::fs::write(&file, "Inter-|\n face |\n    v0: 0 0 0 0\n").expect("the interface list");
        Interfaces(file)
    }
}

impl Drop for Interfaces {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn the_helper_refuses_what_it_was_not_asked_clearly() {
    let usage = |args: &[&str]| {
        let out = Command::new(HELPER)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("the helper ran");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for args in [
        &[][..],
        &["--interface"],
        &["--interface", "v0", "--loud"],
        &["--interface", "v0", "--timing", "warp"],
    ] {
        let (code, stderr) = usage(args);
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("usage: areyto-replay"), "{stderr}");
    }
    let (code, stderr) = usage(&["--interface", "areyto-no-such-interface"]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("areyto-no-such-interface"), "{stderr}");
}

/// Its frames are with the helper at once, which would go on sending them.
#[cfg(unix)]
#[test]
fn a_cancelled_replay_stops_a_helper_that_holds_every_frame() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};

    /// Dropped when the target has done with the helper.
    struct Held(Log, #[allow(dead_code)] Sender<()>);
    impl PlayEvents for Held {
        fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError> {
            self.0.state_changed(state)
        }
        fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError> {
            self.0.progress(done, of)
        }
        fn ended(&mut self) -> Result<(), ProviderError> {
            self.0.ended()
        }
        fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
            self.0.failed(reason)
        }
    }

    let interfaces = Interfaces::new("cancel");
    let helper = std::env::temp_dir().join(format!("areyto-slow-helper-{}", std::process::id()));
    let read = helper.with_extension("read");
    let script = format!(
        "#!/bin/sh\ncat >/dev/null\ntouch '{}'\nexec sleep 60\n",
        read.display()
    );
    std::fs::write(&helper, script).expect("the helper");
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).expect("runnable");

    let log = Log::default();
    let (held, done) = mpsc::channel();
    let mut session = Replay::new(&helper, vec!["v0".to_string()])
        .with_interfaces(&interfaces.0)
        .open(
            PlayRequest {
                destination: "v0".to_string(),
                format: formats::PCAP.to_string(),
                input: Input {
                    url: serve(capture()),
                    expires_s: None,
                },
                ..PlayRequest::default()
            },
            Held(log.clone(), held).into_object(),
        )
        .expect("opened");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !read.exists() {
        assert!(Instant::now() < deadline, "the helper read nothing");
        std::thread::sleep(Duration::from_millis(10));
    }
    let cancel = areyto_api::kinds::play_target::Command::new(names::command::CANCEL);
    session.command(cancel).expect("cancelled");
    assert_eq!(
        done.recv_timeout(Duration::from_secs(20)),
        Err(RecvTimeoutError::Disconnected),
        "the helper went on"
    );
    let state = session.state().expect("a state");
    assert_eq!(state.state, names::state::ENDED);
    assert_eq!(state.reason.as_deref(), Some("cancelled"));
    let told = log.0.lock().expect("log").clone();
    assert!(!told.iter().any(|e| e.contains('(')), "{told:?}");
    let _ = std::fs::remove_file(&helper);
    let _ = std::fs::remove_file(&read);
}

#[test]
fn the_target_passes_the_play_target_suite() {
    let interfaces = Interfaces::new("suite");
    let replay = Replay::new(HELPER, vec!["v0".to_string()]).with_interfaces(&interfaces.0);
    let report = areyto_api::testing::suites::play_target(&replay, &item());
    report.assert_ok();
}

/// Runs `test` again inside a new user and network namespace, answering `true` there.
fn inside(test: &str) -> bool {
    if std::env::var_os(INSIDE).is_some() {
        return true;
    }
    let exe = std::env::current_exe().expect("this test binary");
    // Its output is shown only when it fails, so its own summary is not counted as a suite's.
    let out = Command::new("unshare")
        .arg("-rn")
        .arg(exe)
        .args(["--exact", test, "--test-threads=1"])
        .env(INSIDE, test)
        .output()
        .expect("unshare ran");
    assert!(
        out.status.success(),
        "{test} inside the namespace: {}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    false
}

fn ip(args: &str) {
    let status = Command::new("ip")
        .args(args.split(' '))
        .status()
        .expect("ip ran");
    assert!(status.success(), "ip {args}: {status}");
}

/// Reads `v1` for the test frames, each with when it arrived, until `count` or five seconds.
#[cfg(target_os = "linux")]
fn listen(count: usize) -> std::thread::JoinHandle<Vec<(Vec<u8>, Instant)>> {
    use pnet_datalink::{Channel, Config};
    let interface = pnet_datalink::interfaces()
        .into_iter()
        .find(|i| i.name == "v1")
        .expect("v1");
    let config = Config {
        read_timeout: Some(Duration::from_millis(20)),
        ..Config::default()
    };
    let Ok(Channel::Ethernet(_, mut rx)) = pnet_datalink::channel(&interface, config) else {
        panic!("a raw socket on v1");
    };
    std::thread::spawn(move || {
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while got.len() < count && Instant::now() < deadline {
            if let Ok(f) = rx.next()
                && f.get(12..14) == Some(&ETHERTYPE[..])
            {
                got.push((f.to_vec(), Instant::now()));
            }
        }
        got
    })
}

/// Replays the test capture onto `v0` through the target with `timing`, answering what `v1` saw.
#[cfg(target_os = "linux")]
fn replay_in_namespace(timing: &str) -> Vec<(Vec<u8>, Instant)> {
    ip("link set lo up");
    ip("link add v0 type veth peer name v1");
    ip("link set v0 up");
    ip("link set v1 up");
    let listening = listen(3);
    let replay = Replay::new(HELPER, vec!["v0".to_string()]);
    let mut options = Map::new();
    options.set("timing", timing);
    let log = Log::default();
    let mut session = replay
        .open(
            PlayRequest {
                destination: "v0".to_string(),
                input: Input {
                    url: serve(capture()),
                    expires_s: None,
                },
                format: formats::PCAP.to_string(),
                options,
                ..PlayRequest::default()
            },
            log.clone().into_object(),
        )
        .expect("the replay started");
    let got = listening.join().expect("the listener");
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.state().expect("a state").state == names::state::PLAYING
        || session.state().expect("a state").state == names::state::STARTING
    {
        assert!(
            Instant::now() < deadline,
            "the replay did not end: {:?}",
            log.0
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        session.state().expect("a state").state,
        names::state::ENDED,
        "{:?}",
        log.0
    );
    let events = log.0.lock().expect("log").clone();
    assert_eq!(
        events.last().map(String::as_str),
        Some("ended()"),
        "{events:?}"
    );
    assert!(events.contains(&"3/3".to_string()), "{events:?}");
    got
}

#[test]
#[cfg_attr(
    not(areyto_netns),
    ignore = "needs `unshare -rn` to make a user and network namespace with a veth pair"
)]
fn a_replay_delivers_the_capture_s_frames_byte_for_byte_and_in_order() {
    if !inside("a_replay_delivers_the_capture_s_frames_byte_for_byte_and_in_order") {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let got = replay_in_namespace("top");
        let frames: Vec<Vec<u8>> = got.into_iter().map(|(f, _)| f).collect();
        assert_eq!(frames, [frame(1), frame(2), frame(3)]);
    }
}

#[test]
#[cfg_attr(
    not(areyto_netns),
    ignore = "needs `unshare -rn` to make a user and network namespace with a veth pair"
)]
fn a_replay_ten_times_faster_shrinks_the_recorded_gaps_tenfold() {
    if !inside("a_replay_ten_times_faster_shrinks_the_recorded_gaps_tenfold") {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let got = replay_in_namespace("multiplier=10");
        assert_eq!(got.len(), 3);
        let gap = got[1].1.duration_since(got[0].1);
        assert!(
            (Duration::from_millis(30)..=Duration::from_millis(100)).contains(&gap),
            "500 ms recorded, {gap:?} measured"
        );
    }
}
