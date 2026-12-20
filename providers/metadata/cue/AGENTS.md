# `areyto-metadata-cue` — API header

Header-file-style reference for the `areyto-metadata-cue` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `areyto-kit`. No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_metadata_cue::Cue)`.

## The provider (`Cue`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_metadata_cue`, kind Metadata
pub struct Cue;
pub const ID: &str = "cue";
pub const CONTENT_TYPE: &str = "audio";   // the content type it covers
pub const TRACK: &str = "track";          // the item kind of its parts
pub fn places(key: &str) -> Vec<String>;
```

- `describe`: content type `audio`, location `sidecar`, facets `title` and `people`; it neither writes nor has
  artwork, and sends nothing away. No table of its own: the album's title and performer are facet values and each
  track is a part.
- `places(key)`: the sheets that may describe the file `key`, in order: `<folder>/<stem>.cue`, then
  `<folder>/<name>.cue` (`Album.flac` → `Album.cue`, `Album.flac.cue`).
- `find`: each place that exists. A sheet with tracks for this file is a candidate at confidence 95, titled with the
  album; one naming only other files is no candidate; one that does not read is a candidate at 10, so the core can say
  why. Needs the item's key (`bad_value` without one).
- `read(item, key)`: `key` must end in `.cue` (`bad_value` otherwise). The record's `title` and `people` are the
  album's title and performer; `parts` are the item's file's tracks as `areyto_kit::cue::parts` makes them, of kind
  `track`, their values written by `metadata:cue`. A sheet over 1 MiB is `refused`; one that is not UTF-8 is read as
  Latin-1; one that does not read is `bad_value` naming its line.
- `write` is the default: `unsupported`.

## Gotchas

- A sheet of one `FILE` describes the album beside it whatever file name it gives: rippers name the `.wav` they
  wrote. Of several files, only the matching one's tracks are this item's.
- The core keeps a part only once the audio type accepts its `time` selector, and keeps one set of tracks when the
  type also reads a sheet embedded in the file.
