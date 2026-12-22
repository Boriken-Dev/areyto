# areyto-metadata-emby

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_emby/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

An Emby or Jellyfin server as a source of what it already knows about the same files: titles, summaries, people,
ratings, ids and pictures, matched by file, never by a name. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Matched by file**: the server's paths are mapped to areyto's sources by path pairs (`/vault/media` there is
  source `films`' root here). A pair it can find by comparing the ends of the server's paths with an item's key is
  found and remembered, and each candidate says what matched; a path that ends several of the server's roots matches
  nothing.
- **Containers by their members**: a series, a season and an album are the server's container that most of their
  members' files name.
- **One list a run**: the server's whole list (paths, ids, pictures and facts) is read page by page and kept for
  `index_minutes`; an item never costs a request.
- **What it knows**: title, original title, summary, tagline, year, the premiere as a date, genres, studios, age
  rating, community rating, people with their roles and characters, and its ids (`tmdb`, `imdb`, `tvdb`, `anidb`,
  `musicbrainz_*`, and its own as `emby`).
- **Pictures by reference**: poster, backdrop, logo, still (an episode's) and cover (an album's), fetched from that
  server alone at the size asked.
- **Only reads**: it sends `GET` and nothing else, follows no redirect, and says `sends_content: false`: what it asks
  goes to the owner's own server.
- **The key in a file**: read from `key_file`, refused when others may read it, sent only in headers, never in an
  address, an error or `Debug`. Trust is the system's, a CA file's, or exactly one certificate by its SHA-256
  fingerprint (for a server whose certificate is its own: names and dates are not asked); there is no setting that
  accepts anything.

## Installation

areyto loads the `plugin/` library beside this crate, built from its settings. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-emby = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Metadata;
use areyto_metadata_emby::{Emby, EmbyConfig, PathPair};

let config = EmbyConfig {
    address: "https://media.lan:8920".to_string(),
    fingerprint: "ab".repeat(32),
    paths: vec![PathPair {
        there: "/vault/media/movies".to_string(),
        source: "films".to_string(),
        here: String::new(),
    }],
    ..EmbyConfig::default()
};
// From settings, `Emby::try_from(config)` reads `key_file`; here the key is given.
let emby = Emby::new(config, "an api key").expect("a provider");
let info = emby.describe().expect("described");
assert_eq!((info.id.as_str(), info.location.as_str(), info.sends_content), ("emby", "remote", false));
```

## API overview

| item | what |
| --- | --- |
| `Emby` | the metadata provider `emby` (a Guatiao provider built from `EmbyConfig`) |
| `EmbyConfig` | its settings: address, key file, trust, user, path pairs, discovery, pace |
| `PathPair` | a folder of the server and the same folder here |
| `record`, `catalog` | a server item as a record; a server's id scheme as a catalog name |
| `dto` | the server's answers, as its API documents them |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-emby
```

The tests answer as the server would from a server in the test process; nothing reaches a real one.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
