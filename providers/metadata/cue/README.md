# areyto-metadata-cue

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_metadata_cue/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
Cue sheets beside audio files as areyto metadata: the sheet beside an album found, and each of the file's tracks read
as a part of it, with its title, performer and time, so a track plays and casts on its own. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **Found where rippers put them**: `<stem>.cue` or `<name>.cue` beside the audio file.
- **Tracks as parts**: each `TRACK` of the file is a part of kind `track`, keyed by its number, timed from its
  `INDEX 01` to the next track's, on the `track` axis, with its `TITLE` and `PERFORMER`; the album's title and
  performer are the record's.
- **One file's tracks**: a sheet naming several files gives each file only its own tracks; a sheet of one file
  is the album beside it whatever name it gives (rippers name the `.wav` they wrote).
- **Read only, no paths**: it never writes; reads go through the core's `SourceAccess`, and a sheet over 1 MiB is
  refused. A sheet that is not UTF-8 is read as Latin-1, as rippers often write it.

## Installation

areyto loads the `plugin/` library beside this crate. To use the provider in Rust:

```toml
[dependencies]
areyto-metadata-cue = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::Metadata;
use areyto_api::models::ItemRef;
use areyto_api::testing::mocks::MemorySource;
use areyto_metadata_cue::Cue;

let sheet = "TITLE \"Album\"\nFILE \"Album.flac\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\n\
             TRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 03:00:00\n";
let source = MemorySource::with_files([("Album.cue", sheet.as_bytes())]);
let mut at = source.access(false);

let item = ItemRef::for_key("Album.flac");
let found = Cue.find(item.clone(), &mut at).expect("a lookup");
let record = Cue.read(item, &found[0].key, &mut at).expect("a record");
assert_eq!(record.parts.len(), 2);
assert_eq!(record.parts[1].selector.value, "180000-");
```

## API overview

| item | what |
| --- | --- |
| `Cue` | the metadata provider `cue` (a Guatiao provider) |
| `places` | the sheet keys that may describe a file |
| `TRACK`, `CONTENT_TYPE` | the item kind of its parts, `track`, and the content type it covers, `audio` |

Parsing is `areyto_kit::cue`'s. The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-metadata-cue
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
