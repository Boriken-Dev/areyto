# areyto-target-replay

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_target_replay/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
A capture replayed onto a network interface, as areyto's play target `replay`: each frame sent as recorded, faster, or
at a fixed rate, by a small helper that alone holds `CAP_NET_RAW`. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **The server never sends a frame**: it starts `areyto-replay` (the crate beside this one) for the one interface the
  person chose and writes it the frames with their times; the helper sends only there.
- **Timing**: `original` (the capture's gaps), `multiplier=N`, `pps=N`, or `top`.
- **Isolated by default**: an interface the operator did not mark isolated (`AREYTO_REPLAY_ISOLATED`) is refused
  unless the person's options name the profile `any`.
- **Privileged**: it needs `net.raw`, so the core offers it only to a person whose play profile names it and who
  holds `play.replay` on the item.

## Installation

areyto loads the `plugin/` library beside this crate, and the server's operator installs `areyto-replay` beside the
server's program (or names it in `AREYTO_REPLAY_HELPER`), with `CAP_NET_RAW` granted to that file alone.

```toml
[dependencies]
areyto-target-replay = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use std::time::Instant;
use areyto_target_replay::{Pacer, Timing, wire};

// What the target writes to the helper, and what the helper reads back.
let mut pipe = Vec::new();
wire::write(&mut pipe, 1_000_000_000, b"a frame").unwrap();
let mut frame = Vec::new();
assert_eq!(wire::read(&mut pipe.as_slice(), &mut frame).unwrap(), Some(1_000_000_000));
assert_eq!(frame, b"a frame");

// Ten times faster: a gap of 500 ms recorded is 50 ms sent.
let now = Instant::now();
let mut pacer = Pacer::new(Timing::parse("multiplier=10").unwrap());
pacer.due(0, now);
assert_eq!(pacer.due(500_000_000, now).unwrap() - now, std::time::Duration::from_millis(50));
```

## API overview

| item | what |
| --- | --- |
| `Replay` | the play target `replay` (a Guatiao provider): `new`, `with_interfaces`, `Default` from the environment |
| `ReplayConfig` | its settings: `isolated`, the interfaces a replay may send on by default |
| `Options`, `profile` | a replay's options: its timing and its profile, `isolated` or `any` |
| `Timing`, `Pacer` | how fast it sends, and when each frame is due |
| `wire` | the frames on the helper's standard input: `write`, `read`, `nanos`, `MAX_FRAME` |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-target-replay -p areyto-replay
```

The helper's tests replay onto a veth pair inside `unshare -rn`; where an unprivileged user may not make one, they are
ignored with the reason.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
