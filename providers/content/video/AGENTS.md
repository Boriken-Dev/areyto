# `areyto-content-video` — API header

Header-file-style reference for the `areyto-content-video` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `hunch` 2.1 (without its command line),
`matroska-demuxer` 0.8 and `mp4-atom` 0.17. No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_content_video::Video,
areyto_content_video::StreamOutput, areyto_content_video::CueOutput,
areyto_content_video::StillOutput)`. It also depends on `areyto-content-streams`,
which plans and makes pieces and reads subtitles.

## Constants

```rust
pub const ID: &str = "video";
pub const EXTENSIONS: &[&str];           // mkv webm mp4 m4v mov avi ts m2ts mts wmv mpg mpeg flv ogv 3gp vob
pub const SUBTITLE_EXTENSIONS: &[&str];  // srt ass ssa vtt sub idx sup
pub const MAX_MOOV: u64 = 64 * 1024 * 1024;
pub mod kind { MOVIE = "movie", EPISODE = "episode", SEASON = "season", SERIES = "series", VIDEO = "video",
               }
pub const FILE_RECORD: &str = "file";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct VideoFile { pub format: String, pub width: Option<u64>, pub height: Option<u64>, pub duration_ms: Option<u64> }
impl VideoFile { pub fn declaration() -> Result<RecordDecl, ProviderError>; }   // table `file`, one row a video
```

## Names

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    pub kind: &'static str,            // kind::MOVIE, EPISODE or VIDEO
    pub title: Option<String>,         // the movie's, or the episode's series'
    pub year: Option<i32>,
    pub season: Option<u32>,
    pub episodes: Vec<u32>,            // several for a file holding a run (`S02E10E11`)
    pub episode_title: Option<String>,
    pub date: Option<String>,          // `YYYY-MM-DD`
    pub disc: Option<u32>,
}
pub fn parse(path: &str) -> Name;
pub fn parts(file: &str, siblings: &[String]) -> Vec<String>;
```

- `parse`: `path` is a key with its folders (`Show/Season 1/Show S01E02.mkv`); hunch reads it, then:
  - a file under an extras folder of something (`extras`, `featurettes`, `behind the scenes`, `deleted scenes`, `special
    features`, `interviews`, `trailers`, `bonus`, `samples`, one or many, any case; not the first folder of the key) with no `SxxEyy` or `NxNN` is a `video` titled by its stem, with no year, season or episode;
  - so is a stem ending in `-trailer`, `-sample`, `-featurette`, `-behindthescenes`, `-deleted`, `-deletedscene`,
    `-interview`, `-scene` or `-short` (any case, `SxxEyy` or not), and `trailer` alone in a folder;
  - a file stem that is exactly `Title (YYYY)`, after any disc suffix or tags in square brackets (`Film (2010) [1080p]`), with no `SxxEyy` or `NxNN`, is a movie with
    that title and year, whatever hunch read in the title (`Blade Runner 2049 (2017)` is no S20E49);
  - a file under a `Specials` folder of something is an episode when its name numbers one, a movie when it is
    `Title (YYYY)`, else a `video` titled by its stem like an extra;
  - an episode is one with at least one episode number; with a date and no season, the date's day is not one, so
    `Show.2019.12.25` is a `video` with its date;
  - a movie by hunch needs a title and either a year or more than low confidence; anything else is a `video`.
  - `disc`: a stem ending `-cd2`, `.part1`, ` disc3` (`cd`, `dvd`, `disc`, `disk`, `part`, `pt`, after `-`, `_`,
    `.` or a space, then one or two digits).
- `parts(file, siblings)`: `file` is a bare file name, `siblings` the names beside it. A sibling with a subtitle
  extension whose stem is `file`'s stem, or starts with it and a `.` (`.en.forced`), is a part; when `file` is disc 1,
  the siblings with the same name up to the disc number and the same extension, numbered 2 or more, are parts.
  `file` itself is never its own part. Order is the siblings' order.

## Codec strings (`codecs`)

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Codec { pub name: String, pub codecs: Option<String> /* RFC 6381: avc1.640028 */,
                   pub profile: Option<String>, pub level: Option<String>, pub bit_depth: Option<u32>,
                   pub interlaced: Option<bool>, pub tag: Option<String> /* the FOURCC or format tag */ }
