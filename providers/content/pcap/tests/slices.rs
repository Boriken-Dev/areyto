//! Slices of a capture: a capture declares time, flow and filter slices, checks and normalises
//! them, refuses others, and cuts the frames each keeps into a pcapng of its own.

use areyto_api::facets::Selector;
use areyto_api::guatiao::Status;
use areyto_api::testing::mocks::MockStream;
use areyto_api::{ByteStream, ContentType, names};
use areyto_content_pcap::slice::{Filter, Slice};
use areyto_content_pcap::{Pcap, kind, walk};

const SERVER: [u8; 4] = [93, 184, 215, 14];
const OTHER: [u8; 4] = [192, 0, 2, 7];
const CLIENT: [u8; 4] = [10, 0, 0, 2];

fn ethernet(src: [u8; 4], dst: [u8; 4], sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    etherparse::PacketBuilder::ethernet2([2; 6], [4; 6])
        .ipv4(src, dst, 64)
        .tcp(sport, dport, 1, 1024)
        .write(&mut out, payload)
        .expect("a frame");
    out
}

/// A legacy pcap of Ethernet frames, each at a whole second.
fn pcap(frames: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xA1B2_C3D4_u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&65535u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for (second, data) in frames {
        let length = u32::try_from(data.len()).expect("a short frame");
        out.extend_from_slice(&(1_700_000_000 + second).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// Five frames over four seconds: two to the server, one back, two to another host.
fn capture() -> (Vec<u8>, Vec<Vec<u8>>) {
    let frames = vec![
        (0, ethernet(CLIENT, SERVER, 49152, 80, b"GET /")),
        (1, ethernet(SERVER, CLIENT, 80, 49152, b"200 OK")),
        (2, ethernet(CLIENT, OTHER, 49153, 443, b"hello")),
        (3, ethernet(CLIENT, SERVER, 49152, 80, b"GET /b")),
        (4, ethernet(OTHER, CLIENT, 443, 49153, b"world")),
    ];
    let datas = frames.iter().map(|(_, d)| d.clone()).collect();
    (pcap(&frames), datas)
}

fn selector(kind: &str, value: &str) -> Selector {
    Selector {
        kind: kind.to_string(),
        value: value.to_string(),
    }
}

fn check(value: Selector) -> Result<Selector, areyto_api::guatiao::library::ProviderError> {
    Pcap.check_selector(kind::CAPTURE.to_string(), value)
}

/// The frames of the slice `value` cuts, with the slice's link types; the slice is in the
/// capture's own format, `format`.
fn cut_as(bytes: &[u8], value: Selector, format: &str) -> (Vec<Vec<u8>>, Vec<i32>) {
    let input = MockStream::new(bytes.to_vec()).into_object();
    let mut out = Pcap
        .select(kind::CAPTURE.to_string(), input, value)
        .expect("a slice");
    let mut sliced = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = usize::try_from(out.read(&mut chunk).expect("read")).expect("a length");
        if n == 0 {
            break;
        }
        sliced.extend_from_slice(&chunk[..n]);
    }
    let mut frames = Vec::new();
    let found = walk::frames(sliced.as_slice(), |f| {
        frames.push(f.data.to_vec());
        true
    })
    .expect("the slice is a capture");
    assert_eq!(found.format, format);
    (frames, found.interfaces.iter().map(|i| i.link).collect())
}

fn cut(bytes: &[u8], value: Selector) -> (Vec<Vec<u8>>, Vec<i32>) {
    cut_as(bytes, value, "pcap")
}

/// The capture as a pcapng: one interface, Ethernet, microsecond times.
fn pcapng(frames: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let block = |out: &mut Vec<u8>, kind: u32, body: &[u8]| {
        let length = u32::try_from(12 + body.len()).expect("a short block");
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(&length.to_le_bytes());
    };
    let mut out = Vec::new();
    let mut header = 0x1A2B_3C4D_u32.to_le_bytes().to_vec();
    header.extend_from_slice(&[1, 0, 0, 0]);
    header.extend_from_slice(&(-1i64).to_le_bytes());
    block(&mut out, 0x0A0D_0D0A, &header);
    block(&mut out, 1, &[1, 0, 0, 0, 0, 0, 0, 0]);
    for (second, data) in frames {
        let micros = u64::from(1_700_000_000 + second) * 1_000_000;
        let mut body = 0u32.to_le_bytes().to_vec();
        body.extend_from_slice(&u32::try_from(micros >> 32).expect("high").to_le_bytes());
        body.extend_from_slice(
            &u32::try_from(micros & 0xFFFF_FFFF)
                .expect("low")
                .to_le_bytes(),
        );
        let length = u32::try_from(data.len()).expect("a short frame");
        body.extend_from_slice(&length.to_le_bytes());
        body.extend_from_slice(&length.to_le_bytes());
        body.extend_from_slice(data);
        body.resize(body.len().next_multiple_of(4), 0);
        block(&mut out, 6, &body);
    }
    out
}

#[test]
fn a_pcapng_s_slice_is_a_pcapng_keeping_its_times() {
    let frames: Vec<(u32, Vec<u8>)> = (0..3)
        .map(|i| {
            (
                i,
                ethernet(
                    CLIENT,
                    SERVER,
                    49152,
                    80,
                    &[b'a' + u8::try_from(i).expect("small")],
                ),
            )
        })
        .collect();
    let bytes = pcapng(&frames);
    let (sliced, links) = cut_as(&bytes, Selector::time(1000, None), "pcapng");
    assert_eq!(sliced, [frames[1].1.clone(), frames[2].1.clone()]);
    assert_eq!(links, [1]);
}

#[test]
fn a_capture_declares_time_flow_and_filter() {
    let info = Pcap.describe().expect("described");
    let capture = info
        .item_kinds
        .iter()
        .find(|k| k.id == kind::CAPTURE)
        .expect("the capture kind");
    let kinds: Vec<&str> = capture.selectors.iter().map(|d| d.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            names::selector::TIME,
            names::selector::FLOW,
            names::selector::FILTER
        ]
    );
}

#[test]
fn a_filter_is_checked_and_written_plainly() {
    assert_eq!(
        check(selector("filter", "  dst   host 93.184.215.14 ")).ok(),
        Some(selector("filter", "dst host 93.184.215.14"))
    );
    let typo = check(selector("filter", "dst hots 1.2.3.4")).expect_err("a typo");
    assert_eq!(typo.status, Status::GUATIAO_ERR_BAD_VALUE);
    assert!(typo.to_string().contains("\"hots\""), "{typo}");
    for bad in ["", "(udp", "port 99999", "inbound"] {
        let refused = check(selector("filter", bad)).expect_err(bad);
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE, "{bad}");
    }
}

