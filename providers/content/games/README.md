# areyto-content-games

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_games/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Games as areyto items: cartridge images, zipped images and disc images, each filed under its platform, with the
platform's maker, console generation and launch year as facets so a catalog can group games by era.
Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Platforms**: 23, from the Atari 2600 to the Nintendo 3DS: Nintendo, Sega, Sony, Atari, NEC, SNK and Bandai.
  Each has a maker, a generation and a launch year.
- **Told apart by extension, archive and folder**: an extension only one platform uses (`.gbc`, `.n64`, `.nds`);
  the first entry with such an extension inside a ZIP archive; or, for disc images and other archives, the folder a
  collection files it under (`psx/`, `Game Gear/`), but not its folders of other things (`wii/apps/`, `nes/Box Art/`).
- **Names**: GoodTools and No-Intro: title (`Addams Family, The` is `The Addams Family`), regions (`(U)`,
  `(USA, Europe)`), languages (`(En,Fr)`, `[T+Eng]`), revision, disc, a release-list number (`1636 - `), and dump
  flags (`[!]` verified, `[b]` bad, `[h]` hack, `(Beta)`, `(Proto)`, `(Unl)`).
- **Discs**: a cue sheet claims its tracks, and a first disc its later discs, as parts.
- **Headers**: the probe reads the header a console checks at boot, inside a ZIP archive too. It reads iNES, Game
  Boy and Game Boy Color, Game Boy Advance, Nintendo DS, Nintendo 64 in any byte order, GameCube and Wii discs (WBFS
  too), Mega Drive, and Master System or Game Gear. It gives the internal title, the product code and a confirmed platform.

## Installation

areyto loads the `plugin/` library beside this crate. To use the content type in Rust:

```toml
[dependencies]
areyto-content-games = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_content_games::{by_extension, parse};

let name = parse("Legend of Zelda, The - A Link to the Past (USA, Europe) (Rev 1)");
assert_eq!(name.title, "The Legend of Zelda - A Link to the Past");
assert_eq!(name.regions, ["usa", "europe"]);
let platform = by_extension("gbc").expect("the Game Boy Color");
assert_eq!((platform.generation, platform.year), (5, 1998));
```

## API overview

| item | what |
| --- | --- |
| `Games` | the content type `games` (a Guatiao provider): a kind for each platform (`ps1`, `gbc`) and their container `platform` |
| `parse`, `Name` | what a GoodTools or No-Intro file name says |
| `read_header`, `Header`, `HEAD` | what a cartridge's own header says |
| `PLATFORMS`, `Platform`, `by_id`, `by_extension`, `by_folder`, `by_path` | the platforms and how a file finds its own |
| `zip_entries` | the entry names a ZIP archive's first bytes hold |
| `kind`, `facet`, `SHARED_EXTENSIONS`, `ARCHIVE_EXTENSIONS` | the container kind, facets and extensions it knows |
| `GameFile`, `FILE_RECORD` | the type's own table: a row per image, the archive entry read and its header |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-games
```

The tests build their images and archives as they run.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
