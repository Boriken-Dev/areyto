# areyto-core

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_core/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

The areyto catalog core: items, and everything said about them, scanned, paired, enriched, stored and queried
**without knowing any content type**. Facet values are kept in layers by source, so a rerun replaces only its own and a
person's rejection outlasts it; one query model serves search, filters, smart collections, the map, the timeline and
the graph. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Layers by source**: an enricher, a metadata provider and a person each write their own layer of an item's facet
  values, entities, relations, times and places.
- **One query model**: `all`, `any` and `not` over `{facet, op, value}` terms, with hierarchies (`under`), places
  (`within`) and times (`during`), and a text form for the search box.
- **Facet counts and views**: a result carries how many items have each value, and which views (list, card, map,
  timeline, graph) its items can fill.
- **Map and timeline**: clusters of items on a grid per zoom, lines between placed hosts weighted by bytes (a flow
  map), histograms per year, month or day by any time's reason; places named as they are written by an offline
  geocoder.
- **Scanning**: sources listed and diffed by stamp; each entry recognised by the type that is surest, shaped by
  its item kind and grouped into containers; nothing unchanged is recognised twice.
- **Pairing**: metadata candidates linked at a confidence the profile sets, records merged in the profile's order
  with where each field came from, a person's edits on top and written back only when the library allows.
- **Jobs**: enrichers and the content hash run on the devices a compute profile allows, at each device's concurrency,
  in `requires` order; an enricher that reads a format is given it by whoever runs the jobs; a new model version queues
  reruns for idle time; exact duplicates by hash.
- **Collections and playlists**: smart (a saved query) or manual collections, ordered playlists, each person's state
  of an item.
- **One store, any database**: the catalog is in the database a coqui-db location names (a file, memory, a server);
  text values are found by their words and places by their box through indexes coqui-db keeps, alike on all. Claims
  and leases keep the database's clock.

## Installation

```toml
[dependencies]
areyto-core = { git = "https://github.com/Boriken-Dev/areyto" }
```

There are no features: `DbStore::open(Location::file(path), settings)` or `DbStore::open(location, settings)` for any
other location, and the database is the location's to choose.

This build keeps records at version 15 and brings a catalog of version 14 up to it as it opens. An older one is
refused, naming its version, and left as it was: open one of version 4 to 13 once with an areyto build of main at
commit 103d36ae, then with this one.

## Quick start

```rust
use areyto_api::facets::FacetValue;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::shape::{Shape, structure, temporality};
use areyto_core::query::text;
use areyto_core::{DbStore, Item, Settings, Store};

let mut store = DbStore::in_memory(Settings::default())?;
store.put_item(&Item::new("a", "note", "note", Shape::new(temporality::STATIC, structure::SINGLE)))?;
let labels = Enrichment {
    facets: vec![FacetValue { facet: "label".into(), value: "dog".into(), ..FacetValue::default() }],
    ..Enrichment::default()
};
store.write_layer("a", "enricher:labels", &labels)?;
assert_eq!(store.query(&text::parse("type:note label:dog")?)?.ids, ["a"]);
# Ok::<(), areyto_core::Error>(())
```

## API overview

| module | holds |
| --- | --- |
| `store` | the `Store` trait, `QueryResult`, `FacetCount`; `store::db::DbStore` |
| `model` | `Item` |
| `query` | `Query`, `Term`, the operators and fields; `query::text` parses the text form |
| `facets` | how values are indexed, and where a second meaning of a facet id is filed |
| `places`, `times`, `entities`, `geocode` | clusters, lines and boxes, buckets and spans, the graph, place names |
| `collections`, `views` | collections; which views a result fills |
| `registry`, `library`, `profile` | the providers, libraries, and the metadata and compute profiles |
| `scan`, `pair`, `merge`, `icon` | scanning, pairing and merging metadata, resolving icons |
| `jobs`, `hash`, `access` | the scheduler, content hashes, what the core lends a provider |
| `playlists`, `state` | playlists and each person's state of an item |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-core
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
