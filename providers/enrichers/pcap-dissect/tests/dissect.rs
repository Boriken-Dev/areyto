//! The dissector over a capture made here: DNS, a TLS ClientHello, HTTP with Basic credentials,
//! and a frame cut short.

extern crate alloc;

use alloc::sync::Arc;
use core::net::Ipv4Addr;
use std::io::Cursor;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, List, Map};
use areyto_api::kinds::enricher::{Enrichment, FrameList, FrameSpec, Job};
use areyto_api::testing::mocks::{MemoryInput, MemorySource};
use areyto_api::testing::suites;
use areyto_api::{ByteStream, ContentType, EnrichInput, Enricher};
use areyto_content_pcap::Pcap;
use areyto_content_pcap::flow::{self, FlowKey};
use areyto_core::jobs::Scheduler;
use areyto_core::library::Library;
use areyto_core::profile::ComputeProfile;
use areyto_core::registry::Providers;
use areyto_core::{SqliteStore, Store};
use areyto_enricher_pcap_dissect::{
    Dissect, FLOW_RECORD, FlowRow, PROTOCOL_RECORD, ProtocolRow, inspect,
};
use etherparse::PacketBuilder;
use simple_dns::rdata::{A, RData};
use simple_dns::{CLASS, Name, Packet, Question, ResourceRecord, TYPE};

const CLIENT: [u8; 4] = [10, 0, 0, 2];
const RESOLVER: [u8; 4] = [10, 0, 0, 1];
const SERVER: [u8; 4] = [93, 184, 215, 14];
const MAC_A: [u8; 6] = [2, 0, 0, 0, 0, 1];
const MAC_B: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn udp(src: ([u8; 4], u16), dst: ([u8; 4], u16), payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    PacketBuilder::ethernet2(MAC_A, MAC_B)
        .ipv4(src.0, dst.0, 64)
        .udp(src.1, dst.1)
        .write(&mut out, payload)
        .expect("a UDP frame");
    out
}

fn tcp(src: ([u8; 4], u16), dst: ([u8; 4], u16), syn: bool, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let builder = PacketBuilder::ethernet2(MAC_A, MAC_B)
        .ipv4(src.0, dst.0, 64)
        .tcp(src.1, dst.1, 1000, 65535);
    let builder = if syn {
        builder.syn()
    } else {
        builder.psh().ack(1)
    };
    builder.write(&mut out, payload).expect("a TCP frame");
    out
}

fn dns(reply: bool) -> Vec<u8> {
    let mut packet = if reply {
        Packet::new_reply(0x1234)
    } else {
        Packet::new_query(0x1234)
    };
    packet.questions.push(Question::new(
        Name::new_unchecked("example.org"),
        TYPE::A.into(),
        CLASS::IN.into(),
        false,
    ));
    if reply {
        packet.answers.push(ResourceRecord::new(
            Name::new_unchecked("example.org"),
            CLASS::IN,
            300,
            RData::A(A {
                address: u32::from(Ipv4Addr::from(SERVER)),
            }),
        ));
    }
    packet.build_bytes_vec().expect("a DNS message")
}

/// A TLS 1.2 record holding a ClientHello with one extension: the server name.
fn client_hello(name: &str) -> Vec<u8> {
    let host = name.as_bytes();
    let be16 = |n: usize| (n as u16).to_be_bytes();
    let mut sni = be16(3 + host.len()).to_vec();
    sni.push(0);
    sni.extend(be16(host.len()));
    sni.extend(host);
    let mut ext = vec![0, 0];
    ext.extend(be16(sni.len()));
    ext.extend(sni);
    let mut body = vec![3, 3];
    body.extend([7u8; 32]);
    body.push(0);
    body.extend([0, 2, 0x13, 0x01, 1, 0]);
    body.extend(be16(ext.len()));
    body.extend(ext);
    let mut handshake = vec![1];
    handshake.extend(&(body.len() as u32).to_be_bytes()[1..]);
    handshake.extend(body);
    let mut record = vec![0x16, 3, 1];
    record.extend(be16(handshake.len()));
    record.extend(handshake);
    record
}

