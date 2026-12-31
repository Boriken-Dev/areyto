//! Pinned files fetched from a server on this machine.
#![cfg(feature = "fetch")]

use std::net::TcpListener;

use areyto_api::testing::Folder;
use areyto_api::testing::http::{Route, Server};
use areyto_kit::fetch::{Fetched, Pinned, fetch, sha256};

/// The path every test's file is served at.
const FILE: &str = "/data.bin";

/// A server answering `body` at [`FILE`], and the file's address.
fn serve(body: impl Into<Vec<u8>>) -> (Server, String) {
    let server = Server::start(vec![Route::new(FILE, body)]);
    let url = format!("{}{FILE}", server.url());
    (server, url)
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
    let dir = Folder::new("kit-fetch-ok");
    let dest = dir.join("sub").join("model.onnx");
    let sha = digest();
    let (server, url) = serve(BODY);
    let pin = Pinned {
        url: &url,
        sha256: &sha,
        size: BODY.len() as u64,
    };
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Downloaded);
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Kept);
    assert_eq!(server.requests().len(), 1, "a kept file is not asked for");
}

#[test]
fn a_wrong_digest_or_size_leaves_nothing_behind() {
    let dir = Folder::new("kit-fetch-bad");
    let dest = dir.join("model.onnx");
    let sha = digest();
    for (body, why) in [
        (b"a model, sad".to_vec(), "digest"),
        ([BODY, b"!"].concat(), "longer"),
        (BODY[..4].to_vec(), "shorter"),
    ] {
        let (_server, url) = serve(body);
        let pin = Pinned {
            url: &url,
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
}

#[test]
fn a_stale_file_is_replaced() {
    let dir = Folder::new("kit-fetch-stale");
    let dest = dir.join("model.onnx");
    std::fs::write(&dest, b"an older model").unwrap();
    let sha = digest();
    let (_server, url) = serve(BODY);
    let pin = Pinned {
        url: &url,
        sha256: &sha,
        size: BODY.len() as u64,
    };
    assert_eq!(fetch(&pin, &dest).unwrap(), Fetched::Downloaded);
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);
}

#[test]
fn the_latest_version_is_downloaded_and_its_digest_answered() {
    use areyto_kit::fetch::{Latest, fetch_latest};
    let dir = Folder::new("kit-fetch-latest");
    let dest = dir.join("cities.txt");
    std::fs::write(&dest, b"yesterday's").unwrap();
    let (_server, url) = serve(BODY);
    let file = Latest {
        url: &url,
        max_size: BODY.len() as u64,
    };
    assert_eq!(
        fetch_latest(&file, &dest).unwrap(),
        (digest(), BODY.len() as u64)
    );
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);

    let (_server, url) = serve([BODY, b"!"].concat());
    let file = Latest {
        url: &url,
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