#[test]
fn a_flow_and_a_time_are_checked_and_written_plainly() {
    assert_eq!(
        check(selector("flow", "tcp 10.0.0.2:443 10.0.0.1:49152")).ok(),
        Some(selector("flow", "tcp 10.0.0.1:49152 10.0.0.2:443"))
    );
    assert!(check(selector("flow", "tcp 10.0.0.1")).is_err());
    assert_eq!(
        check(selector("time", "01000-2000")).ok(),
        Some(Selector::time(1000, Some(2000)))
    );
    assert!(check(selector("time", "2000-1000")).is_err());
}

#[test]
fn a_kind_the_capture_does_not_declare_is_refused() {
    let region = check(selector("region", "0,0,0.5,0.5")).expect_err("not a capture's");
    assert_eq!(region.status, Status::GUATIAO_ERR_BAD_VALUE);
    assert!(region.to_string().contains("'region'"), "{region}");
    let flow = Pcap
        .check_selector(kind::FLOW.to_string(), Selector::time(0, None))
        .expect_err("a flow is not cut");
    assert_eq!(flow.status, Status::GUATIAO_ERR_BAD_VALUE);
}

#[test]
fn a_filter_slice_keeps_exactly_the_frames_to_its_host() {
    let (bytes, frames) = capture();
    let (sliced, links) = cut(&bytes, selector("filter", "dst host 93.184.215.14"));
    assert_eq!(sliced, [frames[0].clone(), frames[3].clone()]);
    assert_eq!(links, [1], "one interface, the input's link type");
    let (both, _) = cut(&bytes, selector("filter", "host 93.184.215.14"));
    assert_eq!(
        both,
        [frames[0].clone(), frames[1].clone(), frames[3].clone()]
    );
    let (none, links) = cut(&bytes, selector("filter", "udp"));
    assert!(none.is_empty());
    assert_eq!(
        links,
        [1],
        "a legacy capture's header names its link type, frames or none"
    );
}

#[test]
fn a_flow_slice_keeps_both_directions_of_its_flow() {
    let (bytes, frames) = capture();
    let (sliced, _) = cut(
        &bytes,
        selector("flow", "tcp 10.0.0.2:49152 93.184.215.14:80"),
    );
    assert_eq!(
        sliced,
        [frames[0].clone(), frames[1].clone(), frames[3].clone()]
    );
}

#[test]
fn a_time_slice_counts_from_the_first_frame() {
    let (bytes, frames) = capture();
    let (sliced, _) = cut(&bytes, Selector::time(1000, Some(3000)));
    assert_eq!(sliced, [frames[1].clone(), frames[2].clone()]);
    let (rest, _) = cut(&bytes, Selector::time(3000, None));
    assert_eq!(rest, [frames[3].clone(), frames[4].clone()]);
}

#[test]
fn a_filter_reads_each_link_type_it_knows() {
    let frame = ethernet(CLIENT, SERVER, 49152, 80, b"x");
    let ip = frame[14..].to_vec();
    let mut filter = Filter::parse("dst host 93.184.215.14").expect("a filter");
    assert!(filter.matches(1, &frame));
    assert!(filter.matches(101, &ip));
    assert!(filter.matches(0, &[&2u32.to_le_bytes()[..], &ip].concat()));
    assert!(filter.matches(113, &[&[0u8; 14][..], &[0x08, 0x00], &ip].concat()));
    assert!(!filter.matches(105, &frame), "802.11 is not read");
    let mut other = Filter::parse("dst host 192.0.2.7").expect("a filter");
    assert!(!other.matches(1, &frame));
    assert!(matches!(
        Slice::parse(&Selector::time(0, None)),
        Ok(Slice::Time(_))
    ));
}
