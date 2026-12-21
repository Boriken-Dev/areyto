//! A capture's packets classified: the protocols each frame carries as a path from the link down
//! (`eth/ipv4/tcp/tls`), the applications its flows speak, the hosts that talked and how much,
//! each flow as a part of the capture, and whether credentials crossed in the clear.
//!
//! [`Dissect`] is the enricher. It walks the capture once, frame by frame, through the capture
//! reader of `areyto-content-pcap`, whose flow keys it uses, so each flow it reports is selected
//! again, frame for frame, by that reader. Frames are sliced by etherparse; DNS, TLS, HTTP and FTP
//! are told by their content, and the service of a flow's server port by IANA's registry.

#![forbid(unsafe_code)]

mod apps;

extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::net::{IpAddr, SocketAddr};
use core::sync::atomic::{AtomicU64, Ordering};
use std::io::Read;

use areyto_api::facets::{Entity, FacetDef, FacetValue, Part, Relation, Selector, Sensitivity};
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::enricher::{Applies, EnrichInput, Enricher, EnricherInfo, Enrichment, Job};
use areyto_api::models::{Notice, OwnRows, RecordDecl};
use areyto_api::{ByteStream, Vocabulary, error, names};
use areyto_content_pcap::flow::{self, FlowKey};
use areyto_content_pcap::walk::{self, Stop};
use areyto_kit::Reader;
use areyto_vocabulary_basic::{Basic, IANA_SERVICES, PROTOCOL};
use etherparse::{LaxLinkExtSlice, LaxNetSlice, TransportSlice};

pub use apps::{Seen, inspect};

/// The enricher's id.
pub const ID: &str = "pcap-dissect";

/// The most flows and hosts followed in one capture; past it frames are still classified, and
/// the flows not followed are counted.
pub const MAX_FLOWS: usize = 100_000;

/// The facets it fills.
pub mod facet {
    /// The protocols a frame carries, as a path: `eth/ipv4/tcp/tls`.
    pub const PROTOCOL: &str = "protocol";
    /// An application told by its content: `dns`, `mdns`, `tls`, `http`, `ftp`.
    pub const APPLICATION: &str = "application";
    /// The IANA service of a flow's server port: `https`, `domain`.
    pub const SERVICE: &str = "service";
    /// A server's name: a TLS server name, an HTTP host, a name asked of DNS.
    pub const SERVER_NAME: &str = "server_name";
    /// Credentials seen in the clear: `http_basic`, `ftp_pass`.
    pub const CREDENTIALS: &str = "credentials";
}

/// The name of the enricher's table of protocol paths, one [`ProtocolRow`] per path a capture carries.
pub const PROTOCOL_RECORD: &str = "protocol";

/// The name of the enricher's table of flows, one [`FlowRow`] per flow followed.
pub const FLOW_RECORD: &str = "flow";

/// How much of a capture one protocol path carried: a row keyed by the capture and the path, which is
/// also the capture's `protocol` facet value.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ProtocolRow {
    /// The path, as the `protocol` facet holds it: `eth/ipv4/tcp/tls`.
    pub path: String,
    /// Frames whose path it is.
    pub frames: u64,
    /// Their bytes on the wire.
    pub bytes: u64,
}

/// How much one flow carried and which end opened it: a row keyed by the capture and the flow's key, the
/// key of the flow's part.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct FlowRow {
    /// The flow's key, as its part and selector hold it: `tcp 10.0.0.1:49152 10.0.0.2:443`.
    pub flow: String,
    /// The end that opened it, one of the key's two: `10.0.0.1:49152`.
    pub client: String,
    /// Frames followed in it.
    pub packets: u64,
    /// Their bytes on the wire.
    pub bytes: u64,
}

/// The declarations of the enricher's tables, as its `describe` gives them.
///
/// # Errors
///
/// `bad_value` when a row type cannot be declared, which does not happen for these.
pub fn declarations() -> Result<Vec<RecordDecl>, ProviderError> {
    let declared = |e| error::bad_value(&format!("a table: {e:?}"));
    Ok(vec![
        RecordDecl::of::<ProtocolRow>(PROTOCOL_RECORD)
            .map_err(declared)?
            .title("Protocol paths")
            .key(&["path"]),
        RecordDecl::of::<FlowRow>(FLOW_RECORD)
            .map_err(declared)?
            .title("Flows")
            .key(&["flow"]),
    ])
}

