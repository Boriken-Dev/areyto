//! Flows: one key for a conversation whatever its link and direction, and which end opened it.
#![cfg(feature = "capture")]

use core::net::SocketAddr;

use areyto_kit::capture::flow::{self, FlowKey, NotAKey, orient};

/// One TCP segment from 10.0.0.2:49152 to 10.0.0.1:80, as IPv4 alone.
fn segment(reply: bool) -> Vec<u8> {
    let (src, dst, sport, dport) = if reply {
        ([10, 0, 0, 1], [10, 0, 0, 2], 80, 49152)
    } else {
        ([10, 0, 0, 2], [10, 0, 0, 1], 49152, 80)
    };
    let mut out = Vec::new();
    etherparse::PacketBuilder::ipv4(src, dst, 64)
        .tcp(sport, dport, 1, 1024)
        .write(&mut out, b"GET")
        .unwrap();
    out
}

#[test]
fn a_flow_has_one_key_on_every_link_and_in_both_directions() {
    let ip = segment(false);
    let ethernet = [&[0xff; 12][..], &[0x08, 0x00], &ip].concat();
    let cooked = [&[0u8; 14][..], &[0x08, 0x00], &ip].concat();
    let null = [&2u32.to_le_bytes()[..], &ip].concat();
    let expected: FlowKey = "tcp 10.0.0.1:80 10.0.0.2:49152".parse().unwrap();
    for (link, data) in [
        (1, &ethernet),
        (113, &cooked),
        (0, &null),
        (101, &ip),
        (228, &ip),
    ] {
        assert_eq!(flow::key(link, data), Some(expected), "link {link}");
    }
    assert_eq!(
        flow::key(
            1,
            &[&[0xff; 12][..], &[0x08, 0x00], &segment(true)].concat()
        ),
        Some(expected)
    );
    assert_eq!(flow::key(105, &ethernet), None, "802.11 is not sliced");
    assert_eq!(
        flow::key(1, &ethernet[..10]),
        None,
        "too short for its link header"
    );
    assert_eq!(
        flow::key(0, &[&99u32.to_le_bytes()[..], &ip].concat()),
        None,
        "not an IP family"
    );
}

#[test]
fn a_flow_key_is_written_lower_endpoint_first_and_read_back() {
    let a: SocketAddr = "[2001:db8::2]:443".parse().unwrap();
    let b: SocketAddr = "[2001:db8::1]:50000".parse().unwrap();
    let key = FlowKey::new("udp", a, b);
    assert_eq!(key, FlowKey::new("udp", b, a));
    assert_eq!(key.to_string(), "udp [2001:db8::1]:50000 [2001:db8::2]:443");
    assert_eq!(key.to_string().parse::<FlowKey>(), Ok(key));
    assert_eq!(
        "udp [2001:db8::2]:443 [2001:db8::1]:50000".parse::<FlowKey>(),
        Ok(key)
    );
    for bad in [
        "",
        "sctp 10.0.0.1:1 10.0.0.2:2",
        "tcp 10.0.0.1 10.0.0.2:2",
        "tcp 10.0.0.1:1 10.0.0.2:2 x",
    ] {
        assert_eq!(bad.parse::<FlowKey>(), Err(NotAKey), "{bad:?}");
    }
}

#[test]
fn a_flow_s_client_is_the_end_that_opened_it() {
    let end = |s: &str| s.parse::<SocketAddr>().unwrap();
    let (high, low) = (end("10.0.0.2:49152"), end("8.8.8.8:53"));
    assert_eq!(orient(high, low, Some((true, false))), (high, low), "SYN");
    assert_eq!(
        orient(low, high, Some((true, true))),
        (high, low),
        "SYN-ACK"
    );
    assert_eq!(
        orient(low, high, None),
        (high, low),
        "a reply from a well-known port"
    );
    assert_eq!(
        orient(high, low, Some((false, true))),
        (high, low),
        "mid-flow, toward the well-known port"
    );
    let (a, b) = (end("10.0.0.2:5000"), end("10.0.0.3:6000"));
    assert_eq!(
        orient(b, a, None),
        (b, a),
        "no clue: the first frame's source"
    );
}
