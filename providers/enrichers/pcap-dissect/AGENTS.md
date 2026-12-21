# `areyto-enricher-pcap-dissect` — API header

Header-file-style reference for the `areyto-enricher-pcap-dissect` crate: every public item with its signature,
contract and gotchas, so the crate can be used without reading its source. It ships inside the package and is
self-contained. Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `areyto-content-pcap`,
`areyto-vocabulary-basic`, `etherparse` 0.21, `tls-parser` 0.12, `httparse` 1.10 and `simple-dns` 0.13. No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_enricher_pcap_dissect::Dissect)`.

## Items

```rust
pub const ID: &str = "pcap-dissect";
pub const MAX_FLOWS: usize = 100_000;
pub mod facet { PROTOCOL = "protocol", APPLICATION = "application", SERVICE = "service",
                SERVER_NAME = "server_name", CREDENTIALS = "credentials" }

#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_enricher_pcap_dissect`, kind Enricher
pub struct Dissect;

pub fn inspect(transport: &str, ports: (u16, u16), payload: &[u8]) -> Option<Seen>;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub app: &'static str,                 // "dns", "mdns", "tls", "http", "ftp"
    pub server_names: Vec<String>,         // TLS server name, HTTP host (no port), DNS question names
    pub answers: Vec<(String, IpAddr)>,    // DNS A and AAAA answers
    pub credentials: Option<&'static str>, // "http_basic", "ftp_pass"
}

pub const PROTOCOL_RECORD: &str = "protocol";
pub const FLOW_RECORD: &str = "flow";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct ProtocolRow { pub path: String, pub frames: u64, pub bytes: u64 }
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct FlowRow { pub flow: String, pub client: String, pub packets: u64, pub bytes: u64 }
pub fn declarations() -> Result<Vec<RecordDecl>, ProviderError>;   // `protocol` keyed by `path`, `flow` by `flow`; version 1
```

## `Dissect` as an `Enricher`

- `describe`: applies to content type `pcap`, item kind `capture`; input `bytes`, compute `cpu`, when `ingest`, sends no
  content, no model. Produces five multi facets, each applying to `capture` and `flow`: `protocol` (term, vocabulary
  `protocol`, hierarchical), `application` (term), `service` (term, vocabulary `iana.services`), `server_name` (text),
  `credentials` (term, `sensitive`). `records`: `declarations()`: the `protocol` table, one row a path the capture
  carries, keyed by the path (also its `protocol` value); the `flow` table, one row a flow followed, keyed by its
  key (also its part's key).
- `enrich`: reads the capture once through `areyto_content_pcap::walk::frames`. Answers:
  - facets on the capture: every protocol path seen, each application, service, server name and credentials kind;
  - `parts`: one per TCP or UDP flow, kind `flow`, key and selector `{flow, <FlowKey text>}`, title
    `<client> → <server> <application>`, facets its own paths, application, service and server names;
  - `entities`: a `host` per IP address, id and label the address, properties `packets`, `bytes` and `names` (from DNS
    answers, when any);
  - `relations`: `talked_to` from client to server per pair of hosts, `weight` the bytes, facets `bytes`, `packets`,
    `applications`;
  - `sensitivity`: `secret`, reason `credentials`, when credentials were seen;
  - `own`: a `protocol` row per path, its `frames` and their `bytes` on the wire (every frame read counted under
    one path); a `flow` row per part, its key, `client` (the end that opened it: `<address>:<port>`), `packets` and
    `bytes`;
  - notices: a warning `frames` counting frames cut short or malformed; `flows` counting frames of flows past
    `MAX_FLOWS`; `capture` when the capture breaks partway.
  Every value's source is `enricher:pcap-dissect`.
- A path starts at the link (`eth`, `sll`, `null`, `wlan`; raw IP starts at `ipv4`/`ipv6`), adds `vlan`/`macsec` per tag,
  the network, the transport and the application. 802.11 frames are counted under `wlan` and not sliced.
- The server of a flow is where its first SYN went; without one, the end with a port under 1024 facing one above;
  else the first frame's destination.
- The service is the name the system's services file gives the server's `port/transport` (`areyto-vocabulary-basic`'s `iana.services`).
- `progress` is reported every 4096 frames as the fraction of the capture's bytes read (0 when its size is unknown),
  and 1 at the end. A `false` answer stops the walk: `enrich` answers `gone`. An error from `progress` is answered.
- Errors: no frame read and not a capture or malformed → `bad_value`; a block over `walk::BUFFER` → `refused`; a
  failed read → `internal`. Once a frame was read, a later fault is a `capture` notice instead.

## Gotchas

- Applications are told from one payload at a time; nothing is reassembled. A ClientHello split across segments, or
  HTTP headers past the first segment, are missed. DNS over TCP is read after its two-byte length, in one segment.
- FTP is only looked for on port 21; DNS on ports 53 and 5353.
- Past `MAX_FLOWS` flows or hosts, frames are still classified but new flows and hosts are not followed.
