//! `areyto-extcap` as Wireshark runs it, against a fake areyto node.

// Off Unix the tests of what only it has are left out, and what only they use is left idle.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output};

use areyto_api::testing::http::{Route, Server};
use areyto_kit::capture::{Frame, write};

const EXTCAP: &str = env!("CARGO_BIN_EXE_areyto-extcap");
const KEY: &str = "areyto-test-key-0123";
const LIST: &str = "/api/v1/items?q=kind%3Acapture";

fn capture() -> Vec<u8> {
    let mut out = Vec::new();
    write::legacy_header(&mut out, 1);
    for n in 0..3_u8 {
        let data = [n; 60];
        write::legacy_record(
            &mut out,
            &Frame {
                index: u64::from(n),
                interface: 0,
                link: 1,
                at: Some((1000, u32::from(n) * 1_000_000)),
                data: &data,
                original: 60,
            },
        );
    }
    out
}

fn node() -> Server {
    let list = r#"{"items":[{"ref":"aXRlbTo3","id":"item:7","title":"Lab {capture}"},{"ref":"aXRlbTo4","id":"item:8"},{"title":"no ref"}]}"#;
    Server::start(vec![
        Route::new(LIST, list).with_key(KEY),
        Route::new("/api/v1/items/aXRlbTo3/stream", capture()).with_key(KEY),
    ])
}

fn extcap(server: Option<&Server>, key: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(EXTCAP);
    command
        .args(args)
        .env_remove("AREYTO_URL")
        .env_remove("AREYTO_KEY");
    if let Some(server) = server {
        command.env("AREYTO_URL", format!("{}/", server.url()));
    }
    if let Some(key) = key {
        command.env("AREYTO_KEY", key);
    }
    command.output().expect("areyto-extcap ran")
}

fn lines(out: &Output) -> Vec<String> {
    assert!(
        out.status.success(),
        "{}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn it_lists_the_person_s_captures_as_interfaces() {
    let node = node();
    let out = extcap(
        Some(&node),
        Some(KEY),
        &["--extcap-interfaces", "--extcap-version=4.6"],
    );
    assert_eq!(
        lines(&out),
        [
            "extcap {version=0.0.0}{help=https://github.com/Boriken-Dev/areyto}",
            "interface {value=areyto-aXRlbTo3}{display=areyto: Lab  capture }",
            "interface {value=areyto-aXRlbTo4}{display=areyto: item:8}",
        ]
    );
    assert_eq!(node.requests(), [format!("GET {LIST} HTTP/1.1")]);
}

#[test]
fn a_refused_key_or_no_node_is_an_error_that_never_shows_the_key() {
    let node = node();
    let out = extcap(
        Some(&node),
        Some("wrong-key-5555"),
        &["--extcap-interfaces"],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("401"), "{stderr}");
    assert!(!stderr.contains("wrong-key-5555"), "{stderr}");
    let out = extcap(None, Some(KEY), &["--extcap-interfaces"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("AREYTO_URL"));
    for args in [
        &["--loud"][..],
        &[][..],
        &["--extcap-dlts"],
        &["--extcap-config", "--extcap-interface", "eth0"],
    ] {
        let out = extcap(Some(&node), Some(KEY), args);
        assert!(!out.status.success(), "{args:?}");
    }
}

#[test]
fn it_answers_its_link_type_and_its_options() {
    let interface = ["--extcap-interface", "areyto-aXRlbTo3"];
    let dlts = extcap(None, None, &[&["--extcap-dlts"][..], &interface].concat());
    assert_eq!(
        lines(&dlts),
        ["dlt {number=1}{name=EN10MB}{display=Ethernet}"]
    );
    let config = extcap(None, None, &[&interface[..], &["--extcap-config"]].concat());
    let config = lines(&config);
    assert_eq!(config.len(), 3);
    assert!(
        config[0].starts_with("arg {number=0}{call=--pace}"),
        "{config:?}"
    );
    assert!(config[0].ends_with("{type=selector}"));
    assert_eq!(
        config[1],
        "value {arg=0}{value=original}{display=As recorded}{default=true}"
    );
    assert_eq!(
        config[2],
        "value {arg=0}{value=none}{display=At once}{default=false}"
    );
}

struct Fifo(PathBuf);

impl Drop for Fifo {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn a_capture_is_written_into_the_fifo_wireshark_names() {
    let node = node();
    let fifo = Fifo(std::env::temp_dir().join(format!("areyto-extcap-{}", std::process::id())));
    assert!(
        Command::new("mkfifo")
            .arg(&fifo.0)
            .status()
            .expect("mkfifo")
            .success()
    );
    let path = fifo.0.clone();
    let reading = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .expect("the fifo")
            .read_to_end(&mut bytes)
            .expect("read");
        bytes
    });
    let fifo_arg = fifo.0.to_string_lossy().into_owned();
    let out = extcap(
        Some(&node),
        Some(KEY),
        &[
            "--extcap-interface",
            "areyto-aXRlbTo3",
            "--capture",
            "--extcap-capture-filter",
            "tcp port 80",
            "--pace",
            "none",
            "--fifo",
            &fifo_arg,
        ],
    );
    assert!(lines(&out).is_empty());
    assert_eq!(reading.join().expect("the reader"), capture());
    assert_eq!(
        node.requests(),
        ["GET /api/v1/items/aXRlbTo3/stream HTTP/1.1"]
    );
}
