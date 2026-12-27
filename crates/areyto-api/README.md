# areyto-api

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_api/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

The contract between areyto and its extensions, as [Guatiao](https://github.com/Boriken-Dev/guatiao) kinds. areyto
catalogs content of any kind and **knows none itself**: what an item is, where its bytes live, what is said about it,
what can be found in it, how it converts and where it plays are each a kind declared here, implemented by an extension
and loaded at run time. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

| kind | trait | what it is |
| --- | --- | --- |
| `areyto_content_type` | `ContentType` | what an item is: its item kinds and their shape, recognising entries, its icon |
| `areyto_metadata` | `Metadata` | reading and writing what is said about an item, at one location |
| `areyto_source` | `Source` | where bytes live |
| `areyto_vocabulary` | `Vocabulary` | the terms a facet takes |
| `areyto_enricher` | `Enricher` | facets added as a job |
| `areyto_converter` | `Converter` | conversion edges between formats |
| `areyto_output` | `Output` | what an item is given in: whole, by unit, or in pieces made on demand |
| `areyto_geocoder` | `Geocoder` | coordinates to place names |
| `areyto_tiles` | `Tiles` | map tiles |
| `areyto_play_target` | `PlayTarget` | somewhere an item can be played to: render, cast, replay, stream, export |

- **Every word that crosses is a lowercase string**: a content type, an item kind, a format, a facet. An extension
  using a word this build has not heard of still loads; the agreed spellings are constants in `names`, `formats`,
  `shape` and `facets::id`.
- **A shape for every item**: how it exists in time (`live`, `recorded`, `static`) and how it is made of units
  (`single`, `sequence`, `stream`, `container`), from which the core presents and plays it.
- **A contract that holds**: a model grows only by `Option` fields and a kind only by slots with a default body; the
  crate's tests pin both, and `include/areyto_api.kinds.json` describes every kind for other languages.

## Installation

```toml
[dependencies]
areyto-api = { git = "https://github.com/Boriken-Dev/areyto" }
```

| Flag | Adds | Default |
| --- | --- | --- |
| `testing` | `testing`: a contract suite and a mock for each kind a provider implements | off |

## Quick start

A content type for `*.note` files, each a single still item:

```rust
use areyto_api::ContentType;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Provider};
use areyto_api::kinds::content_type::{ContentTypeInfo, ItemKindInfo, Probe, Recognition};
use areyto_api::models::IconRef;
use areyto_api::shape::{Shape, structure, temporality};

#[derive(Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "note", name = "Notes")]
struct Notes;

impl ContentType for Notes {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        Ok(ContentTypeInfo {
            id: "note".into(),
            title: "Notes".into(),
            item_kinds: vec![ItemKindInfo {
                id: "note".into(),
                title: "Note".into(),
                shape: Shape::new(temporality::STATIC, structure::SINGLE),
                ..ItemKindInfo::default()
            }],
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        if !probe.name.ends_with(".note") {
            return Ok(Recognition::not_mine());
        }
        Ok(Recognition { item_kind: "note".into(), confidence: 90, ..Recognition::default() })
    }

    fn icon(&self, _item: &Map) -> Result<IconRef, ProviderError> {
        Ok(IconRef::symbol("note"))
    }
}

let seen = Notes.recognise(Probe { name: "todo.note".into(), key: "todo.note".into(), ..Probe::default() })?;
assert_eq!(seen.confidence, 90);
# Ok::<(), ProviderError>(())
```

A second crate, a `cdylib` of one line, makes it a library areyto loads:

```rust,ignore (it defines a library's exported entry point, which only a cdylib may)
areyto_api::guatiao::providers!(notes::Notes);
```

Its tests run the kind's contract suite, with the `testing` feature:

```rust
# #[cfg(feature = "testing")] {
use areyto_api::testing::{mocks, suites};

suites::content_type(&mocks::MockContentType, &mocks::MockContentType::probes()).assert_ok();
# }
```

## API overview

| module | holds |
| --- | --- |
| `kinds` | the kinds, one module each, with the models their slots take and answer |
| `models` | values several kinds share: an item reference, an item record, an image, an icon, a metadata record |
| `shape` | an item's shape, and the words it is written in |
| `facets` | facet definitions and values, entities, relations, sensitivity, parts |
| `selector` | the slices of an item the core reads: time ranges, unit ranges, regions |
| `time`, `place` | an item's times and places |
| `names`, `formats`, `needs` | the agreed spellings; `needs` is the one closed list |
| `error` | the refusals a slot answers, by what they mean |
| `testing` | contract suites and mocks (feature `testing`) |

The full surface, with every signature and rule, is in `AGENTS.md` beside this file.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
AREYTO_WRITE_KINDS=1 cargo test -p areyto-api --all-features --test description_is_current
```

The last command rewrites `include/areyto_api.kinds.json` after a kind changes.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
