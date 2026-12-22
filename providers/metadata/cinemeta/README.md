# areyto-metadata-cinemeta

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_cinemeta/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Cinemeta, the public catalog behind Stremio, as a source of films, series and episodes: no account, no key, nothing to
set up. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Works as loaded**: a film or a series is looked up by its name; `enabled = false` turns it off.
- **Ids first**: an item whose metadata already gives an `imdb` id is read by it, not searched.
- **Scored searches**: hits are scored by title and year (`areyto_kit::score`), and one under the library's
  `auto_accept` waits for a person.
- **Episodes** follow their series' match by season and number; the series is asked once for all of them.
- **What it says**: title, summary, year, the release or air date, genres, the audience's rating, cast, directors,
  writers, and `imdb` and `tmdb` ids.
- **Pictures by reference**: poster, backdrop, logo and still, fetched at the size asked, from its own servers and
  the one it sends stills on to.
- **What it sends**: the names of films and series, so it says `sends_content`; never a file or a path.

## Installation

areyto loads the `plugin/` library beside this crate. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-cinemeta = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Metadata as _;
use areyto_metadata_cinemeta::{Cinemeta, CinemetaConfig};

let cinemeta = Cinemeta::try_from(CinemetaConfig::default()).expect("on as loaded");
let info = cinemeta.describe().expect("its description");
assert_eq!(info.id, "cinemeta");
assert!(info.sends_content);
```

## API overview

| item | what |
| --- | --- |
| `Cinemeta` | the metadata provider `cinemeta` (a Guatiao provider built from `CinemetaConfig`) |
| `CinemetaConfig` | its settings: on or off, addresses, pace |
| `NOTICE` | where what it says comes from, shown with it |
| `dto` | Cinemeta's answers |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-cinemeta
```

The tests answer as Cinemeta would from a server in the test process; nothing reaches it.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
