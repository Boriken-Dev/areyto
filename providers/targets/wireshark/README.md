# areyto-target-wireshark

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_target_wireshark/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
Captures streamed to Wireshark, as areyto's play target `wireshark`: into a named pipe Wireshark reads, as recorded or
at once. The extcap program `areyto-extcap` (the crate beside this one) writes the same stream. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Named pipes the operator made**: each named pipe in the folder `AREYTO_WIRESHARK_PIPES` is a destination, read
  with `wireshark -k -i <pipe>`. A person never names a path the server writes to.
- **Paced or not**: `none` writes the capture's bytes as they are; `original` writes a pcapng, each frame when the
  capture recorded it.
- **A stream, not a copy**: `play.stream` on the item, `fs.write` on this node; nothing leaves it.

## Installation

areyto loads the `plugin/` library beside this crate.

```toml
[dependencies]
areyto-target-wireshark = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use core::sync::atomic::AtomicBool;
use areyto_target_wireshark::{Pace, stream};

let capture = b"any bytes are copied as they are when not paced".to_vec();
let mut out = Vec::new();
stream(capture.as_slice(), Pace::None, &mut out, &AtomicBool::new(false)).unwrap();
assert_eq!(out, capture);
```

## API overview

| item | what |
| --- | --- |
| `Wireshark` | the play target `wireshark` (a Guatiao provider): `new`, `Default` from the environment |
| `WiresharkConfig` | its settings: `pipes`, the folder of named pipes |
| `stream`, `Pace` | a capture written for Wireshark, as it is or as recorded |
| `Options` | a stream's options: its pace |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-target-wireshark -p areyto-extcap
```

The tests that have `tshark` read a stream are ignored, with the reason, where it is not installed.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
