//! The pcap content type against its contract suite and hex vectors.

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Timestamp, Value};
use areyto_api::kinds::content_type::Probe;
use areyto_api::testing::mocks::MockStream;
use areyto_api::testing::suites;
use areyto_api::{ByteStream, ContentType, error, names, shape};
use areyto_content_pcap::{Pcap, facet, kind};

/// A vector's bytes: hex pairs, with `#` starting a comment.
fn vector(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let digits: String = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .flat_map(str::split_whitespace)
        .collect();
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).expect("hex"))
        .collect()
}

fn probe(key: &str, head: Option<Vec<u8>>) -> Probe {
    Probe {
        name: key.rsplit('/').next().unwrap_or(key).to_string(),
        key: key.to_string(),
        head: head.map(Into::into),
        ..Probe::default()
    }
}

fn at(seconds: i64, nanos: u32) -> Timestamp {
    Timestamp::from_unix(seconds, nanos).expect("a time")
}

fn facet_values(probed: &areyto_api::kinds::content_type::Probed, facet: &str) -> Vec<Value> {
    probed
        .facets
        .iter()
        .filter(|f| f.facet == facet)
        .map(|f| f.value.clone())
        .collect()
}

#[test]
fn passes_the_content_type_suite() {
    let probes = [
        probe("caps/ethernet.pcap", Some(vector("ethernet-3.hex"))),
        probe("caps/two.pcapng", Some(vector("two-interfaces.hex"))),
        probe("notes.pcap", Some(b"not a capture".to_vec())),
    ];
    suites::content_type(&Pcap, &probes).assert_ok();
}

#[test]
fn recognises_a_capture_by_its_magic_and_not_by_its_name() {
    let capture = Pcap
        .recognise(probe("a.pcap", Some(vector("ethernet-3.hex"))))
        .unwrap();
    assert_eq!(capture.item_kind, kind::CAPTURE);
    assert!(capture.confidence >= 90, "{}", capture.confidence);
    let ng = Pcap
        .recognise(probe("a.cap", Some(vector("two-interfaces.hex"))))
        .unwrap();
    assert_eq!(ng.item_kind, kind::CAPTURE);
    assert_eq!(
        Pcap.recognise(probe("a.pcap", Some(b"text".to_vec())))
            .unwrap()
            .confidence,
        0
    );
    assert_eq!(Pcap.recognise(probe("a.pcap", None)).unwrap().confidence, 0);
}

#[test]
fn groups_ring_buffer_files_into_a_session_in_order() {
    let head = Some(vector("two-interfaces.hex"));
    let second = Pcap
        .recognise(probe("ring/edge_00002_20261218101500.pcapng", head.clone()))
        .unwrap();
    let group = second.group.expect("a session");
    assert_eq!(group.kind, kind::CAPTURE_SESSION);
    assert_eq!(group.key, "ring/edge");
    assert_eq!(second.positions[0].axis, names::axis::PART);
    assert_eq!(second.positions[0].index, "2");
    let lone = Pcap.recognise(probe("ring/edge.pcapng", head)).unwrap();
    assert!(lone.group.is_none());
}

#[test]
fn probes_a_three_frame_ethernet_capture() {
    let mut stream = MockStream::new(vector("ethernet-3.hex"));
    let probed = Pcap.probe(&mut stream).unwrap();
    let shape = probed.shape.clone().expect("a shape");
    assert_eq!(shape.temporality, shape::temporality::RECORDED);
    assert_eq!(shape.structure, shape::structure::STREAM);
    let stream_shape = shape.stream.expect("stream detail");
    assert_eq!(stream_shape.clock, shape::clock::WALL);
    assert_eq!(stream_shape.tracks.len(), 1);
    assert_eq!(stream_shape.tracks[0].kind, shape::track::PACKETS);
    assert_eq!(stream_shape.tracks[0].format.as_deref(), Some("ethernet"));
    assert_eq!(stream_shape.start_wall, Some(at(1_800_000_000, 0)));
    assert_eq!(stream_shape.duration_ms, Some(3000));
    assert_eq!(
        facet_values(&probed, facet::LINK_TYPE),
        [Value::from("ethernet")]
    );
    assert_eq!(facet_values(&probed, facet::PACKETS), [Value::from(3u64)]);
    assert_eq!(probed.times.len(), 1);
    let time = &probed.times[0];
    assert_eq!(time.reason, names::time_reason::CAPTURED);
    assert_eq!(time.start, at(1_800_000_000, 0));
    assert_eq!(time.end, Some(at(1_800_000_003, 0)));
}

#[test]
fn a_pcapng_with_two_link_types_has_two_packet_tracks() {
    let mut stream = MockStream::new(vector("two-interfaces.hex"));
    let probed = Pcap.probe(&mut stream).unwrap();
    let tracks = probed
        .shape
        .clone()
        .and_then(|s| s.stream)
        .expect("stream detail")
        .tracks;
    let formats: Vec<_> = tracks
        .iter()
        .map(|t| (t.kind.as_str(), t.format.as_deref()))
        .collect();
    assert_eq!(
        formats,
        [
            ("packets", Some("ethernet")),
            ("packets", Some("linux_sll"))
        ]
    );
    assert_eq!(facet_values(&probed, facet::PACKETS), [Value::from(2u64)]);
    assert_eq!(
        facet_values(&probed, facet::INTERFACES),
        [Value::from(2u64)]
    );
    assert_eq!(probed.times[0].end, Some(at(1_800_000_002, 250_000_000)));
}

/// The vector's bytes, then zeros to `size`, counting what was read.
struct Endless {
    head: Vec<u8>,
    at: u64,
    size: u64,
    read: Arc<AtomicU64>,
}

impl ByteStream for Endless {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let left = self.size.saturating_sub(self.at);
        let n = (dst.len() as u64).min(left) as usize;
        for (i, b) in dst[..n].iter_mut().enumerate() {
            let offset = self.at + i as u64;
            *b = usize::try_from(offset)
                .ok()
                .and_then(|o| self.head.get(o))
                .copied()
                .unwrap_or(0);
        }
        self.at += n as u64;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n as i64)
    }
    fn size(&mut self) -> Result<i64, ProviderError> {
        Ok(self.size as i64)
    }
}

#[test]
fn a_record_claiming_a_gibibyte_is_refused_after_reading_under_a_mebibyte() {
    let read = Arc::new(AtomicU64::new(0));
    let mut stream = Endless {
        head: vector("oversized.hex"),
        at: 0,
        size: 2 << 30,
        read: read.clone(),
    };
    let refused = Pcap.probe(&mut stream).unwrap_err();
    assert!(!error::is_unsupported(&refused));
    assert!(refused.to_string().contains("larger than"), "{refused}");
    let bytes = read.load(Ordering::Relaxed);
    assert!(bytes < 1 << 20, "read {bytes} bytes");
}

#[test]
fn probing_what_is_not_a_capture_is_a_bad_value() {
    let mut stream = MockStream::new(b"plain text, not a capture".to_vec());
    let e = Pcap.probe(&mut stream).unwrap_err();
    assert!(e.to_string().contains("not a pcap"), "{e}");
}
