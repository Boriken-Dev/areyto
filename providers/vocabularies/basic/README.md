# areyto-vocabulary-basic

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_vocabulary_basic/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

The vocabularies areyto starts with: film genres, IANA's service names, and the tree of network protocols a
capture's packets are classified under. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **`genre.film`**: film genres with the spellings they come in (`Sci-Fi`, `Film-Noir`, `Biopic`).
- **`iana.services`**: IANA's service names as the system's services file lists them (`/etc/services`, or
  Windows' copy), each found by its name, its other names or one of its ports (`443/tcp` is `https`). The
  provider's `services` setting names another file in the same format.
- **`protocol`**: a tree whose term ids are paths from the link down (`eth/ipv4/tcp/tls`), so a value is under
  every prefix of its path; raw IP captures start at `ipv4` or `ipv6`.
- All three are open (a value they do not list is kept), paged 500 terms at a time, and looked up by id, label or
  alias, any case.

## Installation

areyto loads the `plugin/` library beside this crate. To use the provider in Rust:

```toml
[dependencies]
areyto-vocabulary-basic = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Vocabulary;
use areyto_vocabulary_basic::{Basic, IANA_SERVICES, PROTOCOL};

let https = Basic::default().lookup(IANA_SERVICES, "443/tcp").unwrap();
assert_eq!(https[0].id, "https");

let tls = Basic::default().lookup(PROTOCOL, "tls").unwrap();
assert!(tls.iter().any(|t| t.id == "eth/ipv4/tcp/tls" && t.parent.as_deref() == Some("eth/ipv4/tcp")));
```

## API overview

| item | what |
| --- | --- |
| `Basic` | the vocabulary provider (a Guatiao provider) with all three vocabularies; `Basic::with_services(path)` |
| `BasicConfig` | its settings: `services`, the services file to read (empty: the system's) |
| `parse_services` | the terms of a services file's text |
| `GENRE_FILM`, `IANA_SERVICES`, `PROTOCOL` | the vocabulary ids |
| `PAGE` | terms in one page |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-vocabulary-basic
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

