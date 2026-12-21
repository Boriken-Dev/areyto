# areyto-replay

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
The helper areyto's capture replay starts: it sends the frames on its standard input onto the one network interface
it was started for, paced as asked. It is the only part of areyto that needs `CAP_NET_RAW`. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Usage

```text
areyto-replay --interface NAME [--timing original|top|multiplier=N|pps=N]
```

- Frames come as `areyto_target_replay::wire` writes them; the stream ends between two frames.
- Exit 0 when every frame was sent (it reports how many on standard error), 2 for a usage error, 1 for anything else.
- It sends on Linux only (`AF_PACKET`, through `pnet_datalink`); elsewhere it says so and exits 1.

## Installation

Install it beside the server's program, and grant the capability to that file alone:

```sh
cargo build --release -p areyto-replay
sudo setcap cap_net_raw+ep target/release/areyto-replay
```

## Development

```sh
cargo test -p areyto-replay
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
