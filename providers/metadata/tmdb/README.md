# areyto-metadata-tmdb

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_tmdb/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

TMDB as a source of films and series, found by name and year, off until a key file is set. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Ids first**: an item whose metadata already gives a `tmdb` or `imdb` id is read by it, not searched.
- **Scored searches**: a film or a series is searched by its name in its year, then in any year when no hit is sure;
  each hit is scored by its title, original title and year (the table is in `score`), and a hit under the library's
  `auto_accept` waits for a person.
- **Seasons and episodes** follow their series' match: `tv/<id>/season/<n>/episode/<e>`, never a search.
- **What it says**: title, original title, summary, tagline, year, the release or air date, genres, studios or
  networks, the age rating of `country`, the audience's rating, the cast (twenty) with their characters, directors,
  writers, and `imdb` and `tvdb` ids.
- **Pictures by reference**: poster, backdrop and still, fetched from its pictures' server at the smallest size not
  under the edge asked; that server gets no key.
- **Its notice**: TMDB's terms ask for "This product uses the TMDB API but is not endorsed or certified by TMDB."
  wherever what it says is shown; it is in the provider's `notices`.
- **The key in a file**: the API Read Access Token, sent as a bearer header, never in an address or an error. The
  short API key is refused, as it would travel in each address.

## Installation

areyto loads the `plugin/` library beside this crate, built from its settings. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-tmdb = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_metadata_tmdb::score::{Hit, confidences};

let hit = |title: &str, year| Hit { title: title.to_string(), original: None, year: Some(year) };
// A remake: the same title, told apart by the year.
let sure = confidences("Dune", Some(1984), &[hit("Dune", 2021), hit("Dune", 1984)]);
assert_eq!(sure, [50, 90]);
```

## API overview

| item | what |
| --- | --- |
| `Tmdb` | the metadata provider `tmdb` (a Guatiao provider built from `TmdbConfig`) |
| `TmdbConfig` | its settings: key file, addresses, trust, language, country, pace |
| `score` | how sure a hit is: `confidences`, `Hit`, the points |
| `NOTICE` | the notice TMDB's terms ask for |
| `dto` | TMDB's answers, as its reference documents them |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-tmdb
```

The tests answer as TMDB would from a server in the test process; nothing reaches TMDB.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
