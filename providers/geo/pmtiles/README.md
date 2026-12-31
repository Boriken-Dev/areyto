# areyto-tiles-pmtiles

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_tiles_pmtiles/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Map tiles from a PMTiles v3 archive on this machine: one file holding a whole tile pyramid, so areyto's map works
without the network. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **One file, read in place**: the `pmtiles` crate's synchronous reader over the file, no async runtime; only the
  header, directories and asked tiles are read.
- **Described by the archive**: format (PNG, JPEG, WebP, AVIF, Mapbox or MapLibre vector tiles), zooms, title and
  attribution from its header and metadata, unless the settings name a title or attribution.
- **Tiles as they are meant to be drawn**: a compressed tile is answered decompressed.
- **A sample to start with**: `examples/fetch.rs` fetches the PMTiles specification's Stamen Toner sample (raster,
  zooms 0 to 3) into `$AREYTO_DATA/pmtiles/`, checked against its pinned SHA-256.

## Installation

areyto loads the `plugin/` library beside this crate, set up with `path` (and optionally `title` and `attribution`).
To use the tile set in Rust:

```toml
[dependencies]
areyto-tiles-pmtiles = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust,no_run
use areyto_api::Tiles;
use areyto_tiles_pmtiles::PmTiles;

let tiles = PmTiles::open("world.pmtiles", None, None)?;
let info = tiles.describe()?;
println!("{}: zooms {} to {}, {}", info.title, info.min_zoom, info.max_zoom, info.attribution);
let world = tiles.tile(0, 0, 0)?;
println!("{} bytes of {}", world.bytes.as_ref().len(), world.mime);
# Ok::<(), areyto_api::guatiao::library::ProviderError>(())
```

## API overview

| item | what |
| --- | --- |
| `PmTiles` | the tile set (a Guatiao provider): `open`, and `try_from` its settings |
| `PmTilesConfig` | its settings: `path`, `title`, `attribution` |
| `ID` | the tile set's id, `pmtiles` |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-tiles-pmtiles
AREYTO_DATA=$HOME/areyto-data cargo run -p areyto-tiles-pmtiles --example fetch
```

The tests write their archives with the `pmtiles` crate's writer.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

The sample map the example fetches is Stamen Design's, CC BY
3.0, from OpenStreetMap data, ODbL; it is not in this repository.
