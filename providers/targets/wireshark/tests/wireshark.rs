//! The stream Wireshark reads, and the target writing it into a named pipe.

// Off Unix the tests of what only it has are left out, and what only they use is left idle.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use core::sync::atomic::AtomicBool;
use core::time::Duration;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use areyto_api::guatiao::Map;
use areyto_api::kinds::play_target::{Input, PlayRequest};
use areyto_api::models::ItemRecord;
use areyto_api::testing::http::{Route, Server};
use areyto_api::{PlayEvents as _, PlayTarget, error, formats, names, needs};
use areyto_kit::capture::{self, Frame, write};
use areyto_target_wireshark::{Pace, Wireshark, WiresharkConfig, stream};

fn data(n: u8) -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&[0x02, 0, 0, 0, 0, n]);
    f.extend_from_slice(&[0x88, 0xb5]);
    f.resize(60, n);
    f
}

fn frames(gap_ms: u32) -> Vec<(Vec<u8>, (i64, u32))> {
    (1..=3_u8)
        .map(|n| (data(n), (1000, (u32::from(n) - 1) * gap_ms * 1_000_000)))
        .collect()
}

fn frame<'a>(index: u64, data: &'a [u8], at: (i64, u32)) -> Frame<'a> {
    Frame {
        index,
        interface: 0,
        link: 1,
        at: Some(at),
        data,
        original: u32::try_from(data.len()).expect("small"),
    }
}

/// A legacy pcap of three Ethernet frames, `gap_ms` apart.
fn legacy(gap_ms: u32) -> Vec<u8> {
    let mut out = Vec::new();
    write::legacy_header(&mut out, 1);
    for (i, (bytes, at)) in frames(gap_ms).iter().enumerate() {
        write::legacy_record(&mut out, &frame(i as u64, bytes, *at));
    }
    out
}

/// The same frames as a pcapng.
fn pcapng(gap_ms: u32) -> Vec<u8> {
    let mut out = Vec::new();
    write::section_header(&mut out);
    write::interface(&mut out, 1);
    for (i, (bytes, at)) in frames(gap_ms).iter().enumerate() {
        write::packet(&mut out, 0, &frame(i as u64, bytes, *at));
    }
    out
}

fn streamed(input: &[u8], pace: Pace) -> Vec<u8> {
    let mut out = Vec::new();
    stream(input, pace, &mut out, &AtomicBool::new(false)).expect("streamed");
    out
}

fn walked(bytes: &[u8]) -> (&'static str, Vec<Vec<u8>>) {
    let mut seen = Vec::new();
    let walk = capture::frames(bytes, |f| {
        seen.push(f.data.to_vec());
        true
    })
    .expect("a capture");
    (walk.format, seen)
}

#[test]
fn unpaced_the_stream_is_the_capture_byte_for_byte() {
    for capture in [legacy(100), pcapng(100)] {
        assert_eq!(streamed(&capture, Pace::None), capture);
    }
}

#[test]
fn paced_the_stream_is_a_pcapng_arriving_as_recorded() {
    let begun = Instant::now();
    let out = streamed(&legacy(100), Pace::Original);
    let took = begun.elapsed();
    assert!(
        (Duration::from_millis(190)..Duration::from_secs(2)).contains(&took),
        "two gaps of 100 ms took {took:?}"
    );
    let (format, seen) = walked(&out);
    assert_eq!(format, "pcapng");
    assert_eq!(seen, [data(1), data(2), data(3)]);
    let again = streamed(&pcapng(0), Pace::Original);
    assert_eq!(walked(&again).1, [data(1), data(2), data(3)]);
    let stop = AtomicBool::new(true);
    let e = stream(legacy(0).as_slice(), Pace::None, &mut Vec::new(), &stop).expect_err("stopped");
    assert_eq!(e.kind(), std::io::ErrorKind::Interrupted);
    let e =
        stream(legacy(0).as_slice(), Pace::Original, &mut Vec::new(), &stop).expect_err("stopped");
    assert_eq!(e.kind(), std::io::ErrorKind::Interrupted);
    let e = stream(
        &b"not a capture"[..],
        Pace::Original,
        &mut Vec::new(),
        &AtomicBool::new(false),
    )
    .expect_err("not a capture");
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
    assert!(Pace::parse("fast").is_err());
}

