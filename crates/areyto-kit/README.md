# areyto-kit

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_kit/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

What areyto's providers share, so each format crate reads a source's bytes the way it reads a file. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **A stream as a reader**: `Reader` lends a `ByteStream` as `std::io::Read` and `Seek`; a stream that cannot seek
  still reads forward, and a seek on it says `Unsupported`. `KeyReader` does the same for a key of the source the
  core lends a metadata provider. `Memory` answers bytes a slot built as a stream that seeks.
- **Errors that keep their meaning**: `from_io` turns an `std::io::Error` into the provider error of the same meaning
  (not found, refused, unsupported, bad value, busy).
- **Captures** (feature `capture`): `capture::frames` walks a pcap or pcapng capture frame by frame through a buffer
  of a fixed size, for the type that probes captures and the targets that replay or stream them.
- **Chapters**: `chapters::toc` makes a recording's chapters table-of-contents entries timed to the next, for any
  type reading a container's chapter list.
- **Cue sheets**: `cue::parse` reads a sheet's album and tracks, and `cue::parts` makes each track of one file a part
  timed to the next, for a type reading an embedded sheet and a metadata provider reading one beside the file.
- **Dates as spans**: `dates::parse` reads `2010`, `2010-07`, `2010-07-16` or a date with a time of day (also as EXIF
  writes it, `2010:07:16 12:30:00`) as the span of time it names, with its precision.
- **Pinned downloads** (feature `fetch`): a model or a data set a provider needs, downloaded once and kept only when
  its SHA-256 and size are the pinned ones; a file already there and correct is not fetched again; `fetch::open`
  reads a URL's body as it arrives.
- **Thumbnails** (feature `thumbnail`): `thumbnail::fit` makes a picture no larger than an edge, as JPEG, or PNG when it
  has transparency, for a content type's thumbnails and the server's artwork; `fit_stream` reads a stream whole first.
- **Requests as the system has them** (feature `http`): `http::agent` is a `ureq` agent that trusts the authorities the
  system trusts and goes through the proxy it names; loopback addresses are reached straight.
- **A service's client** (feature `web`): `web::Client` asks a provider's service with the system's trust, a CA file,
  or one certificate pinned by its SHA-256; it follows no redirect, reads `Retry-After`, and never shows the key its
  headers carry; `web::read_private` reads a key file only its owner may read.

## Installation

```toml
[dependencies]
areyto-kit = { git = "https://github.com/Boriken-Dev/areyto" }
```

Feature `http` (off by default) adds the `http` module, with `ureq`, `rustls` and `coqui-syshttp`. Features `fetch` and
`web` (off by default) turn it on and add the `fetch` module, with `sha2`, and the `web` module, with `sha2` and
`httpdate`. Feature `capture` (off by default) adds the `capture` module, with `pcap-parser` and `etherparse`. Feature `thumbnail` (off by default) adds the `thumbnail`
module, with `image` (JPEG, PNG, WebP, GIF, BMP and TIFF).

## Quick start

```rust
use std::io::{Read, Seek, SeekFrom};

use areyto_api::testing::mocks::MockStream;
use areyto_kit::Reader;

let mut stream = MockStream::new(b"0123456789".to_vec());
let mut reader = Reader::new(&mut stream);
reader.seek(SeekFrom::End(-3))?;
let mut tail = String::new();
reader.read_to_string(&mut tail)?;
assert_eq!(tail, "789");
# Ok::<(), std::io::Error>(())
```

## API overview

| item | what |
| --- | --- |
| `Reader` | a lent `ByteStream` as `Read + Seek`: `new`, `at`, `position`, `size` |
| `KeyReader` | a key of a lent `SourceAccess` as `Read + Seek`: `new`, `position` |
| `from_io` | an `io::Error` as a `ProviderError` |
| `capture::frames`, `walk`, `Frame`, `magic`, `link_name` | (feature `capture`) a capture's frames, its interfaces and times |
| `chapters::toc`, `chapters::Chapter` | a recording's chapters as timed table-of-contents entries |
| `cue::parse`, `cue::tracks_of`, `cue::parts` | a cue sheet's tracks, those of one file, and each as a timed part |
| `dates::parse`, `dates::date`, `dates::Span`, `dates::day` | a written date as the span it names: start, end, precision; a time as its day |
| `feeding::Feeding`, `feeding::copy` | a play target's session fed by a thread: its state, its `cancel`, what its events are told |
| `capture::flow` | (feature `capture`) a capture's flows: `FlowKey`, `key`, `select`, `orient` for which end opened one |
| `network::service`, `services`, `find` | a port's service name, from the services file |
| `fetch::fetch`, `Pinned`, `Fetched`, `fetch_latest`, `Latest`, `sha256`, `verify`, `open` | (feature `fetch`) a file from a pinned address, checked before it is kept; a URL's body |
| `http::agent`, `agent_with` | (feature `http`) a `ureq` agent with the system's trust and proxy, or others given |
| `thumbnail::fit`, `fit_stream`, `read_capped` | (feature `thumbnail`) a picture no larger than an edge; bytes read up to a limit |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-kit
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
