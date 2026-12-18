//! Pinned files fetched from a server on this machine that answers once.
#![cfg(feature = "fetch")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use areyto_kit::fetch::{Fetched, Pinned, fetch, sha256};

/// Serves `body` once, at any path, and answers its URL.
fn serve_once(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/data.bin", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });
    url
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("areyto-kit-fetch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

const BODY: &[u8] = b"a model, say";

fn digest() -> String {
    sha256(BODY).unwrap().0
}

#[test]
fn sha256_is_lowercase_hex_with_the_size() {
    let (hex, size) = sha256(&b"abc"[..]).unwrap();
    assert_eq!(
        hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(size, 3);
}

#[test]
fn downloads_checks_and_then_keeps_without_asking_again() {
    let dir = scratch("ok");
    let dest = dir.join("sub").join("model.onnx");
    let sha = digest();
    let pin = Pinned {
        url: &serve_once(BODY.to_vec()),
        sha256: &sha,
        size: BODY.len() as u64,
    };
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Downloaded);
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    // The server has gone: keeping the file must not ask it again.
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Kept);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wrong_digest_or_size_leaves_nothing_behind() {
    let dir = scratch("bad");
    let dest = dir.join("model.onnx");
    let sha = digest();
    for (body, why) in [
        (b"a model, sad".to_vec(), "digest"),
        ([BODY, b"!"].concat(), "longer"),
        (BODY[..4].to_vec(), "shorter"),
    ] {
        let pin = Pinned {
            url: &serve_once(body),
            sha256: &sha,
            size: BODY.len() as u64,
        };
        let error = fetch(&pin, &dest).unwrap_err();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidData,
            "{why}: {error}"
        );
        assert!(
            error.to_string().contains(&sha),
            "{why}: names the pinned digest: {error}"
        );
        assert!(
            !dest.exists() && std::fs::read_dir(&dir).unwrap().next().is_none(),
            "{why}: nothing left"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stale_file_is_replaced() {
    let dir = scratch("stale");
    let dest = dir.join("model.onnx");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&dest, b"an older model").unwrap();
    let sha = digest();
    let pin = Pinned {
        url: &serve_once(BODY.to_vec()),
        sha256: &sha,
        size: BODY.len() as u64,
    };
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Downloaded);
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_latest_version_is_downloaded_and_its_digest_answered() {
    use areyto_kit::fetch::{Latest, fetch_latest};
    let dir = scratch("latest");
    let dest = dir.join("cities.txt");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&dest, b"yesterday's").unwrap();
    let file = Latest {
        url: &serve_once(BODY.to_vec()),
        max_size: BODY.len() as u64,
    };
    assert_eq!(
        fetch_latest(&file, &dest).unwrap(),
        (digest(), BODY.len() as u64)
    );
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);

    let file = Latest {
        url: &serve_once([BODY, b"!"].concat()),
        max_size: BODY.len() as u64,
    };
    let error = fetch_latest(&file, &dest).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData, "{error}");
    assert_eq!(
        std::fs::read(&dest).unwrap(),
        BODY,
        "the last good download stays"
    );
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "no partial file left"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_open_names_the_url_without_its_query() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free port")
        .port();
    let url = format!("http://127.0.0.1:{port}/stream?ticket=secret");
    let Err(error) = areyto_kit::fetch::open(&url, Some("key")) else {
        panic!("nothing listens there");
    };
    let text = error.to_string();
    assert!(text.contains(&format!("127.0.0.1:{port}/stream")), "{text}");
    assert!(!text.contains("secret") && !text.contains("key"), "{text}");
}