impl Codec { pub fn fill(&self, detail: &mut Map); }   // CODECS, PROFILE, LEVEL, BIT_DEPTH, INTERLACED, `tag`
pub struct HevcConfig { pub profile_space: u8, pub high_tier: bool, pub profile: u8, pub compatibility: [u8; 4],
                        pub constraints: [u8; 6], pub level: u8, pub bit_depth: u8, pub holds_parameter_sets: bool }
pub fn avc(entry: &str, profile: u8, constraints: u8, level: u8, bit_depth: Option<u8>) -> Codec;
pub fn avc_config(avcc: &[u8]) -> Option<Codec>;               // entry avc1
pub fn hevc(config: &HevcConfig, entry: Option<&str>) -> Codec;
pub fn hevc_config(hvcc: &[u8]) -> Option<Codec>;
pub fn av1(profile: u8, level: u8, high_tier: bool, high_bitdepth: bool, twelve_bit: bool) -> Codec;
pub fn av1_config(av1c: &[u8]) -> Option<Codec>;
pub fn vp9(profile: u8, level: u8, depth: u8) -> Codec;
pub fn vp9_private(features: Option<&[u8]>) -> Codec;          // Matroska's CodecPrivate for VP9
pub fn mpeg2_private(sequence: Option<&[u8]>) -> Codec;        // interlaced from the sequence extension
pub fn bitmap_info(header: Option<&[u8]>) -> Codec;            // BITMAPINFOHEADER: name by its FOURCC
pub fn wave_format(header: Option<&[u8]>) -> Codec;            // WAVEFORMATEX(TENSIBLE): name by its tag
pub fn aac(object: u8) -> Codec;                               // mp4a.40.<object>
pub fn aac_config(config: Option<&[u8]>, id: &str) -> Codec;   // AudioSpecificConfig, else the Matroska id's profile
pub fn matroska(id: &str, private: Option<&[u8]>) -> Codec;
```

- HEVC follows ISO/IEC 14496-15 Annex E: the profile space as a letter (none, `A`, `B`, `C`), the compatibility
  flags bit-reversed in hex, the tier `L` or `H` with the level, then the constraint bytes with trailing zero bytes
  dropped. Without a sample entry, `hvc1` when the configuration holds every parameter set, else `hev1`.
- A private data that does not parse leaves the name alone (`codecs` none): nothing is guessed.

## The content type (`Video`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_video`, kind ContentType
pub struct Video;
```

- `describe`: kinds `movie` (card `poster`), `episode` (card `wide`, parent `season`), `season` (parent `series`),
  `series`, `video` (card `wide`); the video kinds are
  `recorded`, `stream`, clock `media`; seasons and series are `static` containers. `movie`, `episode` and `video`
  declare a `time` selector (examples `0-60000`, `60000-`). Formats MKV and MP4; name hints `*.<ext>` for `EXTENSIONS`;
  `records`: the `file` table (`VideoFile::declaration`). `reader_version` 11: a Matroska file cut short or naming no
  writer, and an MP4 with text that is not UTF-8, are read, and what could not be is a warning in `Probed::notices`; a video whose name ends in `-trailer` or alike is a `video`; AVI's and program streams' tracks and lengths are read, and `.vob` is a video's name; tags in square brackets after a film's year are no part of its name; a video in an extras folder, or a clip in `Specials`, is a `video`; a season is within its series; each track's codec string, profile,
  level, bit depth and interlacing are read.
- `recognise`: not mine unless the head is a known container or the extension is in `EXTENSIONS`, and never for
  `m4a`, `m4b`, `m4r`, `mka`, `weba`. Kind from `parse(key)` (the name when the key is empty). Confidence 90 by
  the head, 70 by the name alone, 50 for disc 2 or later (the first disc claims it). An episode with a season is
  grouped in `{season "<series key>/<n>", title "<Title>, season <n>" (season 0: "<Title>, specials"),
  index "<n>"}` and placed `{series <key>, axis season, <n>}` and `{season, axis episode, <e>}` for each episode;
  without a season it is grouped in its series and placed `{series, axis episode, <e>}`. A series key is its
  title's letters and digits, lowercased, words joined by a space, with ` (<year>)` when the year is known. Parts
  from `parts(name, siblings)`. Hints: a movie or video's `title` and `year`; an episode's `series` and its
  episode `title`.
- `probe`: by the first 256 bytes. What stands whole is read, and what could not be is in `notices`. A Matroska or
  WebM file goes to the demuxer by its intact parts (`areyto_content_streams::matroska`), so one cut short in its
  media or index, or with damaged chapters or tags, keeps its tracks and length; damaged `Info` or `Tracks` are
  `bad_value`. An MP4's text that is not UTF-8 (handler and data reference names, chapter titles) is mended, other
  user data that cannot be read is passed over; a cut inside or before `moov` is `bad_value`, after it a notice. A
  file cut short says `the file is cut short: it says it has N bytes and has M`. Matroska or WebM: duration from the segment information (scaled to ms), the
  title, and each video, audio and subtitle track: codec (`codecs::matroska`: a short name for common Matroska
  codec ids such as `hevc`, `opus`, `subrip`, the real one behind `V_MS/VFW/FOURCC` and `A_MS/ACM`; others
  lowercased), detail `language` (BCP 47 when given, never `und`), `name`, `default`, `forced`, `width` and `height`
  or `channels` and `sample_rate`, `frame_rate` from the default duration, `interlaced`, and what `Codec::fill`
  writes. MP4 or QuickTime: the top-level
  boxes are passed over by seeking until `moov` (at most 4096 boxes); duration from `mvhd` (else the longest
  track); tracks by handler `vide`, `soun`, `subt`/`text`/`sbtl`/`clcp`, codec from the first sample entry
  (`h264`, `hevc`, `vp8`, `vp9`, `av1`, `mjpeg`, `aac`, `mp3`, `opus`, `flac`, `ac3`, `eac3`, `tx3g`, `webvtt`, else
  none), detail `language` from `mdhd`, `default` from the track being enabled, `width`/`height` or `channels`,
  and what `Codec::fill` writes from `avcC`, `hvcC`, `av1C`, `vpcC` or the `esds` AAC configuration. AVI and
  program streams: below. MPEG-TS: a stream with no tracks. One `file` row in `own`: `format` (`matroska`, `webm`,
  `mp4`, `quicktime`, `avi`, `mpegts`, `mpegps`), `duration_ms`, the first video track's `width` and `height`. Fact:
  Matroska's or AVI's `title`. No parts; the
  chapters of a Matroska file's first edition that has any (start and end in ns, the first display's string) or
  of an MP4's `moov/udta/chpl` (start in 100 ns units) are the shape's `toc`, as `areyto_kit::chapters::toc` makes
  them.
- `check_selector`: a `time` selector of a `movie`, `episode` or `video`, normalised; anything else `bad_value`.
  `select` is the default (`unsupported`): a part plays by its time.
- Errors: not a known container, or one that does not parse, is `bad_value`; a `moov` over `MAX_MOOV` is
  `refused`; the stream's own errors as `areyto_kit::from_io` maps them.
- **AVI** (`areyto_content_streams::avi`), from the header list alone: a video track by its format's four-character
  code (`codecs::bitmap_info`: `mpeg4` for DIVX, XVID, DX50, FMP4 and kin, `msmpeg4v3` for DIV3 and MP43,
  `msmpeg4v2`, `h264`, `mjpeg`, `mpeg1`, `mpeg2`; H.264's profile and level from the data after the header) with
  `width`, `height`, `frame_rate`; a sound track by its format tag (`codecs::wave_format`: `mp3`, `mp2`, `ac3`,
  `dts`, `pcm`, `aac`, `vorbis`, ...) with `channels`, `sample_rate`; `txts` a subtitle track with no codec; `name`
  from `strn`. Length: the video's frames (OpenDML's `dmlh` count where there is one) at its rate, else the longest
  sound's. Title: `INFO`'s `INAM`.
- **Program streams** (`areyto_content_streams::program`), from the first 4 MiB, in the order the tracks first appear:
  video (`E0`-`EF`) `mpeg1` or `mpeg2` by whether a sequence extension follows the sequence header, `h264` where the
  program stream map says so, with `width`, `height`, `frame_rate`, `aspect` (`4:3`, `16:9`, `2.21:1`, when not the
  pixels' own) and what `Codec::fill` writes; sound (`C0`-`DF`: `mp2`, `mp3`, `mp1`, `aac`; private stream 1: `ac3`,
  `dts`, `pcm`) with `channels`, `sample_rate` (`bit_depth` for LPCM); a DVD's subpictures as `vobsub` subtitles. A
  file with none of these is `bad_value`. Length: from the earliest time stamp to the end of the last, read at the
  file's two ends; none when the clock goes back anywhere it is looked at.

## Containers

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container { Matroska, WebM, Mp4, QuickTime, Avi, MpegTs, MpegPs }
impl Container { pub fn name(self) -> &'static str; pub fn mime(self) -> &'static str; }
pub fn sniff(head: &[u8]) -> Option<Container>;
#[derive(Debug, Clone, Default)]
pub struct Streams { pub tracks: Vec<Track>, pub duration_ms: Option<u64>, pub size: Option<(u64, u64)>,
                     pub title: Option<String>, pub chapters: Vec<areyto_kit::chapters::Chapter>,
                     pub notices: Vec<String> }
```

