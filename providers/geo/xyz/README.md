# areyto-tiles-xyz

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_tiles_xyz/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Map tiles from a tile server on the network, addressed by a `{z}/{x}/{y}` template: with no settings,
[OpenStreetMap](https://www.openstreetmap.org/)'s standard map, so areyto's map shows a real map out of the box.
Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **On with nothing set up**: `https://tile.openstreetmap.org/{z}/{x}/{y}.png`, credited "© OpenStreetMap
  contributors" with a link to <https://www.openstreetmap.org/copyright>, zooms 0 to 19. The address, title, credit
  and zooms are settings, changed without a new build.
- **Kept to the service's tile use policy**
  ([OpenStreetMap's](https://operations.osmfoundation.org/policies/tiles/)): one fixed `User-Agent` naming areyto and
  its repository; HTTPS (plain HTTP only to a service on the same machine); a tile only when a person's map asks for
  it, nothing fetched ahead and no bulk download; each tile kept as long as the service's `Cache-Control` or `Expires`
  says (a week when it says nothing), then asked again by its `ETag` or `Last-Modified`; at most two requests at once.
- **Gentle when things go wrong**: a tile several people ask for at once is fetched once; a kept tile past its time
  is still shown while the service cannot be reached, which is then left alone for half a minute; a refusal (`403`, `429`) stops every request for a minute, then
  twice as long each time (up to a day), with one line in the log a pause; an answer that is no picture, or larger
  than 1 MiB, is refused and not kept.
- **Kept on disk under a limit**: 256 MiB by default, in the cache folder (the user's, or the system's for a service
  with no home); the tile unused longest goes first.

## Privacy

The tile service sees what any web map shows it: **the node's address, and which parts of the map are looked at**
(the zoom, column and row of each tile asked, and when). It never sees who is looking: no request carries a person's
name, key, cookie or address, a header of theirs, an item, a place of an item or anything else of the catalog. Tiles
are asked by the node, not by people's browsers, and kept tiles are not asked again until they are due, so the service
sees fewer requests than people make.

To use another service, set `address` (with `title`, `attribution`, `copyright` and the zooms it has) in the
provider's settings. To use a map of your own with no network at all, set up `areyto-tiles-pmtiles` with a PMTiles
file: a tile set you set up comes before this one. To use none, set `enabled` to `false`: the provider is then not
built and asks nothing.

## Installation

areyto loads the `plugin/` library beside this crate; it works with no settings. To use the tile set in Rust:

```toml
[dependencies]
areyto-tiles-xyz = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust,no_run
use areyto_api::Tiles;
use areyto_tiles_xyz::{Xyz, XyzConfig};

// OpenStreetMap's standard map, its tiles kept in the user's cache folder.
let map = Xyz::try_from(XyzConfig::default())?;
let info = map.describe()?;
println!("{}: zooms {} to {}, {}", info.title, info.min_zoom, info.max_zoom, info.attribution);
let world = map.fresh_tile(0, 0, 0)?;
println!("{} bytes of {}, good for {:?} s", world.image.bytes.as_ref().len(), world.image.mime, world.fresh_s);
# Ok::<(), areyto_api::guatiao::library::ProviderError>(())
```

## API overview

| item | what |
| --- | --- |
| `Xyz` | the tile set (a Guatiao provider): `open`, `try_from` its settings, `paused_for`, `pauses` |
| `XyzConfig` | its settings: `enabled`, `address`, `title`, `attribution`, `copyright`, `min_zoom`, `max_zoom`, `kept_in`, `kept_mb` |
| `USER_AGENT`, `AT_ONCE`, `FRESH_UNSAID_S`, `MAX_TILE`, `PAUSE_FIRST`, `PAUSE_MOST`, `KEPT_MB` | the policy's numbers |
| `OSM_ADDRESS`, `OSM_TITLE`, `OSM_ATTRIBUTION`, `OSM_COPYRIGHT`, `OSM_MAX_ZOOM` | the defaults |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-tiles-xyz
```

The tests never reach the network: a tile service of their own on this machine answers them.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

The default map's tiles are © OpenStreetMap contributors, under the
[Open Database License](https://www.openstreetmap.org/copyright); none are in this repository.
