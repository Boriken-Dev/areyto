# areyto-enricher-geoip

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_enricher_geoip/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Where a capture's hosts are, from DB-IP's IP to City Lite database, offline: each public host a point, and the
capture `source` and `destination` places for the hosts that opened and answered its flows. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Hosts on the map**: every public address in a capture gets a `host` place naming it, with its city, region and
  country; the capture gets `source` places for the ends that opened its flows and `destination` places for the ends
  that answered, the ten with most bytes of each.
- **Private stays private**: private, loopback, link-local, shared, multicast, documentation and reserved addresses
  are never looked up, and each public address is looked up once a capture.
- **Which database said so**: every place's `via` names the database and its month, `geoip:dbip-lite@2026-12`.
- **DB-IP's CSV as published**, plain or gzip, read into sorted range tables for both address families; the ranges
  DB-IP cannot place are left out, so they are not put at 0, 0.
- **Fetched, never committed**: `examples/fetch.rs` downloads December 2026's file into `$AREYTO_DATA/geoip/`, checked
  against its pinned SHA-256.

## Installation

areyto loads the `plugin/` library beside this crate, set up with `database` (and `date` when the file's name has no
month). To use the enricher in Rust:

```toml
[dependencies]
areyto-enricher-geoip = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_enricher_geoip::{Database, is_public};

let csv = "8.8.8.0,8.8.8.255,NA,US,California,Mountain View,37.4223,-122.085\n";
let db = Database::read(csv.as_bytes(), "2026-12")?;
let google = "8.8.8.8".parse()?;
assert!(is_public(google) && !is_public("10.0.0.2".parse()?));
assert_eq!(db.find(google).unwrap().name().label.as_deref(), Some("Mountain View, California, US"));
assert_eq!(db.via(), "geoip:dbip-lite@2026-12");
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API overview

| item | what |
| --- | --- |
| `GeoIp` | the enricher (a Guatiao provider): `new`, `database`, `lookups`, and `try_from` its settings |
| `GeoIpConfig` | its settings: `database`, `date` |
| `Database`, `Location` | the database: `read`, `open`, `find`, `via`, `ranges`, `skipped`, `date` |
| `is_public`, `date_of` | which addresses are looked up; a file name's month |
| `ID`, `DATABASE`, `TOP`, `UNKNOWN`, `MAX_FLOWS` | its id, the database's name, limits, DB-IP's unknown country |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-enricher-geoip
AREYTO_DATA=$HOME/areyto-data cargo run --release -p areyto-enricher-geoip --example fetch
```

The tests write their database in DB-IP's form and their captures with etherparse.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

DB-IP's IP to City Lite database is DB-IP.com's, CC BY 4.0
(<https://db-ip.com/db/download/ip-to-city-lite>), and is not in this repository; a map showing its places credits
DB-IP.com.
