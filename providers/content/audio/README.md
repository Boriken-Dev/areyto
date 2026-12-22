# areyto-content-audio

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_audio/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
Audio as areyto items: music, albums and audiobooks told by their first bytes, their tags and stream properties
read, the tracks of an album kept as parts that play on their own, and the chapters of an audiobook as its table of contents.
Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Told by their first bytes**: FLAC, MP3 (an ID3v2 tag or an MPEG audio frame), MP4 audio of an `M4A `, `M4B ` or
  `M4P ` brand, Ogg Vorbis and Opus, and WAV.
- **Albums**: a file with a cue sheet beside it (`<stem>.cue`, `<name>.cue`) or inside it is an `album`; the
  sheet inside a FLAC, as a `CUESHEET` comment (with its titles and performers) or a `CUESHEET` block (times
  only), gives its `track` parts. The sheet beside it is `areyto-metadata-cue`'s.
- **Audiobooks**: an M4B is an `audiobook`, its chapter list (`chpl`) the table of contents of its shape.
- **Tags and properties** through [lofty](https://crates.io/crates/lofty): title, artist, album, genre, year and
  track number, bitrate as a row of the type's own table; length, sample rate, channels and the codec (with its
  `codecs` string, `mp4a.40.2`, `flac`, `opus`) in its stream shape.
- **Cut by time**: a person cuts a track, an album or an audiobook by a `time` selector; a part plays by its time,
  so no bytes are cut.
- **Covers**: a file's thumbnail is the front cover in its tags, else their first picture.

## Installation

areyto loads the `plugin/` library beside this crate. To use the type in Rust:

```toml
[dependencies]
areyto-content-audio = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_api::ContentType;
use areyto_api::guatiao::Bytes;
use areyto_api::kinds::content_type::Probe;
use areyto_content_audio::{Audio, kind};

let probe = Probe {
    name: "Album.flac".to_string(),
    head: Some(Bytes::from(b"fLaC".to_vec())),
    siblings: vec!["Album.cue".to_string()],
    ..Probe::default()
};
let found = Audio.recognise(probe).expect("an answer");
assert_eq!(found.item_kind, kind::ALBUM);
```

## API overview

| item | what |
| --- | --- |
| `Audio` | the content type `audio` (a Guatiao provider) |
| `kind` | `track`, `album`, `audiobook` |
| `sniff`, `Container` | the container a file's first bytes start |
| `flac::read`, `mp4::chapters` | a FLAC's sample rate and cue sheet; an MP4's chapter list |
| `AudioFile`, `FILE_RECORD` | the type's own table: a row per file, its format, bitrate, track number and tags |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-audio
```

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
