//! Streams: ranges answer 206 with exactly those bytes; a ticket is needed, for that item and
//! before it expires; a part streams as its slice.

extern crate alloc;

mod support;

use alloc::sync::Arc;

use support::Lab;

fn ticket(lab: &Lab, id: &str) -> serde_json::Value {
    let answer = lab.post(
        &format!("/api/v1/items/{}/ticket", support::item_ref(id)),
        &serde_json::json!({}),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

fn path_of(lab: &Lab, url: &str) -> String {
    url.strip_prefix(&lab.server.url())
        .expect("the node's own URL")
        .to_string()
}

#[test]
fn a_range_answers_206_with_those_ten_bytes() {
    let bytes = support::capture(true);
    let lab = Lab::with("range", &[("one.pcap", &bytes)]);
    let id = lab.ids("kind:capture").remove(0);
    let issued = ticket(&lab, &id);
    let path = path_of(&lab, issued["url"].as_str().expect("a URL"));
    let ranged = lab.get_as(&path, None, &[("Range", "bytes=10-19")]);
    assert_eq!(ranged.status, 206, "{}", ranged.text());
    assert_eq!(ranged.body, bytes[10..20]);
    let total = bytes.len();
    assert_eq!(
        ranged.header("content-range"),
        Some(format!("bytes 10-19/{total}").as_str())
    );
    let whole = lab.get_as(&path, None, &[]);
    assert_eq!(whole.status, 200);
    assert_eq!(whole.body, bytes);
    assert_eq!(whole.header("accept-ranges"), Some("bytes"));
    let clamped = lab.get_as(&path, None, &[("Range", "bytes=10-99999999")]);
    assert_eq!(clamped.status, 206);
    assert_eq!(clamped.body, bytes[10..]);
    assert_eq!(
        clamped.header("content-range"),
        Some(format!("bytes 10-{}/{total}", total - 1).as_str())
    );
    let reversed = lab.get_as(&path, None, &[("Range", "bytes=19-10")]);
    assert_eq!(reversed.status, 416, "{}", reversed.text());
    let tail = lab.get_as(&path, None, &[("Range", "bytes=-4")]);
    assert_eq!(tail.body, bytes[total - 4..]);
    let past = lab.get_as(&path, None, &[("Range", &format!("bytes={total}-"))]);
    assert_eq!(past.status, 416);
}

#[test]
fn no_ticket_an_expired_one_or_one_for_another_item_answers_401() {
    let lab = Lab::with(
        "tickets",
        &[
            ("a.pcap", &support::capture(true)),
            ("b.pcap", &support::capture(false)),
        ],
    );
    let ids = lab.ids("kind:capture");
    assert_eq!(ids.len(), 2);
    let stream = |id: &str| format!("/api/v1/items/{}/stream", support::item_ref(id));
    assert_eq!(lab.get_as(&stream(&ids[0]), None, &[]).status, 401);
    let for_b = ticket(&lab, &ids[1]);
    let other = format!(
        "{}?ticket={}",
        stream(&ids[0]),
        for_b["ticket"].as_str().expect("a ticket")
    );
    assert_eq!(lab.get_as(&other, None, &[]).status, 401);
    // A ticket lasts its item's running time twice over and an hour more: a day on, it has ended.
    let short = ticket(&lab, &ids[0]);
    let later = lab.node.now() + 86_400;
    lab.node.set_clock(Arc::new(move || later));
    let expired = path_of(&lab, short["url"].as_str().expect("a URL"));
    assert_eq!(lab.get_as(&expired, None, &[]).status, 401);
    let forged = format!("{}?ticket={}", stream(&ids[0]), "0".repeat(64));
    assert_eq!(lab.get_as(&forged, None, &[]).status, 401);
    // A key with `play` needs no ticket.
    assert_eq!(lab.get(&stream(&ids[0])).status, 200);
}

#[test]
fn a_flow_part_streams_as_a_capture_of_only_its_frames() {
    let lab = Lab::with("part", &[("one.pcap", &support::capture(true))]);
    let dns = lab.ids("application:dns part:exists").remove(0);
    let answer = lab.get(&format!("/api/v1/items/{}/stream", support::item_ref(&dns)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let mut frames: Vec<Vec<u8>> = Vec::new();
    areyto_kit::capture::frames(std::io::Cursor::new(answer.body.clone()), |frame| {
        frames.push(frame.data.to_vec());
        true
    })
    .expect("a capture");
    assert_eq!(frames.len(), 1, "the DNS query alone");
    assert!(
        frames[0].windows(4).any(|w| w == support::RESOLVER),
        "the frame to the resolver"
    );
}