/// A legacy pcap of Ethernet frames, each `(bytes, captured)`: a frame captured short keeps
/// its length on the wire.
fn pcap(frames: &[(Vec<u8>, usize)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(0xa1b2_c3d4_u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend([0u8; 8]);
    out.extend(65535u32.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    for (i, (frame, captured)) in frames.iter().enumerate() {
        out.extend((1_700_000_000u32 + i as u32).to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend((*captured as u32).to_le_bytes());
        out.extend((frame.len() as u32).to_le_bytes());
        out.extend(&frame[..*captured]);
    }
    out
}

const HTTP_REQUEST: &[u8] =
    b"GET / HTTP/1.1\r\nHost: example.org:80\r\nAuthorization: Basic dXNlcjpwYXNz\r\nUser-Agent: t\r\n\r\n";

fn capture() -> Vec<u8> {
    let whole = |f: Vec<u8>| {
        let n = f.len();
        (f, n)
    };
    let cut = tcp((CLIENT, 49154), (SERVER, 22), false, b"SSH-2.0-test\r\n");
    pcap(&[
        whole(udp((CLIENT, 53000), (RESOLVER, 53), &dns(false))),
        whole(udp((RESOLVER, 53), (CLIENT, 53000), &dns(true))),
        whole(tcp((CLIENT, 49152), (SERVER, 443), true, b"")),
        whole(tcp(
            (CLIENT, 49152),
            (SERVER, 443),
            false,
            &client_hello("example.org"),
        )),
        whole(tcp((CLIENT, 49153), (SERVER, 80), false, HTTP_REQUEST)),
        whole(tcp(
            (SERVER, 80),
            (CLIENT, 49153),
            false,
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n",
        )),
        // The body, in a segment of its own: HTTP by its flow, not by its content.
        whole(tcp((SERVER, 80), (CLIENT, 49153), false, b"hello")),
        // Ethernet, IPv4, and ten bytes of a twenty-byte TCP header.
        (cut, 14 + 20 + 10),
    ])
}

fn run(bytes: &[u8]) -> Enrichment {
    let source = MemorySource::with_files([("c.pcap", bytes)]);
    Dissect
        .enrich(Job::default(), &mut source.enrich_input("c.pcap"))
        .expect("an enrichment")
}

fn values(found: &Enrichment, facet: &str) -> Vec<String> {
    found
        .facets
        .iter()
        .filter(|f| f.facet == facet)
        .filter_map(|f| String::from_value(&f.value).ok())
        .collect()
}

#[test]
fn passes_the_enricher_suite() {
    let source = MemorySource::with_files([("c.pcap", capture().as_slice())]);
    suites::enricher(&Dissect, &mut source.enrich_input("c.pcap")).assert_ok();
}

#[test]
fn classifies_protocols_as_paths_and_names_the_server() {
    let found = run(&capture());
    let protocols = values(&found, "protocol");
    for path in [
        "eth/ipv4/udp/dns",
        "eth/ipv4/tcp/tls",
        "eth/ipv4/tcp/http",
        "eth/ipv4/tcp",
    ] {
        assert!(
            protocols.iter().any(|p| p == path),
            "{path} in {protocols:?}"
        );
    }
    assert_eq!(values(&found, "application"), ["dns", "http", "tls"]);
    assert_eq!(
        values(&found, "server_name"),
        ["example.org"],
        "SNI, HTTP Host and DNS agree"
    );
    assert_eq!(values(&found, "service"), ["domain", "http", "https"]);
}

#[test]
fn each_flow_selects_exactly_its_frames() {
    let bytes = capture();
    let found = run(&bytes);
    assert_eq!(
        found.parts.len(),
        3,
        "{:?}",
        found.parts.iter().map(|p| &p.key).collect::<Vec<_>>()
    );
    let mut selected = Vec::new();
    for part in &found.parts {
        assert_eq!(
            (part.item_kind.as_str(), part.selector.kind.as_str()),
            ("flow", "flow")
        );
        let key: FlowKey = part.selector.value.parse().expect("a flow key");
        assert_eq!(part.key, key.to_string());
        selected.push(flow::select(Cursor::new(&bytes), &key).expect("a selection"));
    }
    selected.sort();
    assert_eq!(selected, [vec![0, 1], vec![2, 3], vec![4, 5, 6]]);
    let web = found
        .parts
        .iter()
        .find(|p| p.key.ends_with(":80"))
        .expect("the HTTP flow");
    let protocols: Vec<_> = web
        .facets
        .iter()
        .filter(|f| f.facet == "protocol")
        .filter_map(|f| String::from_value(&f.value).ok())
        .collect();
    assert_eq!(
        protocols,
        ["eth/ipv4/tcp/http"],
        "every segment of the flow is HTTP"
    );
    let dns: Vec<&str> = found
        .parts
        .iter()
        .filter(|p| {
            p.facets.iter().any(|f| {
                f.facet == "application"
                    && String::from_value(&f.value).ok().as_deref() == Some("dns")
            })
        })
        .map(|p| p.key.as_str())
        .collect();
    assert_eq!(dns.len(), 1, "only the DNS flow is DNS: {dns:?}");
    assert!(dns[0].starts_with("udp "), "{dns:?}");
    for part in &found.parts {
        let checked = areyto_content_pcap::Pcap
            .check_selector("capture".to_string(), part.selector.clone())
            .ok();
        assert_eq!(
            checked.as_ref(),
            Some(&part.selector),
            "the capture type takes it as written"
        );
    }
}

#[test]
fn hosts_talk_to_each_other_by_the_bytes_they_sent() {
    let found = run(&capture());
    let hosts: Vec<_> = found
        .entities
        .iter()
        .map(|e| (e.id.as_str(), e.kind.as_str()))
        .collect();
    assert_eq!(
        hosts,
        [
            ("10.0.0.1", "host"),
            ("10.0.0.2", "host"),
            ("93.184.215.14", "host")
        ]
    );
    let server = found
        .entities
        .iter()
        .find(|e| e.id == "93.184.215.14")
        .unwrap();
    let names = server
        .properties
        .get("names")
        .and_then(|v| Vec::<String>::from_value(v).ok());
    assert_eq!(
        names,
        Some(vec!["example.org".to_string()]),
        "named by the DNS answer"
    );
    let talks: Vec<_> = found
        .relations
        .iter()
        .map(|r| (r.from.as_str(), r.to.as_str(), r.kind.as_str()))
        .collect();
    assert_eq!(
        talks,
        [
            ("10.0.0.2", "10.0.0.1", "talked_to"),
            ("10.0.0.2", "93.184.215.14", "talked_to")
        ]
    );
    let web = &found.relations[1];
    let bytes = web
        .facets
        .get("bytes")
        .and_then(|v| u64::from_value(v).ok())
        .unwrap();
    assert_eq!(web.weight, Some(bytes as f64));
    assert!(bytes > 200, "four frames' worth: {bytes}");
    let apps = web
        .facets
        .get("applications")
        .and_then(|v| List::from_value(v).ok())
        .map(|l| l.len());
    assert_eq!(apps, Some(2));
}

#[test]
fn credentials_in_the_clear_make_the_capture_secret() {
    let found = run(&capture());
    let sensitivity = found.sensitivity.as_ref().expect("a sensitivity");
    assert_eq!(
        (sensitivity.level.as_str(), sensitivity.reasons.as_slice()),
        ("secret", &["credentials".to_string()][..])
    );
    assert_eq!(values(&found, "credentials"), ["http_basic"]);
    let ftp = inspect("tcp", (50000, 21), b"PASS hunter2\r\n").expect("FTP");
    assert_eq!((ftp.app, ftp.credentials), ("ftp", Some("ftp_pass")));
    let clean = pcap(&[{
        let f = udp((CLIENT, 53000), (RESOLVER, 53), &dns(false));
        let n = f.len();
        (f, n)
    }]);
    assert!(run(&clean).sensitivity.is_none());
}

#[test]
fn a_frame_cut_short_costs_one_layer_and_is_counted() {
    let found = run(&capture());
    assert!(
        values(&found, "protocol").contains(&"eth/ipv4".to_string()),
        "the cut frame stops at IP"
    );
    let notice = found
        .notices
        .iter()
        .find(|n| n.subject.as_deref() == Some("frames"))
        .expect("a notice");
    assert!(notice.text.starts_with("1 of 8 frames"), "{}", notice.text);
}

#[test]
fn a_flow_first_seen_by_its_reply_still_points_at_its_server() {
    let reply = udp((RESOLVER, 53), (CLIENT, 53000), &dns(true));
    let n = reply.len();
    let found = run(&pcap(&[(reply, n)]));
    let talks: Vec<_> = found
        .relations
        .iter()
        .map(|r| (r.from.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(
        talks,
        [("10.0.0.2", "10.0.0.1")],
        "the well-known port is the server's"
    );
}

/// The mock input, with its progress reports kept and a cancel after `cancel_at` of them.
struct Watched {
    inner: MemoryInput,
    reports: Vec<f64>,
    cancel_at: usize,
}

impl EnrichInput for Watched {
    fn record(&mut self) -> Result<Map, ProviderError> {
        self.inner.record()
    }
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.inner.open(offset)
    }
    fn convert(
        &mut self,
        format: &str,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.inner.convert(format, options)
    }
    fn frames(&mut self, spec: FrameSpec) -> Result<FrameList, ProviderError> {
        self.inner.frames(spec)
    }
    fn frame(&mut self, index: u32, dst: &mut [u8]) -> Result<i64, ProviderError> {
        self.inner.frame(index, dst)
    }
    fn progress(&mut self, done: f64) -> Result<bool, ProviderError> {
        self.reports.push(done);
        Ok(self.reports.len() < self.cancel_at)
    }
}

/// Ten thousand DNS queries: enough frames for progress to be reported on the way.
fn long_capture() -> Vec<u8> {
    let query = udp((CLIENT, 53000), (RESOLVER, 53), &dns(false));
    let n = query.len();
    pcap(&vec![(query, n); 10_000])
}

#[test]
fn reports_progress_by_bytes_read_and_stops_when_cancelled() {
    let bytes = long_capture();
    let source = MemorySource::with_files([("c.pcap", bytes.as_slice())]);
    let mut input = Watched {
        inner: source.enrich_input("c.pcap"),
        reports: Vec::new(),
        cancel_at: usize::MAX,
    };
    Dissect
        .enrich(Job::default(), &mut input)
        .expect("an enrichment");
    assert_eq!(input.reports.last(), Some(&1.0));
    let along = &input.reports[..input.reports.len() - 1];
    assert_eq!(along.len(), 2, "every 4096 frames: {along:?}");
    assert!(
        along.windows(2).all(|w| w[0] < w[1]) && along[0] > 0.0 && along[1] < 1.0,
        "{along:?}"
    );

    let mut input = Watched {
        inner: source.enrich_input("c.pcap"),
        reports: Vec::new(),
        cancel_at: 1,
    };
    let error = Dissect.enrich(Job::default(), &mut input).unwrap_err();
    assert_eq!(error.status, areyto_api::guatiao::Status::GUATIAO_ERR_GONE);
    assert_eq!(input.reports.len(), 1, "no report after the cancel");
}

#[test]
fn what_is_not_a_capture_is_said_so() {
    let source = MemorySource::with_files([("x.pcap", &b"not a capture at all"[..])]);
    let error = Dissect
        .enrich(Job::default(), &mut source.enrich_input("x.pcap"))
        .unwrap_err();
    assert_eq!(
        error.status,
        areyto_api::guatiao::Status::GUATIAO_ERR_BAD_VALUE
    );
}

/// The rows of `record` among `own`.
fn rows_of<T: FromValue>(own: &[areyto_api::models::OwnRows], record: &str) -> Vec<T> {
    own.iter()
        .find(|o| o.record == record)
        .unwrap_or_else(|| panic!("rows of {record}"))
        .read::<T>()
        .expect("rows of the type")
}

#[test]
fn the_enricher_declares_a_table_of_paths_and_one_of_flows() {
    let info = Dissect.describe().unwrap();
    let tables: Vec<(&str, Vec<String>, u32)> = info
        .records
        .iter()
        .map(|r| (r.name.as_str(), r.key.clone(), r.version))
        .collect();
    assert_eq!(
        tables,
        [
            (PROTOCOL_RECORD, vec!["path".to_string()], 1),
            (FLOW_RECORD, vec!["flow".to_string()], 1),
        ]
    );
}

#[test]
fn each_path_counts_its_frames_and_bytes_and_each_flow_its_own() {
    let bytes = capture();
    let found = run(&bytes);
    let paths: Vec<ProtocolRow> = rows_of(&found.own, PROTOCOL_RECORD);
    let named: Vec<&str> = paths.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(
        named,
        values(&found, "protocol"),
        "a row for each protocol value"
    );
    assert_eq!(
        paths.iter().map(|p| p.frames).sum::<u64>(),
        8,
        "every frame under one path"
    );
    let wire: u64 = paths.iter().map(|p| p.bytes).sum();
    let http = paths
        .iter()
        .find(|p| p.path == "eth/ipv4/tcp/http")
        .expect("the HTTP path");
    assert_eq!(http.frames, 3, "the request, the response and its body");
    assert!(wire > http.bytes);
    let flows: Vec<FlowRow> = rows_of(&found.own, FLOW_RECORD);
    let keys: Vec<&str> = flows.iter().map(|f| f.flow.as_str()).collect();
    let parts: Vec<&str> = found.parts.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, parts, "a row for each flow's part");
    let tls = flows
        .iter()
        .find(|f| f.flow.contains(":443"))
        .expect("the TLS flow");
    assert_eq!(
        (tls.client.as_str(), tls.packets),
        ("10.0.0.2:49152", 2),
        "opened by the client's SYN"
    );
}

#[test]
fn a_captures_rows_read_back_from_the_tables_each_value_kept_once() {
    let bytes = capture();
    let source = MemorySource::with_files([("lab/c.pcap", bytes.as_slice())]);
    let mut providers = Providers::default();
    providers
        .add_source("lab", Arc::new(source))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Pcap), 0)
        .expect("the type");
    providers
        .add_enricher(Arc::new(Dissect))
        .expect("the dissector");
    let mut store = SqliteStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    let tables: Vec<(String, Vec<String>)> = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .filter(|t| t.layer == "enricher:pcap-dissect")
        .map(|t| (t.name, t.key))
        .collect();
    assert_eq!(
        tables,
        [
            (
                "areyto:enricher:pcap-dissect/flow".to_string(),
                vec!["flow".to_string()]
            ),
            (
                "areyto:enricher:pcap-dissect/protocol".to_string(),
                vec!["path".to_string()]
            ),
        ]
    );
    let report =
        areyto_core::scan::scan(&mut store, &providers, &Library::new("captures", &["lab"]))
            .expect("a scan");
    let scheduler = Scheduler::new(ComputeProfile::default());
    scheduler
        .queue_new(&mut store, &providers, &report.new)
        .expect("queued");
    scheduler.run(&mut store, &providers, false).expect("ran");
    let item = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("c.pcap"))
        .expect("the capture");
    let record = store
        .record(&item, "enricher:pcap-dissect")
        .expect("a read")
        .expect("the dissector's rows");
    assert!(record.fields.is_empty());
    let found = run(&bytes);
    let mut paths: Vec<ProtocolRow> = rows_of(&record.own, PROTOCOL_RECORD);
    paths.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(paths, rows_of::<ProtocolRow>(&found.own, PROTOCOL_RECORD));
    let mut flows: Vec<FlowRow> = rows_of(&record.own, FLOW_RECORD);
    flows.sort_by(|a, b| a.flow.cmp(&b.flow));
    let mut expected: Vec<FlowRow> = rows_of(&found.own, FLOW_RECORD);
    expected.sort_by(|a, b| a.flow.cmp(&b.flow));
    assert_eq!(flows, expected);
    let protocols: Vec<String> = store
        .values(&item)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "enricher:pcap-dissect" && v.facet == "protocol")
        .filter_map(|v| String::from_value(&v.value).ok())
        .collect();
    let named: Vec<String> = paths.iter().map(|p| p.path.clone()).collect();
    assert_eq!(
        protocols, named,
        "each path one value; its counts only in the table"
    );
}
