# areyto-source-fs

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_source_fs/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

A folder on the local file system as an areyto source: its files listed in pages that resume from a cursor, read at any
offset, their extended attributes read and set on Unix, and written so a file lands whole or not at all. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **A walk that resumes**: keys in the order of their path components, a folder before its contents, in pages of a
  configured size; a cursor is the last key of the page before.
- **Stamps that change with the bytes**: size and modification time, so a rescan sees what changed without reading it.
- **Whole writes**: `write` and `create` put bytes in a hidden file beside the target and rename it into place on
  `finish`; `abort`, or a write dropped unfinished, leaves nothing.
- **Kept inside its root**: symbolic links are neither listed nor followed, and a key with `..`, `.`, an empty
  component, a backslash or a leading `/` is refused.
- **Extended attributes on Unix**: `xattr` and `set_xattr` through the platform's calls; elsewhere they are
  unsupported and not offered.

## Installation

areyto loads the `plugin/` library beside this crate, configured with the folder to serve (`root`) and, optionally,
the page size (`page`, 500 by default). To use the source in Rust:

```toml
[dependencies]
areyto-source-fs = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Source;
use areyto_source_fs::Fs;

let root = std::env::temp_dir().join(format!("areyto-fs-readme-{}", std::process::id()));
std::fs::create_dir_all(root.join("photos"))?;
std::fs::write(root.join("photos/a.jpg"), b"...")?;

let fs = Fs::new(&root).expect("a folder");
let page = fs.list("").expect("a listing");
let keys: Vec<_> = page.entries.iter().map(|e| e.key.as_str()).collect();
assert_eq!(keys, ["photos", "photos/a.jpg"]);
std::fs::remove_dir_all(&root)?;
# Ok::<(), std::io::Error>(())
```

## API overview

| item | what |
| --- | --- |
| `Fs` | the source (a Guatiao provider configured by `FsConfig`); `Fs::new(root)` for one registered in process |
| `FsConfig` | `root`, `page` |
| `check`, `path_of` | a key's rules, and the path it names below a root |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-source-fs
```

The extended-attribute test runs on Unix only; on other platforms a test checks they are unsupported.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
