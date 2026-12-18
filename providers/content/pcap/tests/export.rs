//! A flow of a capture exported through the core: the slice the type cuts, written into a source.

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::facets::Selector;
use areyto_api::testing::mocks::MemorySource;
use areyto_api::{Source as _, names};
use areyto_content_pcap::{Pcap, walk};
use areyto_core::library::Library;
use areyto_core::registry::Providers;
use areyto_core::{SqliteStore, Store, parts, play};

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

/// A legacy pcap of five frames in two flows, one a second.
fn capture() -> (Vec<u8>, Vec<Vec<u8>>) {
    let frames = [
        ethernet(CLIENT, SERVER, 49152, 80, b"GET /"),
        ethernet(SERVER, CLIENT, 80, 49152, b"200 OK"),
        ethernet(CLIENT, OTHER, 49153, 443, b"hello"),
        ethernet(CLIENT, SERVER, 49152, 80, b"GET /b"),
        ethernet(OTHER, CLIENT, 443, 49153, b"world"),
    ];
    let mut out = Vec::new();
    out.extend_from_slice(&0xA1B2_C3D4_u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&65535u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for (second, data) in (0_u32..).zip(&frames) {
        let length = u32::try_from(data.len()).expect("a short frame");
        for word in [1_700_000_000 + second, 0, length, length] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(data);
    }
    (out, frames.to_vec())
}

#[test]
fn a_flow_exported_into_a_source_is_a_capture_of_exactly_that_flow() {
    let (bytes, frames) = capture();
    let lab = MemorySource::with_files([("lab.pcap", bytes.as_slice())]);
    let out = MemorySource::default();
    let mut providers = Providers::default();
    providers.add_source("lab", Arc::new(lab)).expect("the lab");
    providers
        .add_source("out", Arc::new(out.clone()))
        .expect("the out source");
    providers
        .add_content_type(Arc::new(Pcap), 0)
        .expect("the type");
    let mut store = SqliteStore::in_memory(areyto_core::Settings::default()).expect("a store");
    areyto_core::scan::scan(&mut store, &providers, &Library::new("captures", &["lab"]))
        .expect("a scan");
    let capture = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|id| id.ends_with("lab.pcap"))
        .expect("the capture");
    let flow = parts::create(
        &mut store,
        &providers,
        "person:ana",
        &capture,
        "To the server",
        Selector {
            kind: names::selector::FLOW.to_string(),
            value: "tcp 10.0.0.2:49152 93.184.215.14:80".to_string(),
        },
    )
    .expect("a flow part");
    play::export(
        &mut store,
        &providers,
        &flow,
        "person:ana",
        &[names::right::EXPORT.to_string()],
        "out",
        "to-server.pcap",
    )
    .expect("exported");
    let mut written = Vec::new();
    let mut stream = out.open("to-server.pcap", 0).expect("written");
    written.extend(areyto_core::access::read_up_to(&mut *stream, 1 << 20).expect("read"));
    let mut kept = Vec::new();
    let walked = walk::frames(written.as_slice(), |f| {
        kept.push(f.data.to_vec());
        true
    })
    .expect("a valid capture");
    assert_eq!(walked.format, "pcap");
    assert_eq!(
        kept,
        [frames[0].clone(), frames[1].clone(), frames[3].clone()]
    );
    assert_eq!(store.audit(Some(&flow.id)).expect("the audit").len(), 1);
}
