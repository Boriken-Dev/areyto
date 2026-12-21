# areyto-metadata-xattr

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_xattr/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Metadata that travels with the file: an areyto metadata provider for any content type that reads and writes a
file's extended attributes through the source the core lends it. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **`user.areyto.<facet>`**: read as that facet's value, and written from a record's text, number and true-or-false
  fields.
- **What desktops already write**: `user.xdg.comment` and `user.dublincore.description` as the summary,
  `user.xdg.tags` and `user.dublincore.subject` as labels, `user.dublincore.title` as the title,
  `user.dublincore.creator` as a person.
- **No paths**: every read and write goes through the core's `SourceAccess`; a source without attributes answers
  `unsupported`, and one the library does not let write answers `refused`.

## Installation

areyto loads the `plugin/` library beside this crate. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-xattr = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Metadata;
use areyto_api::models::ItemRef;
use areyto_api::testing::mocks::MemorySource;
use areyto_metadata_xattr::Xattr;

// An in-memory source has no attributes, so the provider says it cannot help.
let source = MemorySource::with_files([("a.txt", b"x".as_slice())]);
let found = Xattr.find(ItemRef::for_key("a.txt"), &mut source.access(false));
assert!(areyto_api::error::is_unsupported(&found.unwrap_err()));
```

## API overview

| item | what |
| --- | --- |
| `Xattr` | the metadata provider `xattr` (a Guatiao provider) |
| `PREFIX` | `user.areyto.`, the prefix of what it writes |
| `MAX_VALUE` | the longest attribute it reads, 64 KiB |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-xattr
```

The round-trip tests run on Unix, through `areyto-source-fs`.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