- `sniff`: EBML magic is Matroska, WebM when the EBML header's DocType says `webm`; `ftyp` at byte 4 is MP4, or
  QuickTime with brand `qt  `; `moov`, `mdat`, `wide` or `free` at byte 4 is QuickTime; `RIFF`…`AVI ` is AVI;
  `0x47` at bytes 0 and 188 is MPEG-TS; a pack header (`00 00 01 BA`), MPEG-1's or MPEG-2's, is a program stream.
  `name` and `mime` of a program stream are `mpegps` and `video/mpeg`.

## Gotchas

- matroska-demuxer reads an element at its declared size, bounded only by the length of what it is given: the probe
  gives it the parts alone, each bounded (`areyto_content_streams::matroska`).
- An MP4 cut in its media is probed, but the slicer refuses it, so it is offered as it is only.
- The core does not yet pass siblings to `recognise`, so parts are found only where a caller fills
  `Probe::siblings`.
- No embedded metadata provider yet: Matroska tags and MP4 `udta` titles are not read as records.

## The outputs (`StreamOutput`, `CueOutput`, `StillOutput`)

```rust
#[derive(Debug, Default, Provider)]   // Guatiao provider id `areyto_output_video`, kind Output, config = Settings
pub struct StreamOutput(/* areyto_content_streams::Settings */);
impl TryFrom<areyto_content_streams::Settings> for StreamOutput { type Error = ProviderError; }
```

