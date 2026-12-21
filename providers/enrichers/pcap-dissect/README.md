# areyto-enricher-pcap-dissect

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_enricher_pcap_dissect/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

A capture's packets classified: the protocols each frame carries as a path from its link down (`eth/ipv4/tcp/tls`),
the applications its flows speak, the names of the servers they reached, the hosts that talked and how much, each flow
as a part of the capture, and whether credentials crossed in the clear. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Protocols as paths** in the `protocol` vocabulary of `areyto-vocabulary-basic`: Ethernet, Linux cooked capture,
  BSD loopback and raw IP; VLAN and MACsec tags; IPv4, IPv6 and ARP; TCP, UDP, ICMP and IGMP.
- **Applications by content**, not by port alone: DNS and multicast DNS, TLS, HTTP/1 and FTP. A segment that says
  nothing of its own (an HTTP body) takes its flow's application.
- **Server names** from a TLS ClientHello's server name, an HTTP `Host` and a DNS question; DNS answers name the hosts
  they resolve to.
- **Flows as parts**, each selected by a key the capture's own reader applies (`tcp 10.0.0.2:49152 93.184.215.14:443`),
  with the service name the system's services file gives the server's port.
- **Hosts and who talked to whom**: a `host` entity per address, a `talked_to` relation from client to server weighted
  by the bytes between them.
- **Credentials in the clear** (HTTP Basic, FTP `PASS`) make the capture `secret`.
- **A bad frame costs one layer**: a frame cut short is classified as far as it parses and counted in a notice; a
  capture that breaks partway keeps what was read before.

## Installation

areyto loads the `plugin/` library beside this crate. To use the enricher in Rust:

```toml
[dependencies]
areyto-enricher-pcap-dissect = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_enricher_pcap_dissect::inspect;

// What one payload says: here, an HTTP request carrying Basic credentials.
let seen = inspect("tcp", (49152, 80), b"GET / HTTP/1.1\r\nHost: example.org\r\nAuthorization: Basic dTpw\r\n\r\n")
    .expect("HTTP");
assert_eq!(seen.app, "http");
assert_eq!(seen.server_names, ["example.org"]);
assert_eq!(seen.credentials, Some("http_basic"));
```

The enricher itself runs in areyto on each capture as it is ingested; `tests/dissect.rs` runs it over a capture made
in the test.

## API overview

| item | what |
| --- | --- |
| `Dissect` | the enricher `pcap-dissect` (a Guatiao provider) |
| `facet` | the facets it fills: `protocol`, `application`, `service`, `server_name`, `credentials` |
| `ProtocolRow`, `FlowRow`, `declarations` | its own tables: frames and bytes per protocol path, and per flow |
| `inspect`, `Seen` | what one TCP or UDP payload says: its application, server names, DNS answers, credentials |
| `ID`, `MAX_FLOWS` | the enricher's id; the most flows and hosts followed in one capture |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-enricher-pcap-dissect
```

The test capture is built in the test from etherparse frames, simple-dns messages and a ClientHello written byte by
byte.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