/// One flow, as it was followed.
#[derive(Debug, Clone)]
struct Flow {
    client: SocketAddr,
    server: SocketAddr,
    packets: u64,
    bytes: u64,
    app: Option<&'static str>,
    paths: BTreeSet<String>,
    server_names: BTreeSet<String>,
}

#[derive(Debug, Clone, Default)]
struct Host {
    packets: u64,
    bytes: u64,
    names: BTreeSet<String>,
}

/// What a walk over a capture found.
#[derive(Debug, Default)]
struct Dissection {
    frames: u64,
    /// Each path, with the frames and bytes it carried.
    paths: BTreeMap<String, (u64, u64)>,
    flows: BTreeMap<FlowKey, Flow>,
    hosts: BTreeMap<IpAddr, Host>,
    answers: Vec<(String, IpAddr)>,
    credentials: BTreeSet<&'static str>,
    truncated: u64,
    unfollowed: u64,
}

/// The name a link type's frames start their path with; `None` for raw IP, whose path starts
/// at `ipv4` or `ipv6`.
fn root(link: i32) -> Result<Option<&'static str>, ()> {
    match link {
        1 => Ok(Some("eth")),
        105 | 127 => Ok(Some("wlan")),
        113 => Ok(Some("sll")),
        0 | 108 => Ok(Some("null")),
        101 | 228 | 229 => Ok(None),
        _ => Err(()),
    }
}

impl Dissection {
    /// Counts a frame of `bytes` under `path`.
    fn count(&mut self, path: String, bytes: u64) {
        let seen = self.paths.entry(path).or_default();
        seen.0 += 1;
        seen.1 += bytes;
    }

    fn host(&mut self, address: IpAddr, bytes: u64) {
        if self.hosts.len() >= MAX_FLOWS && !self.hosts.contains_key(&address) {
            return;
        }
        let host = self.hosts.entry(address).or_default();
        host.packets += 1;
        host.bytes += bytes;
    }

