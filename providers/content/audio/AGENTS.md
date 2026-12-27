# `areyto-content-audio` — API header

Header-file-style reference for the `areyto-content-audio` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (its `thumbnail`) and `lofty` 0.26 (no default features:
ID3v2 frames compressed with zlib are not read). No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_content_audio::Audio,
areyto_content_audio::StreamOutput)`. It also depends on `areyto-content-streams`, which plans and makes pieces.

## The type (`Audio`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_audio`, kind ContentType
pub struct Audio;
pub const ID: &str = "audio";
pub const EXTENSIONS: &[&str];   // flac mp3 m4a m4b ogg oga opus wav
pub mod kind { TRACK = "track", ALBUM = "album", AUDIOBOOK = "audiobook" }
pub mod facet { ALBUM = "album" }
pub mod format { FLAC = "audio/flac", MPEG = "audio/mpeg", MP4 = "audio/mp4", VORBIS = "audio/ogg",
                 OPUS = "audio/opus", WAV = "audio/wav" }
pub enum Container { Flac, Mpeg, Mp4 { book: bool }, Vorbis, Opus, Wav }   // Copy, Eq; format() -> &str
pub fn sniff(head: &[u8]) -> Option<Container>;
pub fn sheet_names(name: &str) -> Vec<String>;   // "<stem>.cue", "<name>.cue"
pub const FILE_RECORD: &str = "file";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct AudioFile {
    pub format: String,                  // the container's MIME type
    pub bitrate_kbps: Option<u32>,
    pub track: Option<u32>,              // the tag's track number
    pub title: Option<String>, pub artist: Option<String>,   // x-facet title, people
    pub album: Option<String>, pub genre: Option<String>,    // x-facet album, genre
    pub year: Option<u32>,               // x-facet year
}
impl AudioFile { pub fn declaration() -> Result<RecordDecl, ProviderError>; }   // table `file`, one row a file, version 1
```

- `describe`: kinds `track`, `album` (card `square`), and `audiobook` (card `portrait`), all
  `recorded`, `stream`, clock `media`; each declares a `time` selector (examples `0-180000`, `180000-`).
  Facet `album` (text). The six formats; name hints `*.<ext>` for `EXTENSIONS`. `records`: the `file` table
  (`AudioFile::declaration`); the catalog keeps `format`, `bitrate_kbps` and `track` as columns and each `x-facet`
  field as that facet's value of the item. `reader_version` 4: an MP3 is found past padding after its tag; the
  codec is named.
- `sniff`: `fLaC`; `ID3`, or a frame sync `0xFF 0xE?` whose layer bits are not 0 (ADTS AAC is not claimed); `ftyp`
  at 4 with brand `M4A `/`M4P ` (`book: false`) or `M4B ` (`book: true`), any other brand is a video's; `OggS`
  whose first packet is `OpusHead` or `\x01vorbis` (other Ogg streams are not claimed); `RIFF` … `WAVE`.
- `recognise`: with a head, only what `sniff` names (confidence 90); with no head, a name in `EXTENSIONS`
  (confidence 60). Kind `album` when a sibling is one of `sheet_names(name)` (case ignored) or a FLAC head holds a
  cue sheet, else `audiobook` for an M4B (brand or extension), else `track`. No group, positions or hints.
- `probe`: FLAC: its blocks (`flac::read`), the comment's sheet's tracks when it reads, else the block's, as
  `areyto_kit::cue::parts` of kind `track`. MP4: its chapter list (`mp4::chapters`) as the shape's `toc` through
  `areyto_kit::chapters::toc`, no parts. Then `lofty` (cover art not read; a file whose first bytes said MPEG that lofty's guess
  cannot read is read again as MPEG): one audio track with `sample_rate` and `channels`, its codec (`flac`, `mp3`,
  `vorbis`, `opus`, a WAV's by its format tag, an MP4's by its sample entry and AAC object type) with detail `codecs`
  (`mp4a.40.2`, `flac`, `opus`) and `bit_depth` when known, and the
  length; and one `file` row in `own`: `format`, `bitrate_kbps`, and from the primary tag, else the first, `track`,
  `title`, `artist` (the `people` facet), `album`, `genre` and `year`. No facts and no facets of its own: the
  length, sample rate and channels are the shape's. Parts by `type:audio`. What lofty cannot read is `bad_value`.
- `check_selector`: a `time` selector of a `track`, `album` or `audiobook`, normalised; anything else `bad_value`.
  `select` is the default (`unsupported`): a part plays by its time.
- `thumbnail(stream, edge)`: the file read by `lofty` as `probe` reads it, cover art included; of the pictures in all
  its tags (ID3v2 `APIC`, a FLAC's `PICTURE` blocks, MP4 `covr`, Vorbis comments), the first front cover, else the
  first picture, through `areyto_kit::thumbnail::fit`. `not_found` when its tags hold none; `bad_value` for what is
  not audio it reads or a picture that does not decode. `describe` says `thumbnails`.

## FLAC (`flac`)

```rust
pub struct Meta { pub sample_rate: Option<u32>, pub cue_text: Option<String>, pub cue_block: Vec<cue::Track> }
impl Meta { pub fn has_cue(&self) -> bool; pub fn tracks(&self) -> Vec<cue::Track>; }
pub fn read<R: Read + Seek>(reader: &mut R) -> Result<Meta, ProviderError>;
```

- `read`: `bad_value` unless it starts `fLaC`; then at most 1024 blocks until the last: `STREAMINFO`'s sample rate,
  the first `CUESHEET=` comment, and a `CUESHEET` block's tracks, each from its offset plus its index 1, in ms at
  the sample rate (the lead-out, 170 or 255, skipped; none without a sample rate). Other blocks are passed over by
  seeking. A file ending inside its blocks (a head of it) answers what came before.
- `tracks`: the comment's sheet's first file with tracks, when it parses; else the block's (titled `Track <n>` as
  parts).

## MP4 (`mp4`)

`pub const MAX_MOOV: u64 = 64 MiB; pub fn chapters<R: Read + Seek>(reader: &mut R) -> Result<Vec<Chapter>,
ProviderError>`: passes over top-level boxes by seeking (at most 4096) to `moov`, reads it whole (`refused` over
`MAX_MOOV`), and answers `udta/chpl`'s entries (version 0 or 1; start in 100 ns units, as ms; title up to 255 bytes);
none without one.

## Gotchas

- The kind is decided from the first 64 KiB: a FLAC whose cue sheet comes after a large picture block is a `track`
  with `track` parts all the same.
- A cue sheet both inside the file and beside it gives one set of tracks, the type's: the core keeps a slice once.

## The output (`StreamOutput`)

```rust
#[derive(Debug, Default, Provider)]   // Guatiao provider id `areyto_output_audio`, kind Output, config = Settings
pub struct StreamOutput(/* areyto_content_streams::Settings */);
impl TryFrom<areyto_content_streams::Settings> for StreamOutput { type Error = ProviderError; }
```

- "Audio in pieces": takes `audio/*` items of this type, gives MPEG transport stream pieces through the outlet
  `cibucan_hls`. It implements `describe`, `offers`, `listing` and `make`, never `open`, by
  `areyto-content-streams`, whose header says what is offered and what the settings are.
- `Audio::page` of the content type lay out the file, its tracks and its badges.

