//! Compressed answers: a model's answer is gzip when the client takes it, and says `Vary: Accept-Encoding` either
//! way; bytes (a stream, a range, a picture) are never compressed, and an event still reaches its socket at once.

mod support;

use core::time::Duration;
use std::io::Read as _;
use std::net::TcpStream;
use std::time::Instant;

use support::Lab;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .expect("gzip");
    out
}

fn varies_by_encoding(answer: &support::Answer) -> bool {
    answer
        .headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("vary"))
        .any(|(_, v)| v.to_ascii_lowercase().contains("accept-encoding"))
}

fn lab(name: &str) -> Lab {
    Lab::with(
        name,
        &[
            ("one.pcap", &support::capture(true)),
            ("two.pcap", &support::capture(false)),
        ],
    )
}

#[test]
fn a_page_is_gzip_when_the_client_takes_it_and_the_same_model() {
    let lab = lab("gzip-page");
    let plain = lab.get("/api/v1/items");
    assert_eq!(plain.status, 200);
    assert_eq!(plain.header("content-encoding"), None);
    assert!(varies_by_encoding(&plain), "{:?}", plain.headers);
    let key = lab.admin.clone();
    for (accept, media) in [
        ("application/json", "application/json"),
        ("application/yaml", "application/yaml"),
        (
            "application/vnd.guatiao.wire",
            "application/vnd.guatiao.wire",
        ),
    ] {
        let flat = lab.get_as("/api/v1/items", Some(&key), &[("Accept", accept)]);
        let packed = lab.get_as(
            "/api/v1/items",
            Some(&key),
            &[("Accept", accept), ("Accept-Encoding", "gzip")],
        );
        assert_eq!(packed.status, 200);
        assert_eq!(packed.header("content-type"), Some(media));
        assert_eq!(packed.header("content-encoding"), Some("gzip"), "{accept}");
        assert!(varies_by_encoding(&packed), "{:?}", packed.headers);
        assert!(packed.body.len() < flat.body.len(), "{accept}");
        assert_eq!(gunzip(&packed.body), flat.body, "{accept}");
    }
    // A client that takes only another encoding gets it as it is.
    let other = lab.get_as("/api/v1/items", Some(&key), &[("Accept-Encoding", "br")]);
    assert_eq!(other.header("content-encoding"), None);
}

#[test]
fn bytes_are_never_compressed() {
    let lab = lab("gzip-bytes");
    let id = lab.ids("kind:capture").remove(0);
    let issued = lab.post(
        &format!("/api/v1/items/{}/ticket", support::item_ref(&id)),
        &serde_json::json!({}),
    );
    let path = issued.json()["path"].as_str().expect("a path").to_string();
    let gzip = [("Accept-Encoding", "gzip")];
    let whole = lab.get_as(&path, None, &gzip);
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("content-encoding"), None);
    assert_eq!(whole.body, support::capture(true));
    let ranged = lab.get_as(
        &path,
        None,
        &[("Accept-Encoding", "gzip"), ("Range", "bytes=0-99")],
    );
    assert_eq!(ranged.status, 206);
    assert_eq!(ranged.header("content-encoding"), None);
    assert_eq!(ranged.body.len(), 100);
}

#[test]
fn an_event_reaches_a_socket_that_takes_gzip_at_once() {
    use areyto_server::node::{Audience, Happening};
    let lab = Lab::empty("gzip-events");
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let mut request = url.into_client_request().expect("a request");
    let headers = request.headers_mut();
    headers.insert(
        "Authorization",
        format!("Bearer {}", lab.admin).parse().expect("a header"),
    );
    headers.insert("Accept-Encoding", "gzip".parse().expect("a header"));
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a timeout");
    let (mut socket, upgraded) = tungstenite::client(request, stream).expect("a WebSocket");
    assert!(upgraded.headers().get("content-encoding").is_none());
    let sent = Happening::PlayEnded {
        session: "s1".to_string(),
        item: "r1".to_string(),
    };
    let started = Instant::now();
    lab.node.send(Audience::Everyone, &sent);
    let text = loop {
        if let Message::Text(text) = socket.read().expect("an event") {
            break text.to_string();
        }
    };
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "held back {:?}",
        started.elapsed()
    );
    assert!(text.contains("play.ended"), "{text}");
}