    fn frame(&mut self, frame: walk::Frame<'_>) {
        self.frames += 1;
        let bytes = u64::from(frame.original);
        let Ok(root) = root(frame.link) else {
            return;
        };
        let mut path: Vec<&str> = root.into_iter().collect();
        let Some(packet) = flow::slice(frame.link, frame.data) else {
            // Too short for its link header, or a link this does not slice (802.11).
            if !path.is_empty() {
                if frame.link == 1 || frame.link == 113 || frame.link == 0 || frame.link == 108 {
                    self.truncated += 1;
                }
                self.count(path.join("/"), bytes);
            }
            return;
        };
        if packet.stop_err.is_some() {
            self.truncated += 1;
        }
        for ext in &packet.link_exts {
            path.push(match ext {
                LaxLinkExtSlice::Vlan(_) => "vlan",
                LaxLinkExtSlice::Macsec(_) => "macsec",
            });
        }
        match &packet.net {
            Some(LaxNetSlice::Ipv4(_)) => path.push("ipv4"),
            Some(LaxNetSlice::Ipv6(_)) => path.push("ipv6"),
            Some(LaxNetSlice::Arp(_)) => path.push("arp"),
            None => {}
        }
        if let Some((source, destination)) = flow::addresses(&packet) {
            self.host(source, bytes);
            self.host(destination, bytes);
        }
        let (payload, ports, syn) = match &packet.transport {
            Some(TransportSlice::Tcp(tcp)) => {
                path.push("tcp");
                (
                    tcp.payload(),
                    (tcp.source_port(), tcp.destination_port()),
                    Some((tcp.syn(), tcp.ack())),
                )
            }
            Some(TransportSlice::Udp(udp)) => {
                path.push("udp");
                (
                    udp.payload(),
                    (udp.source_port(), udp.destination_port()),
                    None,
                )
            }
            Some(TransportSlice::Icmpv4(_)) => {
                path.push("icmp");
                (&[][..], (0, 0), None)
            }
            Some(TransportSlice::Icmpv6(_)) => {
                path.push("icmpv6");
                (&[][..], (0, 0), None)
            }
            Some(TransportSlice::Igmp(_)) => {
                path.push("igmp");
                (&[][..], (0, 0), None)
            }
            None => (&[][..], (0, 0), None),
        };
        let Some((transport, source, destination)) = flow::endpoints(&packet) else {
            if !path.is_empty() {
                self.count(path.join("/"), bytes);
            }
            return;
        };
        let seen = apps::inspect(transport, ports, payload);
        let key = FlowKey::new(transport, source, destination);
        if !self.flows.contains_key(&key) {
            if self.flows.len() >= MAX_FLOWS {
                self.unfollowed += 1;
            } else {
                let (client, server) = flow::orient(source, destination, syn);
                self.flows.insert(
                    key,
                    Flow {
                        client,
                        server,
                        packets: 0,
                        bytes: 0,
                        app: None,
                        paths: BTreeSet::new(),
                        server_names: BTreeSet::new(),
                    },
                );
            }
        }
        let flow = self.flows.get_mut(&key);
        // A frame's application is what its own payload says, else what its flow has said.
        let app = seen.as_ref().map(|s| s.app).or_else(|| {
            (!payload.is_empty())
                .then(|| flow.as_ref().and_then(|f| f.app))
                .flatten()
        });
        if let Some(app) = app {
            path.push(app);
        }
        let path = path.join("/");
        if let Some(flow) = flow {
            flow.packets += 1;
            flow.bytes += bytes;
            if syn == Some((true, false)) {
                flow.client = source;
                flow.server = destination;
            }
            if let Some(seen) = &seen {
                flow.app = flow.app.or(Some(seen.app));
                flow.server_names.extend(seen.server_names.iter().cloned());
            }
            flow.paths.insert(path.clone());
        }
        if let Some(seen) = seen {
            self.answers.extend(seen.answers);
            self.credentials.extend(seen.credentials);
        }
        self.count(path, bytes);
    }
}

/// Counts the bytes read, for progress; the count is shared with the walk's visitor.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn stop_error(stop: &Stop) -> ProviderError {
    match stop {
        Stop::NotCapture => error::bad_value("not a capture"),
        Stop::TooLarge => error::refused(&format!("a block larger than {} bytes", walk::BUFFER)),
        Stop::Malformed(what) => error::bad_value(&format!("malformed: {what}")),
        Stop::Read => error::internal("the capture could not be read"),
    }
}

fn text_value(facet: &str, value: &str, source: &str) -> FacetValue {
    FacetValue {
        facet: facet.to_string(),
        value: Value::from(value),
        source: source.to_string(),
        ..FacetValue::default()
    }
}

fn list<'a>(values: impl IntoIterator<Item = &'a str>) -> List {
    let mut out = List::new();
    for v in values {
        out.push(v);
    }
    out
}

fn def(
    id: &str,
    title: &str,
    value: &str,
    vocabulary: Option<&str>,
    hierarchical: bool,
    sensitive: bool,
) -> FacetDef {
    FacetDef {
        id: id.to_string(),
        title: title.to_string(),
        value: value.to_string(),
        multi: true,
        vocabulary: vocabulary.map(String::from),
        hierarchical,
        applies_to: vec![
            areyto_content_pcap::kind::CAPTURE.to_string(),
            areyto_content_pcap::kind::FLOW.to_string(),
        ],
        sensitive,
        ..FacetDef::default()
    }
}

/// The IANA service of a port, through the vocabulary.
fn service(port: u16, transport: &str) -> Option<String> {
    Basic::default()
        .lookup(IANA_SERVICES, &format!("{port}/{transport}"))
        .ok()?
        .into_iter()
        .next()
        .map(|t| t.id)
}

/// The capture dissector, as an enricher.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Enricher, crate = ::areyto_api::guatiao, id = "areyto_enricher_pcap_dissect", name = "Packet dissector")]
pub struct Dissect;

