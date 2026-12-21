//! Events: a file added and a rescan send `item.added` on the WebSocket.

mod support;

use core::time::Duration;
use std::net::TcpStream;

use support::Lab;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

#[test]
fn a_file_added_and_a_rescan_send_item_added() {
    let lab = Lab::with("events", &[("one.pcap", &support::capture(true))]);
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let mut request = url.into_client_request().expect("a request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", lab.admin).parse().expect("a header"),
    );
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a timeout");
    let (mut socket, _) = tungstenite::client(request, stream).expect("a WebSocket");
    lab.media.file("two.pcap", &support::capture(false));
    lab.scan();
    let mut added = Vec::new();
    while added.is_empty() {
        if let Message::Text(text) = socket.read().expect("an event") {
            let event: serde_json::Value = serde_json::from_str(&text).expect("JSON");
            if event["type"] == "item.added" {
                added.push(event["item"].as_str().expect("an id").to_string());
            }
        }
    }
    assert_eq!(
        areyto_server::api::item_id(&added[0]).expect("a ref"),
        "lab:lab:two.pcap",
        "{added:?}"
    );
}

#[test]
fn the_event_stream_needs_a_key() {
    let lab = Lab::empty("events-key");
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    let refused = tungstenite::client(url, stream);
    assert!(refused.is_err());
}

#[test]
fn an_event_reaches_the_socket_as_its_model_in_json_with_its_seq() {
    use areyto_server::node::{Audience, Happening};
    let lab = Lab::empty("events-model");
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let mut request = url.into_client_request().expect("a request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", lab.admin).parse().expect("a header"),
    );
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a timeout");
    let (mut socket, _) = tungstenite::client(request, stream).expect("a WebSocket");
    let sent = Happening::PlayProgress {
        session: "s1".to_string(),
        item: "r1".to_string(),
        done: 3,
        of: 10,
    };
    // The socket is open once the upgrade answered; an event sent now is heard.
    lab.node.send(Audience::Everyone, &sent);
    let text = loop {
        if let Message::Text(text) = socket.read().expect("an event") {
            break text.to_string();
        }
    };
    let event: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        event,
        serde_json::json!({
            "type": "play.progress", "session": "s1", "item": "r1", "done": 3, "of": 10, "seq": 1
        }),
        "{text}"
    );
}

#[test]
fn a_socket_closes_once_the_key_that_opened_it_is_removed() {
    let lab = Lab::empty("events-ended");
    let people = &lab.node.access;
    people.grant("group:readers", &["list"]).expect("a grant");
    let key = people.add_key("ana", &["readers"]).expect("a key");
    let url = format!("ws://{}/api/v1/events", lab.server.addr());
    let mut request = url.into_client_request().expect("a request");
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {key}").parse().expect("a header"),
    );
    let stream = TcpStream::connect(lab.server.addr()).expect("a connection");
    stream
        .set_read_timeout(Some(areyto_server::api::PING * 2))
        .expect("a timeout");
    let (mut socket, _) = tungstenite::client(request, stream).expect("a WebSocket");
    assert!(people.remove_key("ana").expect("removed"));
    // The key is judged again at the first ping, so nothing comes before the end.
    let ended = socket.read().expect_err("no message, and no more to come");
    assert!(
        !matches!(&ended, tungstenite::Error::Io(e) if matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )),
        "closed, not silent: {ended}"
    );
}
