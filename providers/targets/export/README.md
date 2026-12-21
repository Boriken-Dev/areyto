# areyto-target-export

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_target_export/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
An item exported to a folder, as areyto's play target `export`: the item, or a part as its slice, written as a new
file in the one folder the operator chose. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **One folder**: its settings' `folder`, else `AREYTO_EXPORT_DIR`; a name is a plain file name, never a path, and never one already there.
- **Any item**: the bytes the server serves for it, a part's slice included.
- **Nothing half-written**: a failed or cancelled export removes what it wrote.
- Exports into a source (S3, another folder areyto reads) go through the core, which holds the sources.

## Installation

areyto loads the `plugin/` library beside this crate.

```toml
[dependencies]
areyto-target-export = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::PlayTarget;
use areyto_target_export::Export;

let info = Export::new(None).describe().unwrap();
assert_eq!(info.right, "export");
// With no folder there is nowhere to write.
assert!(Export::new(None).destinations().is_err());
```

## API overview

| item | what |
| --- | --- |
| `Export` | the play target `export` (a Guatiao provider): `new`, `Default` from the environment |
| `Options` | an export's options: the new file's name |
| `FOLDER`, `FOLDER_ENV` | its one destination, and the variable naming the folder |
| `ExportConfig` | its settings: `folder` (absent: the variable's) |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-target-export
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