impl Enricher for Dissect {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            records: declarations()?,
            id: ID.to_string(),
            title: "Packet dissector".to_string(),
            applies_to: vec![Applies {
                content_types: vec![areyto_content_pcap::ID.to_string()],
                item_kinds: vec![areyto_content_pcap::kind::CAPTURE.to_string()],
                ..Applies::default()
            }],
            produces: vec![
                def(
                    facet::PROTOCOL,
                    "Protocol",
                    names::value::TERM,
                    Some(PROTOCOL),
                    true,
                    false,
                ),
                def(
                    facet::APPLICATION,
                    "Application",
                    names::value::TERM,
                    None,
                    false,
                    false,
                ),
                def(
                    facet::SERVICE,
                    "Service",
                    names::value::TERM,
                    Some(IANA_SERVICES),
                    false,
                    false,
                ),
                def(
                    facet::SERVER_NAME,
                    "Server name",
                    names::value::TEXT,
                    None,
                    false,
                    false,
                ),
                def(
                    facet::CREDENTIALS,
                    "Credentials seen",
                    names::value::TERM,
                    None,
                    false,
                    true,
                ),
            ],
            requires: Vec::new(),
            input: names::input::BYTES.to_string(),
            compute: vec![names::compute::CPU.to_string()],
            sends_content: false,
            model: None,
            when: names::when::INGEST.to_string(),
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = job;
        let mut stream = input.open(0)?;
        let total = ByteStream::size(&mut *stream)
            .ok()
            .filter(|s| *s > 0)
            .map(|s| s as f64);
        let read = Arc::new(AtomicU64::new(0));
        let reader = Counted {
            inner: Reader::new(&mut *stream),
            read: Arc::clone(&read),
        };
        let mut found = Dissection::default();
        let mut cancelled = false;
        let mut failed = None;
        let walked = walk::frames(reader, |frame| {
            found.frame(frame);
            if found.frames % 4096 == 0 {
                let done =
                    total.map_or(0.0, |t| (read.load(Ordering::Relaxed) as f64 / t).min(1.0));
                match input.progress(done) {
                    Ok(true) => {}
                    Ok(false) => cancelled = true,
                    Err(e) => failed = Some(e),
                }
            }
            !cancelled && failed.is_none()
        });
        if cancelled {
            return Err(error::gone("the job was cancelled"));
        }
        if let Some(e) = failed {
            return Err(e);
        }
        let mut notices = Vec::new();
        if let Err(stop) = walked {
            // What was read before the capture went bad still stands.
            if found.frames == 0 {
                return Err(stop_error(&stop));
            }
            notices.push(Notice::warning(
                "capture",
                format!(
                    "the capture ends after {} frames: {}",
                    found.frames,
                    stop_error(&stop).message()
                ),
            ));
        }
        let _ = input.progress(1.0);
        enrichment(found, notices)
    }
}

