# `areyto-content-pictures` — API header

Header-file-style reference for the `areyto-content-pictures` crate: every public item with its signature, contract
and gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (its `thumbnail` and `picture`),
`kamadak-exif` 0.6 (imported as `exif`), and `cibucan` and `cibucan-media` (the forms of what a lent decoder takes and
gives; no decoder). No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads; it exports the three providers
`Pictures`, `Exif` and `PictureOutput`.

## Constants and sniffing

```rust
pub const ID: &str = "pictures";
pub const EXIF_ID: &str = "exif";
pub const OUTPUT_ID: &str = "pictures";
pub mod kind { PHOTO = "photo", PHOTO_STACK = "photo_stack" }
pub mod facet { CAMERA = "camera", LENS = "lens", FOCAL_LENGTH = "focal_length", APERTURE = "aperture", ISO = "iso" }
pub mod format {
    TIFF = "image/tiff", WEBP = "image/webp", HEIC = "image/heic", AVIF = "image/avif", GIF = "image/gif",
    ARW = "image/x-sony-arw", NEF = "image/x-nikon-nef", CR2 = "image/x-canon-cr2", CR3 = "image/x-canon-cr3",
    DNG = "image/x-adobe-dng", RAF = "image/x-fuji-raf", ORF = "image/x-olympus-orf", RW2 = "image/x-panasonic-rw2",
    PEF = "image/x-pentax-pef", SRW = "image/x-samsung-srw",
    RAW = "image/x-dcraw",                        // a raw whose maker is none of these
    RAWS: [&str; 11], ALL: [&str; 18],            // every raw; every picture, JPEG and PNG included
    pub fn title(format: &str) -> &'static str;   // "Sony raw (ARW)", "HEIC", ...
}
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

- `sniff`: `formats::JPEG` (`FF D8 FF`), `formats::PNG`, `format::WEBP` (`RIFF....WEBP`), `format::GIF` (`GIF87a`,
  `GIF89a`), and for an ISO box file (`ftyp` at 4) `format::AVIF` (brands `avif`, `avis`), `format::HEIC` (`heic`,
  `heix`, `heim`, `heis`, `mif1`, `msf1`) or `format::CR3` (`crx `). A file that begins as a TIFF is the raw its own
  marks say, where they lie in `head`: CR2's, a DNG version, else its maker where it holds a sensor's data; else
  `format::TIFF`. RAF, ORF and RW2 by their own first bytes. Anything else, an MP4 included, is `None`.

## The content type (`Pictures`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_pictures`, kind ContentType
pub struct Pictures;
```

- `describe`: item kinds `photo` (shape `static`, `single`; card `square`; parent `photo_stack`) and `photo_stack`
  (`static`, `container`); the five facets (`focal_length` in `mm`, `aperture` in `f`); `format::ALL`;
  `*.<ext>` name hints for every extension; `records`: the `photo` table (`Photo::declaration`). The catalog keeps
  `width` and `height` as columns and each `x-facet` field as that facet's value of the picture.
- `recognise`: a probe whose head `sniff` knows is a `photo`, confidence 90, with the photo shape; otherwise
  `not_mine`. The file's extension names the raw where its bytes say a TIFF, or a raw, and no more. When a sibling has the same stem and a different extension from `EXTENSIONS` (case ignored), the photo
  is grouped: `GroupKey { kind: photo_stack, key: "<folder>/<stem>", title: <stem> }`.
- `probe`: the photo shape; a time `taken` (below), source `type:pictures`; and in `own` one `photo` row: width and
  height from `PixelXDimension` and `PixelYDimension`, camera, lens (text), focal length, aperture (numbers), ISO
  (integer), each present when the EXIF has it. No facts and no facets of its own. A picture without EXIF answers the
  shape alone. Errors as `shot::read`.
- **What is drawn of a file**, by its bytes and not by the format it is catalogued with. A JPEG, PNG, WebP, GIF or TIFF:
  itself. A raw: the largest JPEG its directories name (tags 0x201 and 0x202, a strip coded as JPEG, `SubIFDs`, RW2's
  0x002E, RAF's header), at most 64 MiB, turned once: as the raw's Orientation says, else as the JPEG's own does. The
  sensor's data is never developed. A HEIC: `PictureOutput` alone. AVIF and CR3: nothing.
- `thumbnail(stream, edge)`: that, no larger than `edge`. `unsupported`, in words, for a raw with no JPEG, a HEIC, AVIF
  and CR3: a node then asks the item's outputs. `thumbnail_formats`: all but AVIF and CR3.
- `unit` (`unit_formats`: all but HEIC, AVIF and CR3): unit 0 alone, the picture as it is when no `edge` is asked and
  `takes` holds its type (a raw's JPEG when it needs no turn), else fitted (`areyto_kit::picture`); one past
  `MAX_PICTURE` bytes is `refused`.
- `icon`: the symbol of the item's kind.

## The output (`PictureOutput`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_output_pictures`, kind Output
pub struct PictureOutput;
```

- `describe`: id `pictures`; takes `format::ALL`, gives JPEG, PNG and WebP; measures and limits `max_edge`, `max_width`
  and `max_height`, in pixels.
- `offers`: the original is `played` when its format is taken and it is within the limits; then nothing else is offered.
  Else one offer, given by `units` with `units` 1, `converted`, key `<jpeg|png|webp>-<longer side>`: at the size the
  limits leave, 8192 at most, never enlarged; JPEG first, PNG first where it can be transparent. What cannot be drawn
  has no offer and a `why`.
- `open`: unit 0 of such a key, made once: kept under `picture-1/<key>` in parts of 4 MiB.
- **HEIC** (`hvc1` pictures alone or in a `grid`, in `mdat` or `idat`, `meta` before or after): each tile goes to the
  step the node lends that decodes HEVC packets into memory, and is added into the small picture as it comes back; the
  picture is never held at its size. The small picture inside is used alone where it is large enough, of the same
  proportions and turned alike. `irot`, `imir` and `clap` are done in the file's order. An ICC profile goes along
  unchanged; without one, Display P3 and BT.2020 (`nclx`) are turned into sRGB. How the samples are coded is what the
  picture's or its first tile's `nclx` says, else the HEVC stream, else BT.601 in full range. No such step: the `why`
  says no converter on this node decodes it. The step busy: `busy`.
- Refused in words: HDR colours (PQ, HLG), over 512 million pixels, 10,000 tiles or 128 million pixels in one tile, a
  description over 16 MiB, a property said to be essential that it does not know, tiles that are not HEVC.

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
  is malformed; of a RAF, an ORF and an RW2 what their JPEG or their directories say, of a CR3 `None`; `refused` when no EXIF turns up in the first `MAX_READ` bytes (a TIFF-based RAW is read until it
  does); a read error keeps its meaning.
- `taken`: `DateTimeOriginal`, else `DateTimeDigitized`, with its sub-seconds, less its `OffsetTime*` when present.
  Without an offset the time is read as UTC and the zone is `None`.
- `point`: `GPSLatitude` and `GPSLongitude` as degrees, minutes and seconds, negative for `S` and `W`; dropped when
  out of range. Altitude is negative when `GPSAltitudeRef` is 1. `accuracy_m` only with a point.
- `camera`: `Model` alone when it starts with the first word of `Make` (case ignored), else `"<Make> <Model>"`, or
  whichever exists. Text fields are trimmed of NULs and spaces; empty ones are `None`.

## Gotchas

- A camera that writes no offset leaves the time as its local clock read as UTC: hours off, never days.
- XMP sidecars are not here yet, nor is a sensor's own data developed: a raw is what its camera made of it, often
  smaller than the sensor (1616 by 1080 in many Sony files).
- A catalog filled before the raws had names calls them TIFF until the next scan: what is drawn does not depend on it.
