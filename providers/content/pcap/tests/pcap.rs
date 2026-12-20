//! The pcap content type against its contract suite and hex vectors.

extern crate alloc;

use alloc::sync::Arc;
use core::net::SocketAddr;
use core::sync::atomic::{AtomicU64, Ordering};

use areyto_api::guatiao::Timestamp;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::content_type::{Probe, Probed};
use areyto_api::testing::mocks::MockStream;
use areyto_api::testing::suites;
use areyto_api::{ByteStream, ContentType, error, names, shape};
use areyto_content_pcap::flow::{self, FlowKey, NotAKey};
use areyto_content_pcap::{CaptureFile, FILE_RECORD, Pcap, facet, kind, walk};
use areyto_core::library::Library;
use areyto_core::registry::Providers;
use areyto_core::{SqliteStore, Store};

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

/// The probe's one row of the file table; the probe states no facet or fact of its own.
fn file_row(probed: &Probed) -> CaptureFile {
    assert!(
        probed.facets.is_empty() && probed.facts.is_empty(),
        "the capture's facets are the file row's"
    );
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, FILE_RECORD);
    let rows = probed.own[0].read::<CaptureFile>().expect("a file row");
    assert_eq!(rows.len(), 1);
    rows[0].clone()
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
        file_row(&probed),
        CaptureFile {
            format: "pcap".to_string(),
            link_type: vec!["ethernet".to_string()],
            packets: Some(3),
            interfaces: Some(1),
        }
    );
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
    let file = file_row(&probed);
    assert_eq!(
        (file.format.as_str(), file.packets, file.interfaces),
        ("pcapng", Some(2), Some(2))
    );
    assert_eq!(file.link_type, ["ethernet", "linux_sll"]);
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

#[test]
fn frames_are_shown_in_file_order_with_their_interface_and_link() {
    let bytes = vector("two-interfaces.hex");
    let mut seen = Vec::new();
    let walked = walk::frames(bytes.as_slice(), |frame| {
        seen.push((
            frame.index,
            frame.interface,
            frame.link,
            frame.at,
            frame.data.len(),
            frame.original,
        ));
        true
    })
    .unwrap();
    assert_eq!(walked.packets, 2);
    assert_eq!(
        seen,
        [
            (0, 0, 1, Some((1_800_000_000, 0)), 14, 14),
            (1, 1, 113, Some((1_800_000_002, 250_000_000)), 20, 20)
        ]
    );
    let first = walk::frames(bytes.as_slice(), |_| false).unwrap();
    assert_eq!(first.packets, 1, "the walk ends where the visitor says");
}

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
    use areyto_content_pcap::flow::orient;
    let end = |s: &str| s.parse::<core::net::SocketAddr>().unwrap();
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

#[test]
fn the_content_type_declares_the_file_table() {
    let info = Pcap.describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [FILE_RECORD]);
    let decl = &info.records[0];
    assert!(decl.key.is_empty(), "one row a capture");
    assert_eq!(decl.version, 1);
    let schema = decl.schema.to_string();
    for facet in [facet::LINK_TYPE, facet::PACKETS, facet::INTERFACES] {
        assert!(
            schema.contains(&format!("\"{facet}\"")),
            "{facet} in {schema}"
        );
    }
}

#[test]
fn a_scanned_capture_s_row_reads_back_from_its_table_each_value_kept_once() {
    let bytes = vector("two-interfaces.hex");
    let source = areyto_api::testing::mocks::MemorySource::with_files([(
        "caps/two.pcapng",
        bytes.as_slice(),
    )]);
    let mut providers = Providers::default();
    providers
        .add_source("lab", Arc::new(source))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Pcap), 0)
        .expect("the type");
    let mut store = SqliteStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    areyto_core::scan::scan(&mut store, &providers, &Library::new("captures", &["lab"]))
        .expect("a scan");
    let item = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("two.pcapng"))
        .expect("the capture");
    let table = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .find(|t| t.name == "areyto:type:pcap/file")
        .expect("the file table");
    assert_eq!((table.layer.as_str(), table.key.len()), ("type:pcap", 0));
    let record = store
        .record(&item, "type:pcap")
        .expect("a read")
        .expect("the type's record");
    assert!(
        record.fields.is_empty(),
        "nothing of the probe's is a field of the layer"
    );
    let rows = record
        .own
        .iter()
        .find(|o| o.record == FILE_RECORD)
        .expect("the file rows")
        .read::<CaptureFile>()
        .expect("file rows");
    assert_eq!(
        rows,
        [CaptureFile {
            format: "pcapng".to_string(),
            link_type: vec!["ethernet".to_string(), "linux_sll".to_string()],
            packets: Some(2),
            interfaces: Some(2),
        }]
    );
    let mut values: Vec<(String, String)> = store
        .values(&item)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "type:pcap")
        .map(|v| (v.facet, v.value.to_string().replace('"', "")))
        .collect();
    values.sort();
    assert_eq!(
        values,
        [
            ("interfaces", "2"),
            ("link_type", "ethernet"),
            ("link_type", "linux_sll"),
            ("packets", "2"),
        ]
        .map(|(f, v)| (f.to_string(), v.to_string())),
        "each facet value once, the packet count no fact beside it"
    );
}