fn enrichment(
    mut found: Dissection,
    mut notices: Vec<Notice>,
) -> Result<Enrichment, ProviderError> {
    let source = names::source::of(names::source::ENRICHER, ID);
    if found.truncated > 0 {
        notices.push(Notice::warning(
            "frames",
            format!(
                "{} of {} frames were cut short or malformed; each is classified as far as it parses",
                found.truncated, found.frames
            ),
        ));
    }
    if found.unfollowed > 0 {
        notices.push(Notice::warning(
            "flows",
            format!(
                "{} frames of flows past the first {MAX_FLOWS} were not followed",
                found.unfollowed
            ),
        ));
    }
    for (name, address) in core::mem::take(&mut found.answers) {
        if let Some(host) = found.hosts.get_mut(&address) {
            host.names.insert(name);
        }
    }
    let mut applications = BTreeSet::new();
    let mut services = BTreeSet::new();
    let mut server_names = BTreeSet::new();
    let mut talks: BTreeMap<(IpAddr, IpAddr), (u64, u64, BTreeSet<&'static str>)> = BTreeMap::new();
    let mut parts = Vec::new();
    let mut flows = Vec::new();
    for (key, flow) in &found.flows {
        flows.push(FlowRow {
            flow: key.to_string(),
            client: flow.client.to_string(),
            packets: flow.packets,
            bytes: flow.bytes,
        });
        let service = service(flow.server.port(), key.transport);
        applications.extend(flow.app);
        services.extend(service.clone());
        server_names.extend(flow.server_names.iter().cloned());
        let talk = talks
            .entry((flow.client.ip(), flow.server.ip()))
            .or_default();
        talk.0 += flow.bytes;
        talk.1 += flow.packets;
        talk.2.extend(flow.app);
        let mut facets: Vec<FacetValue> = flow
            .paths
            .iter()
            .map(|p| text_value(facet::PROTOCOL, p, &source))
            .collect();
        facets.extend(flow.app.map(|a| text_value(facet::APPLICATION, a, &source)));
        facets.extend(
            service
                .as_deref()
                .map(|s| text_value(facet::SERVICE, s, &source)),
        );
        facets.extend(
            flow.server_names
                .iter()
                .map(|n| text_value(facet::SERVER_NAME, n, &source)),
        );
        let what = flow
            .app
            .or(service.as_deref().map(|_| key.transport))
            .unwrap_or(key.transport);
        parts.push(Part {
            key: key.to_string(),
            title: format!("{} → {} {what}", flow.client, flow.server),
            item_kind: areyto_content_pcap::kind::FLOW.to_string(),
            selector: Selector {
                kind: names::selector::FLOW.to_string(),
                value: key.to_string(),
            },
            facets,
            ..Part::default()
        });
    }
    let mut facets: Vec<FacetValue> = found
        .paths
        .keys()
        .map(|p| text_value(facet::PROTOCOL, p, &source))
        .collect();
    let protocols: Vec<ProtocolRow> = found
        .paths
        .iter()
        .map(|(path, (frames, bytes))| ProtocolRow {
            path: path.clone(),
            frames: *frames,
            bytes: *bytes,
        })
        .collect();
    let rows = |e| error::bad_value(&format!("a row: {e:?}"));
    let own = vec![
        OwnRows::of(PROTOCOL_RECORD, &protocols).map_err(rows)?,
        OwnRows::of(FLOW_RECORD, &flows).map_err(rows)?,
    ];
    facets.extend(
        applications
            .iter()
            .map(|a| text_value(facet::APPLICATION, a, &source)),
    );
    facets.extend(
        services
            .iter()
            .map(|s| text_value(facet::SERVICE, s, &source)),
    );
    facets.extend(
        server_names
            .iter()
            .map(|n| text_value(facet::SERVER_NAME, n, &source)),
    );
    facets.extend(
        found
            .credentials
            .iter()
            .map(|c| text_value(facet::CREDENTIALS, c, &source)),
    );
    let entities = found
        .hosts
        .iter()
        .map(|(address, host)| {
            let mut properties = Map::new();
            properties.set("packets", host.packets);
            properties.set("bytes", host.bytes);
            if !host.names.is_empty() {
                properties.set("names", list(host.names.iter().map(String::as_str)));
            }
            Entity {
                id: address.to_string(),
                kind: names::entity::HOST.to_string(),
                label: address.to_string(),
                properties,
                merged_from: Vec::new(),
            }
        })
        .collect();
    let relations = talks
        .into_iter()
        .map(|((client, server), (bytes, packets, apps))| {
            let mut facts = Map::new();
            facts.set("bytes", bytes);
            facts.set("packets", packets);
            facts.set("applications", list(apps.iter().copied()));
            Relation {
                from: client.to_string(),
                to: server.to_string(),
                kind: names::relation::TALKED_TO.to_string(),
                weight: Some(bytes as f64),
                facets: facts,
                anchor: None,
            }
        })
        .collect();
    Ok(Enrichment {
        facets,
        entities,
        relations,
        parts,
        sensitivity: (!found.credentials.is_empty()).then(|| Sensitivity {
            level: names::sensitivity::SECRET.to_string(),
            reasons: vec!["credentials".to_string()],
            source: source.clone(),
        }),
        notices,
        own,
        ..Enrichment::default()
    })
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
