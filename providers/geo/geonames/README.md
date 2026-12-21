# areyto-geocoder-geonames

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_geocoder_geonames/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Place names for coordinates from GeoNames, offline: the nearest city of GeoNames' cities file, named with its region
and country. Nothing leaves the machine. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Reverse geocoding**: a point is named by its nearest city (`San Juan, Puerto Rico`) when one is within `max_km`
  (50 km unless set); farther out it has no name rather than a wrong one.
- **No edges on the globe**: cities sit in an R*-tree (`rstar`) over points on the unit sphere, so the antimeridian and
  the poles are no different from anywhere else.
- **Search** by any of a city's spellings (its name, its ASCII name, its alternate names), most populous first.
- **GeoNames' own files**, read as published: any of its cities files, `admin1CodesASCII.txt` for regions and
  `countryInfo.txt` for countries, found beside the cities file unless named.
- **Fetched, never committed**: `examples/fetch.rs` downloads them into `$AREYTO_DATA/geonames/`. GeoNames
  regenerates them daily, so the example records each download's SHA-256 in `SOURCES.txt` instead of pinning one.

## Installation

areyto loads the `plugin/` library beside this crate, set up with `cities` (and optionally `admin1`, `countries` and
`max_km`). To use the geocoder in Rust:

```toml
[dependencies]
areyto-geocoder-geonames = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use std::collections::BTreeMap;

use areyto_api::Geocoder;
use areyto_api::place::Point;
use areyto_geocoder_geonames::GeoNames;

let cities = "4568127\tSan Juan\tSan Juan\t\t18.46633\t-66.10572\tP\tPPLA\tPR\t\t127\t\t\t\t418140\t\t10\tAmerica/Puerto_Rico\t2026-12-01";
let countries = BTreeMap::from([("PR".to_string(), "Puerto Rico".to_string())]);
let geonames = GeoNames::from_text(cities, BTreeMap::new(), countries, 50.0)?;
let names = geonames.reverse(vec![Point { lat: 18.4655, lon: -66.1057, alt: None }])?;
assert_eq!(names[0].label.as_deref(), Some("San Juan, Puerto Rico"));
# Ok::<(), areyto_api::guatiao::library::ProviderError>(())
```

## API overview

| item | what |
| --- | --- |
| `GeoNames` | the geocoder (a Guatiao provider): `open`, `from_text`, `nearest`, `name_of`, `cities`, `skipped` |
| `GeoNamesConfig` | its settings: `cities`, `admin1`, `countries`, `max_km` |
| `City`, `parse_city` | one line of the cities file |
| `distance_km` | the great-circle distance between two points |
| `ID`, `MAX_KM`, `SEARCH_LIMIT`, `ADMIN1_FILE`, `COUNTRIES_FILE` | its id, defaults and file names |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-geocoder-geonames
AREYTO_DATA=$HOME/areyto-data cargo run -p areyto-geocoder-geonames --example fetch
```

The tests write their files in GeoNames' form.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

GeoNames' data is CC BY 4.0 (<https://www.geonames.org/>) and is
not in this repository; a map using its names credits GeoNames.
