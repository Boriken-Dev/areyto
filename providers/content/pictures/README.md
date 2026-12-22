# areyto-content-pictures

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_pictures/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Pictures as areyto items: each picture a static, single photo; the files of one shot (a RAW and its JPEG) a stack;
and its EXIF read for when it was taken, where, and with what. Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Told by their first bytes**: JPEG, PNG, TIFF and the RAW formats built on it (DNG, CR2, NEF, ARW, ...), Canon's
  CR3, WebP, HEIF and AVIF, and GIF.
- **Stacks**: a picture with a sibling of the same name and another picture extension (`IMG_0001.CR2` beside
  `IMG_0001.JPG`) is grouped into a `photo_stack`.
- **When and with what**: the probe answers the time taken, UTC with the offset it was written at, and camera, lens,
  focal length, aperture and ISO as facets.
- **Where**: the embedded `Exif` metadata provider answers the same, with the GPS point (and altitude and accuracy)
  as the place the picture was taken, reading the picture through the source the core lends.
- **Fitted for a browser**: a JPEG, PNG, WebP or GIF answered as it is, or fitted to an edge in a format the client
  draws.
- **Bounded reads**: the EXIF is looked for in the first 64 MiB, and a file that holds none there is refused.
- **Thumbnails**: a JPEG, PNG, WebP, GIF or BMP is its own thumbnail, made no larger than the edge asked.

## Installation

areyto loads the `plugin/` library beside this crate; it exports both providers. To use them in Rust:

```toml
[dependencies]
areyto-content-pictures = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_content_pictures::sniff;

assert_eq!(sniff(b"\xff\xd8\xff\xe0\0\x10JFIF"), Some("image/jpeg"));
assert_eq!(sniff(b"%PDF-1.7"), None);
```

## API overview

| item | what |
| --- | --- |
| `Pictures` | the content type `pictures` (a Guatiao provider): item kinds `photo` and `photo_stack` |
| `Exif` | the embedded metadata provider `exif`: time, place and camera facets |
| `sniff` | the picture format of a file's first bytes |
| `shot::read`, `Shot` | the EXIF of a picture read through `std::io` |
| `kind`, `facet`, `format`, `EXTENSIONS` | the item kinds, facets, extra formats and extensions it knows |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-pictures
```

The tests make their pictures, EXIF included, as they run.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
