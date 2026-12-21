# areyto-content-pcap

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_pcap/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Packet captures as areyto items: pcap and pcapng files recognised by their magic bytes, ring-buffer files grouped into
a capture session, and each capture probed for its link types, interfaces, packet count and the time from its first
packet to its last. A capture is a recorded stream on the wall clock, one `packets` track per interface. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Recognised by content**: the magic of pcap (either byte order, micro- or nanosecond) or pcapng; a file named
  `.pcap` that is not a capture is not claimed.
- **Ring buffers**: `<name>_<5 digits>_<14 digits>.pcapng` files are parts of one capture session, in order.
- **A probe that cannot be made to allocate**: blocks are read through a 256 KiB buffer, and a block larger than it is
  refused before more is read.
- **Flows**: a frame's TCP or UDP conversation as a key both directions share
  (`tcp 10.0.0.1:80 10.0.0.2:49152`), and the frames a key selects; the dissector names its flow parts by these keys.
- **Slices as parts**: a capture is cut by time, by flow, or by a `tcpdump` capture filter (`dst host 93.184.215.14`),
  compiled to BPF and run in memory without libpcap; the slice is written in the capture's own format, pcap or
  pcapng.
- **No dissection**: protocols, applications and hosts come from an enricher, not from this type.

## Installation

areyto loads the `plugin/` library beside this crate. To use the type in Rust:

```toml
[dependencies]
areyto-content-pcap = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::ContentType;
use areyto_api::kinds::content_type::Probe;
use areyto_content_pcap::{Pcap, kind};

// The first bytes of a little-endian pcap file.
let head = vec![0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0];
let probe = Probe { name: "edge.pcap".into(), key: "edge.pcap".into(), head: Some(head.into()), ..Probe::default() };
let recognition = Pcap.recognise(probe)?;
assert_eq!(recognition.item_kind, kind::CAPTURE);
# Ok::<(), areyto_api::guatiao::library::ProviderError>(())
```

## API overview

| item | what |
| --- | --- |
| `Pcap` | the content type `pcap` (a Guatiao provider) |
| `CaptureFile`, `FILE_RECORD` | the type's own table: a row per capture, its format and facets |
| `kind`, `facet` | its item kinds (`capture`, `capture_session`, `flow`) and facets (`link_type`, `packets`, `interfaces`) |
| `walk` | the block walk, `areyto_kit::capture` re-exported: `walk`, `frames` (each `Frame`), `magic`, `link_name`, `time`, `BUFFER` |
| `flow` | flows: `FlowKey`, `key`, `select`, `orient` for which end opened one, and `slice` for a frame's layers |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-pcap
```

The test captures are hex text in `tests/vectors/`, one commented line per block.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
