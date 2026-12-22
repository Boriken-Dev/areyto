# areyto-metadata-nfo

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_nfo/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Kodi-style NFO files as areyto metadata: the NFO beside a film, an episode or a series folder found, read into a
record, and written back so that only what the record speaks for changes. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Found where media managers put them**: `<name>.nfo` beside the item, `movie.nfo` in a film's folder, and
  `tvshow.nfo` in a series' folder.
- **What an NFO says**: titles, plot (or outline), tagline, age rating, year, genres, tags, studios, countries, ids
  (`uniqueid`, and the older `imdbid`, `tmdbid`, `tvdbid` and `id`), cast with their parts, directors, writers,
  the release or air date, and an episode's season and number within its series.
- **Writes that keep the rest**: artwork, stream details, comments, attributes and elements areyto does not read stay
  byte for byte; an actor already listed keeps their picture and order; a new NFO is created when there is none.
- **Pictures beside the item**: `poster.jpg`, `folder.jpg`, `cover.jpg`, `fanart.jpg`, `backdrop.jpg` and `logo.png`
  in a film's or a series' folder, and `<name>-poster.jpg`, `-fanart`, `-backdrop`, `-thumb` beside the file (also
  `.png` and `.webp`), the file's own first, are its artwork; pictures alone, with no NFO, are enough.
- **No paths**: every read and write goes through the core's `SourceAccess`, and an NFO over 1 MiB is refused.

## Installation

areyto loads the `plugin/` library beside this crate. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-nfo = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Metadata;
use areyto_api::models::ItemRef;
use areyto_api::testing::mocks::MemorySource;
use areyto_metadata_nfo::Nfo;

let nfo = "<movie><title>Film Title</title><year>2010</year></movie>";
let source = MemorySource::with_files([("Film.nfo", nfo.as_bytes())]);
let mut at = source.access(false);

let found = Nfo.find(ItemRef::for_key("Film.mkv"), &mut at).expect("a lookup");
assert_eq!((found[0].key.as_str(), found[0].title.as_str(), found[0].year), ("Film.nfo", "Film Title", Some(2010)));
```

## API overview

| item | what |
| --- | --- |
| `Nfo` | the metadata provider `nfo` (a Guatiao provider) |
| `kind` | the item kinds it tells apart: `movie`, `episode`, `series`, `season` |
| `facet` | the facets it adds to areyto's common ones: `original_title`, `sort_title`, `tagline`, `age_rating`, `studio`, `country` |
| `MAX_SIZE` | the largest NFO it reads, 1 MiB |
| `MAX_ART`, `ART_EXTENSIONS`, `ART_ONLY` | the largest picture it reads (32 MiB), the extensions it looks for, and how sure pictures alone are |
| `CONTENT_TYPE` | the content type it covers, `video` |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-nfo
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
