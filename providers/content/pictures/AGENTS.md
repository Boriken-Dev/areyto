# `areyto-content-pictures` — API header

Header-file-style reference for the `areyto-content-pictures` crate: every public item with its signature, contract
and gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (its `thumbnail`) and `kamadak-exif` 0.6
(imported as `exif`). No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads; it exports both providers:
`areyto_api::guatiao::providers!(areyto_content_pictures::Pictures, areyto_content_pictures::Exif)`.

## Constants and sniffing

```rust
pub const ID: &str = "pictures";
pub const EXIF_ID: &str = "exif";
pub mod kind { PHOTO = "photo", PHOTO_STACK = "photo_stack" }
pub mod facet { CAMERA = "camera", LENS = "lens", FOCAL_LENGTH = "focal_length", APERTURE = "aperture", ISO = "iso" }
pub mod format { TIFF = "image/tiff", WEBP = "image/webp", HEIC = "image/heic", AVIF = "image/avif", GIF = "image/gif" }
pub const PHOTO_RECORD: &str = "photo";
pub const MAX_PICTURE: u64 = 256 * 1024 * 1024;   // the most bytes a picture answered as a unit may have
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Photo {
    pub width: Option<u32>, pub height: Option<u32>,
    pub camera: Option<String>, pub lens: Option<String>,          // x-facet camera, lens
    pub focal_length: Option<f64>, pub aperture: Option<f64>,      // x-facet focal_length, aperture
    pub iso: Option<u32>,                                          // x-facet iso
}
impl Photo {
    pub fn of(shot: &Shot) -> Option<Photo>;                  // None when the EXIF gives none of these
    pub fn declaration() -> Result<RecordDecl, ProviderError>; // table `photo`, one row a picture, version 1
}
pub const EXTENSIONS: &[&str];   // jpg jpeg png tif tiff webp heic heif avif gif dng cr2 cr3 nef arw orf rw2 raf pef srw
pub fn sniff(head: &[u8]) -> Option<&'static str>;
```

- `sniff`: `formats::JPEG` (`FF D8 FF`), `formats::PNG`, `format::TIFF` (`II*\0`, `MM\0*`, and an ISO box file of
  brand `crx `, Canon's CR3), `format::WEBP` (`RIFF....WEBP`), `format::GIF` (`GIF87a`, `GIF89a`), and for an ISO
  box file (`ftyp` at 4) `format::AVIF` (brands `avif`, `avis`) or `format::HEIC` (`heic`, `heix`, `heim`, `heis`,
  `mif1`, `msf1`). Anything else, an MP4 included, is `None`.

## The content type (`Pictures`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_pictures`, kind ContentType
pub struct Pictures;
```

- `describe`: item kinds `photo` (shape `static`, `single`; card `square`; parent `photo_stack`) and `photo_stack`
  (`static`, `container`); the five facets (`focal_length` in `mm`, `aperture` in `f`); the seven formats;
  `*.<ext>` name hints for every extension; `records`: the `photo` table (`Photo::declaration`). The catalog keeps
  `width` and `height` as columns and each `x-facet` field as that facet's value of the picture.
- `recognise`: a probe whose head `sniff` knows is a `photo`, confidence 90, with the photo shape; otherwise
  `not_mine`. When a sibling has the same stem and a different extension from `EXTENSIONS` (case ignored), the photo
  is grouped: `GroupKey { kind: photo_stack, key: "<folder>/<stem>", title: <stem> }`.
- `probe`: the photo shape; a time `taken` (below), source `type:pictures`; and in `own` one `photo` row: width and
  height from `PixelXDimension` and `PixelYDimension`, camera, lens (text), focal length, aperture (numbers), ISO
  (integer), each present when the EXIF has it. No facts and no facets of its own. A picture without EXIF answers the
  shape alone. Errors as `shot::read`.
- `thumbnail(stream, edge)`: the picture itself through `areyto_kit::thumbnail::fit_stream` (at most 64 MiB read):
  JPEG, PNG, WebP, GIF and BMP decode; TIFF, RAW, HEIF and AVIF are `bad_value`. `describe` says `thumbnails`.
- `unit` (`unit_formats` JPEG, PNG, WebP, GIF; a TIFF is not, as a RAW reads as one): unit 0 alone, the picture
  as it is when no `edge` is asked and `takes` holds its type, else fitted (`areyto_kit::picture::fit`); one past
  `MAX_PICTURE` bytes is `refused`.
- `icon`: the symbol of the item's kind.

## The embedded metadata (`Exif`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_metadata_exif`, kind Metadata
pub struct Exif;
```

- `describe`: id `exif`, content types `pictures`, location `embedded`, the five facets, does not write.
- `find(item, at)`: reads the item's own key through `areyto_kit::KeyReader`; one candidate keyed by it,
  confidence 100, when its EXIF has anything `Shot` reads; none otherwise.
- `read(item, key, at)`: a `key` other than the item's own is `bad_value`. The record: the facets as `fields`; the
  `taken` time, source `metadata:exif`; and, when the EXIF has latitude and longitude, a place: reason `taken_at`, a
  point geometry with altitude, `accuracy_m` from `GPSHPositioningError`, `via` `exif`.

## `shot`

```rust
pub const MAX_READ: u64 = 64 * 1024 * 1024;
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shot {
    pub taken: Option<(Timestamp, Option<String>)>,   // UTC, and the offset as written ("-04:00")
    pub point: Option<(f64, f64, Option<f64>)>,        // latitude, longitude (degrees), altitude (m)
    pub accuracy_m: Option<f64>,
    pub camera: Option<String>, pub lens: Option<String>,
    pub focal_mm: Option<f64>, pub aperture: Option<f64>, pub iso: Option<u32>,
    pub size: Option<(u32, u32)>,
}
impl Shot { pub fn is_empty(&self) -> bool; }
pub fn read(reader: impl Read + Seek) -> Result<Option<Shot>, ProviderError>;
```

- `read`: `None` when the picture has no EXIF; `bad_value` when it is not a picture `kamadak-exif` reads or its EXIF
  is malformed; `refused` when no EXIF turns up in the first `MAX_READ` bytes (a TIFF-based RAW is read until it
  does); a read error keeps its meaning.
- `taken`: `DateTimeOriginal`, else `DateTimeDigitized`, with its sub-seconds, less its `OffsetTime*` when present.
  Without an offset the time is read as UTC and the zone is `None`.
- `point`: `GPSLatitude` and `GPSLongitude` as degrees, minutes and seconds, negative for `S` and `W`; dropped when
  out of range. Altitude is negative when `GPSAltitudeRef` is 1. `accuracy_m` only with a point.
- `camera`: `Model` alone when it starts with the first word of `Make` (case ignored), else `"<Make> <Model>"`, or
  whichever exists. Text fields are trimmed of NULs and spaces; empty ones are `None`.

## Gotchas

- A camera that writes no offset leaves the time as its local clock read as UTC: hours off, never days.
- Thumbnails, XMP sidecars and RAW decoding are not here yet.