/// What `tshark -r -` makes of `bytes`: one line per packet, its length.
fn tshark(bytes: &[u8]) -> Vec<String> {
    let mut child = Command::new("tshark")
        .args(["-r", "-", "-T", "fields", "-e", "frame.len"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("tshark ran");
    child
        .stdin
        .take()
        .expect("its input")
        .write_all(bytes)
        .expect("written");
    let out = child.wait_with_output().expect("tshark ended");
    assert!(out.status.success(), "tshark: {}", out.status);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
#[cfg_attr(
    not(areyto_tshark),
    ignore = "needs `tshark` (Wireshark's command line) installed"
)]
fn tshark_reads_three_packets_from_either_stream() {
    assert_eq!(
        tshark(&streamed(&legacy(10), Pace::None)),
        ["60", "60", "60"]
    );
    assert_eq!(
        tshark(&streamed(&legacy(10), Pace::Original)),
        ["60", "60", "60"]
    );
}

fn item(format: &str) -> Map {
    ItemRecord {
        id: "item:1".to_string(),
        content_type: "pcap".to_string(),
        item_kind: "capture".to_string(),
        format: Some(format.to_string()),
        ..ItemRecord::default()
    }
    .to_map()
    .expect("a map")
}

/// A folder holding the named pipe `lab` and the plain file `notes`.
struct Pipes(PathBuf);

impl Pipes {
    fn new(name: &str) -> Pipes {
        let dir = std::env::temp_dir().join(format!("areyto-pipes-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the folder");
        std::fs::write(dir.join("notes"), "not a pipe").expect("a file");
        let made = Command::new("mkfifo")
            .arg(dir.join("lab"))
            .status()
            .expect("mkfifo ran");
        assert!(made.success());
        Pipes(dir)
    }

    fn target(&self) -> Wireshark {
        Wireshark::new(Some(self.0.clone()))
    }
}

impl Drop for Pipes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_pipe(path: &Path) -> std::thread::JoinHandle<Vec<u8>> {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .expect("the pipe opened")
            .read_to_end(&mut bytes)
            .expect("read");
        bytes
    })
}

#[test]
fn without_a_pipes_folder_it_offers_nothing() {
    let none = Wireshark::new(None);
    assert!(error::is_unsupported(
        &none.destinations().expect_err("no folder")
    ));
    let info = none.describe().expect("described");
    assert_eq!(info.mode, names::mode::STREAM);
    assert_eq!(info.right, names::right::STREAM);
    assert_eq!(info.needs, [needs::FS_WRITE]);
    assert!(!info.privileged);
}

#[cfg(unix)]
#[test]
fn each_named_pipe_in_the_folder_is_a_destination() {
    let pipes = Pipes::new("list");
    let target = pipes.target();
    let destinations = target.destinations().expect("destinations");
    assert_eq!(destinations.len(), 1, "{destinations:?}");
    assert_eq!(destinations[0].id, "lab");
    assert_eq!(destinations[0].kind, names::destination::TOOL);
    assert!(
        target
            .fit(&item(formats::PCAPNG), "lab")
            .expect("a fit")
            .direct
    );
    assert!(
        !target
            .fit(&item(formats::PCAP), "notes")
            .expect("a fit")
            .direct
    );
    assert!(!target.fit(&item("video/mp4"), "lab").expect("a fit").direct);
    areyto_api::testing::suites::play_target(&target, &item(formats::PCAP)).assert_ok();
}

#[cfg(unix)]
#[test]
fn the_target_writes_the_capture_into_the_pipe_wireshark_reads() {
    let pipes = Pipes::new("open");
    let target = pipes.target();
    let capture = legacy(10);
    let server = Server::start(vec![Route::new("/capture", capture.clone())]);
    let reading = read_pipe(&pipes.0.join("lab"));
    let mut options = Map::new();
    options.set("pace", "none");
    let mut session = target
        .open(
            PlayRequest {
                destination: "lab".to_string(),
                input: Input {
                    url: format!("{}/capture", server.url()),
                    expires_s: None,
                },
                format: formats::PCAP.to_string(),
                options,
                ..PlayRequest::default()
            },
            areyto_api::testing::suites::EventLog::default().into_object(),
        )
        .expect("opened");
    assert_eq!(reading.join().expect("the reader"), capture);
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.state().expect("a state").state != names::state::ENDED {
        assert!(Instant::now() < deadline, "the stream did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
    let refused = target.open(
        PlayRequest {
            destination: "notes".to_string(),
            ..PlayRequest::default()
        },
        areyto_api::testing::suites::EventLog::default().into_object(),
    );
    assert!(refused.is_err(), "a plain file is never written");
}

#[test]
fn the_folder_of_pipes_is_a_setting() {
    let target = Wireshark::try_from(WiresharkConfig {
        pipes: Some("the/pipes".to_string()),
    })
    .expect("set up");
    assert!(format!("{target:?}").contains("the/pipes"));
}