- "Video in pieces": takes `video/*` items of this type, gives MPEG transport stream pieces through the outlet
  `cibucan_hls`. It implements `describe`, `offers`, `listing` and `make`, never `open`, by
  `areyto-content-streams`, whose header says what is offered and what the settings are.
- `Video::page` of the content type lay out the file, its tracks and its badges.

```rust
#[derive(Debug, Default, Provider)]   // Guatiao provider id `areyto_output_video_cues`, kind Output, no settings
pub struct CueOutput;
```

- "Video subtitles": takes `video/*` items of this type and gives each subtitle track a unit of 30 s at a time, as
  `application/vnd.areyto.cues`. It accompanies the film and is no way to play it. It implements `describe`, `offers`
  and `open`, by `areyto_content_streams::cues`, whose header says what a unit holds and what is offered. It needs a
  converter engine with the edges `split` and `cues`.

```rust
#[derive(Debug, Default, Provider)]   // Guatiao provider id `areyto_output_video_stills`, kind Output, no settings
pub struct StillOutput;
```

- "Video stills": takes `video/*` items of this type and gives one picture of the film, or of a `time` slice of it such
  as a chapter, as a JPEG: the first that is not blank. It accompanies the film. By `areyto_content_streams::stills`,
  whose header says which picture and what engine it needs.

