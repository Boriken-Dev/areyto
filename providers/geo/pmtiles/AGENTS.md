# `areyto-tiles-pmtiles` — API header

Header-file-style reference for the `areyto-tiles-pmtiles` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `pmtiles` 0.28 (no default features: the
synchronous reader only) and `serde_json`. No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_tiles_pmtiles::PmTiles)`.

## Items

```rust
pub const ID: &str = "pmtiles";
pub const FRESH_S: u64 = 86_400;   // a day: what fresh_tile tells a browser

#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PmTilesConfig {
    pub path: PathBuf,
    pub title: Option<String>,        // absent: the archive's metadata `name`, else the file's stem
    pub attribution: Option<String>,  // absent: the archive's metadata `attribution`, else empty
}

#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_tiles_pmtiles`, kind Tiles, config PmTilesConfig
pub struct PmTiles;                 // the open archive, shared by clones
impl TryFrom<PmTilesConfig> for PmTiles { type Error = ProviderError; }   // PmTiles::open
impl PmTiles {
    pub fn open(path: impl AsRef<Path>, title: Option<&str>, attribution: Option<&str>) -> Result<PmTiles, ProviderError>;
}
```

- `open`: reads the header, root directory and metadata. A missing or unreadable file is the `from_io` error
  (`not_found`, `refused`, …); a file that is not a PMTiles v3 archive is `bad_value`. `title` and `attribution` are
  trimmed; `None` takes the metadata's (a JSON object) `name` and `attribution`, trimmed and not empty.

## `PmTiles` as `Tiles`

- `describe`: id `pmtiles`; `format` the tile type's MIME type (`image/png`, `image/jpeg`, `image/webp`, `image/avif`,
  `application/vnd.mapbox-vector-tile`, `application/vnd.maplibre-vector-tile`, else `application/octet-stream`);
  `min_zoom` and `max_zoom` from the header; `offline` true.
- `tile(z, x, y)`: the tile's bytes, decompressed if the archive compresses its tiles, `mime` the described format. A
  column or row past the edge of zoom `z` is `bad_value`; a tile the archive does not hold, at any zoom, is
  `not_found`; a read failure is the `from_io` error.
- `fresh_tile`: `tile`, with `fresh_s` `FRESH_S`. `copyright` is empty.

## Gotchas

- The archive must stay where it was opened: the file is held open and read at each tile.
- An archive with no attribution in its metadata needs one in the settings: the map must show it, and the tiles
  contract suite fails without it.
- Directories are read again for each tile (no cache); a busy map over a large archive reads more than it must.
