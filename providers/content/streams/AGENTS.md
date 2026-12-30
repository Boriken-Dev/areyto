# `areyto-content-streams` — API header

Header-file-style reference for the `areyto-content-streams` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

What the video and audio providers plan and make in pieces: the body of their `areyto_output` and the page of their
content types; and, in `cues` and `stills`, the bodies of the video provider's subtitle and still outputs. It is a library only; the providers
that depend on it are what a node loads.

| Flag | Adds | Default |
| --- | --- | --- |
| `testing` | `areyto_content_streams::testing`: films and an engine for tests | off |

MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (its `Reader`), `cibucan`, `cibucan-kit`, `cibucan-media` and
`sha2`. No `unsafe`.

## Settings

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]   // unknown keys refused
pub struct Settings { pub device: Option<String>, pub sizes: Vec<Size> }
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]            // unknown keys refused
pub struct Size { pub name: String, pub height: u32, pub rate_kbps: u64 }
impl Settings { pub fn in_order(self) -> Result<Self, ProviderError>; }
```

- `device`: where pictures are encoded: `software`, an engine's device id, or none for the engine's choice. A picture
  handed on and sound alone are always made with `software`. Where no engine has hardware that encodes H.264 (or
  `device` is `software`), a picture whose longer side is over 1920 is encoded with 1920 at most; as it is, it is still
  handed on.
- `sizes`: smaller sizes a film is offered in beside its own. `in_order` sorts them largest first; `bad_value` for a
  name that is empty, repeated or holds a control character, and for a zero `height` or `rate_kbps`. Call it when the
  provider is built.

## Functions

```rust
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo;
pub fn offers(content_type: &str, settings: &Settings, item: OutputItem, ask: OutputAsk, lent: Object<dyn Lent>)
    -> Result<Offers, ProviderError>;
pub fn listing(content_type: &str, settings: &Settings, item: OutputItem, key: &str, lent: Object<dyn Lent>)
    -> Result<Object<dyn cibucan::outlet::Listing>, ProviderError>;
pub fn make(content_type: &str, settings: &Settings, item: OutputItem, piece: (&str /* key */, &str /* rendition */,
    u64 /* first */), lent: Object<dyn Lent>, wake: Object<dyn cibucan::Signal>)
    -> Result<Object<dyn Making>, ProviderError>;
pub fn page(item: PageItem) -> Page;
```

- `describe`: gives `video/mp2t`; limits `max_width`, `max_height`, `max_edge`, `max_rate_kbps`, `max_frame_rate`,
  `max_channels`; tracks `picture`, `sound`, `text`; no options.
- `offers`: nothing for another content type, or an item that is not a stream with a picture or a sound track. The
  item as it is is judged in `original` (its chosen tracks' codecs, what it measures, whether a take plays it within
  the limits, and in `differs` why not). A track the item lacks is `bad_value`. `prefer` changes nothing here.
- What is offered, in order: nothing converted (another container), the sound converted to AAC, the picture to H.264,
  both; each held to what is asked only where it is encoded. With takes, only what one plays. The same content encoded
  again, for a client that plays its kind but not as the item has it, only when nothing before it is taken. With no
  takes, every offer but that last one, none marked `played`.
- Every offer is given in pieces through the outlet `cibucan_hls`, in MPEG transport streams with their codecs
  stated, sound inside each rendition. One whose size and rate are the item's own also lists the smaller `sizes` the
  client plays, as `variants`, the smallest first. `seek` is `time`; `varies` is false. A piece can stand in for the same numbered piece from another making.
- A program stream or an AVI is read into the engine as `video/*`, which the engine looks into: its picture is always
  encoded, on the two-second grid (the engine is told of an H.264 one as of MPEG-4, or it would take key frames where
  the file has them), and its sound handed on where a segment carries it. An AVI with no index is not offered.
- An item said to run more than 30 days has no length to plan by: nothing is converted from it, and its subtitles
  take no length from its file either.
- `why` says in words why there is none: nothing known of its tracks, a codec not converted here, no converter, the
  engines still being asked (`Lent::engines` answered busy), no outlet, a file that cannot be begun part of the way
  through, an unknown duration.
- A key is `<recipe>.<one|sizes|sizes-LINES>.<16 hex digits>`, the digits over the item, the outlet, the plan and the
  settings. With `ask.key` set, only that offer is answered, and none for a key this function would not write now.
  `listing` and `make` answer `not_found` for such a key.
- `listing`: every piece of every rendition. A picture handed on is cut on its key frames, what is encoded every 2 s;
  an end under 40 ms is counted in the piece before.
- `make`: the pieces of `rendition` from `first` on, pulled from a run of the lent engine. A picture handed on is
  begun a segment early, so the sound of the first one is read.
- `page`: badges (resolution, codec, HDR, sound and channels, bit depth and rate of sound alone), then sections File,
  `Picture N`, `Sound N`, `Subtitles N` and `External subtitles` from the files beside the item.

## Program streams and AVI (`program`, `avi`)

The readers the video provider's probe and these outputs share, each bounded and reading a file's ends, never the
whole of it.

```rust
// program
pub const PROBE_BYTES: u64 = 4 * 1024 * 1024;  pub const HEAD_BYTES: usize = 4 * 1024;
pub const MAX_STREAMS: usize = 64;             pub const TICKS_PER_MS: u64 = 90;    pub const H264_TYPE: u8 = 0x1b;
pub const ORDER_BYTES: u64 = 4 * 1024 * 1024;  // how far `begin` keeps sound tracks in the file's order
pub enum Kind { Video, Audio, Subtitle }
pub struct Lpcm { pub channels: u32, pub rate: u32, pub bits: u32 }
pub struct Elementary { pub id: u8, pub sub: Option<u8>, pub kind: Kind, pub stream_type: Option<u8>,
                        pub lpcm: Option<Lpcm>, pub head: Vec<u8> }
pub struct Head { pub mpeg1: bool, pub streams: Vec<Elementary>, pub clock: u64, pub first: Option<u64>,
                  pub picture: Option<u64>, pub steady: bool }
pub struct Timing { pub origin: u64, pub picture: Option<u8>, pub h264: bool, pub sounds: Vec<(u8, Option<u8>)> }
pub fn sniff(head: &[u8]) -> bool;
pub fn head<R: Read + Seek>(file: &mut R) -> io::Result<Head>;   // Head::timing(&self) -> Timing
pub fn length_ms<R: Read + Seek>(file: &mut R, size: u64, head: &Head, picture_ticks: u64) -> io::Result<Option<u64>>;
pub fn begin<R: Read + Seek>(file: R, size: u64, timing: &Timing, at_ms: u64) -> io::Result<(Begun<R>, u64)>;
// avi
pub const MAX_HEADER: u64 = 4 * 1024 * 1024;   pub const MAX_CHUNKS: usize = 4096;  pub const MAX_STREAMS: usize = 64;
pub const MAX_INDEX: u64 = 64 * 1024 * 1024;   pub const MAX_PARTS: usize = 4096;
pub struct Stream { pub kind: [u8; 4], pub handler: [u8; 4], pub format: Vec<u8>, pub scale: u32, pub rate: u32,
                    pub start: u32, pub length: u32, pub sample_size: u32, pub name: Option<String>, .. }
impl Stream { pub fn millis(&self, units: u64) -> u64; }
pub struct Avi { pub streams: Vec<Stream>, pub frame_us: u32, pub frames: u32, pub size: (u32, u32),
                 pub all_frames: Option<u32>, pub title: Option<String>, .. }
impl Avi { pub fn duration_ms(&self) -> Option<u64>; }
pub fn header<R: Read + Seek>(file: &mut R) -> Result<Avi, ProviderError>;      // nothing past where the media begin
pub fn indexed<R: Read + Seek>(file: &mut R, avi: &Avi) -> io::Result<bool>;
pub fn begin<R: Read + Seek>(file: R, avi: &Avi, at_ms: u64) -> io::Result<(Begun<R>, u64)>;
```

- `begin` of either reads from a place a decoder can begin at, about a second before `at_ms` or earlier, and answers
  the time on the item's clock of what is shown first; the whole file, at 0, when there is no such place. A program
  stream's is a pack whose picture has a sequence header (H.264: a sequence parameter set), found by the packs' clock
  by halving. A packet's time is that of the first picture beginning in it, so a picture that shares its packet with
  the end of the group before is timed from the next stamped one of its own group, by their temporal references; the
  item's clock begins with the file's first such picture. In a reading's first bytes a sound track's packets wait until
  the tracks before it have appeared, since a demuxer numbers tracks as they appear (for its first `ORDER_BYTES`
  alone). The reading's first picture packet is written anew to begin at that sequence header and carry that
  picture's time, and the picture packets before it are left out. An AVI's is a key frame its index (`idx1`, or OpenDML's) names; the reading is a header list of the file's
  own followed by the chunks from there, with the sound chunks of that moment.
- `length_ms` answers none for a clock that goes back: it looks at the first and the last bytes and at places between,
  so a restart inside a part shorter than the way between two places may not be seen.

## A Matroska file cut short or damaged (`matroska`)

```rust
pub struct Short { pub said: u64, pub has: u64 }        // at the crate's root; `Display`: "the file is cut short: ..."
// matroska
pub const MAX_EBML_HEADER: u64;  pub const MAX_ELEMENTS: usize = 65_536;  pub const MAX_SEEKS: usize = 256;
pub const MAX_SEEK_HEAD: u64;    pub const MAX_INFO: u64 = 1 MiB;         pub const MAX_TRACKS: u64 = 16 MiB;
pub const MAX_CHAPTERS: u64 = 16 MiB;  pub const MAX_CUES: u64 = 16 MiB;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted { pub chapters: bool, pub cues: bool, pub clusters: bool }
pub struct View<R>;                                     // Read + Seek; `short() -> Option<Short>`
pub fn short<R: Read + Seek>(file: &mut R) -> io::Result<Option<Short>>;
pub fn view<R: Read + Seek>(file: R, wanted: Wanted) -> Result<View<R>, ProviderError>;
```

- `view` presents the intact parts of a file as one file: the EBML header, a segment of unknown size holding a seek
  head, `Info` written anew (clock, length, title made UTF-8, empty writers' names), `Tracks` and `Chapters` as they
  are, the cue points that name a cluster the file holds, then the file's bytes from its first cluster (one empty
  cluster without `clusters`). `matroska-demuxer` and the slicer read it where they refuse the file. Only the headers
  at the top of the segment are walked, and no cluster is read.
- `bad_value` (naming why, and the shortfall) for a file whose `Info` or `Tracks` do not stand whole; chapters that do
  not are left out.
- The outputs use it for a Matroska file that is shorter than it says or that the slicer refuses. A film cut in its
  media plays up to where it ends: a making past the end fails in words ("it ended at ..."), after the pieces it
  made. One cut before its cues is only offered with its picture encoded.

## Subtitles a stretch at a time (`cues`)

```rust
pub const FORMAT: &str = "application/vnd.areyto.cues";   // a unit's bytes
pub const UNIT_MS: u64 = 30_000;                           // a unit's length; the last is shorter
pub struct Shown { pub at_ms: u64, pub end_ms: Option<u64>, pub screen: cibucan_media::cues::CueScreen }
pub struct Stretch { pub from_ms: u64, pub to_ms: u64, pub screens: Vec<Shown> }   // ToValue, FromValue, Schema
impl Stretch { pub fn of(bytes: &[u8]) -> Option<Stretch>; }
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo;   // accompanies, gives FORMAT
pub fn offers(content_type: &str, item: OutputItem, ask: OutputAsk, lent: Object<dyn Lent>)
    -> Result<Offers, ProviderError>;
pub fn open(content_type: &str, item: OutputItem, wanted: Wanted, lent: Object<dyn Lent>)
    -> Result<Object<dyn ByteStream>, ProviderError>;
```

- **The bytes** of `FORMAT` are a `Stretch` as a map in guatiao's wire encoding. It holds what shows from `from_ms` to
  `to_ms` of the film's clock and stands alone: before its first screen nothing shows, and from a screen's `at_ms` on
  that screen does, until the next one or its `end_ms`. The first may begin before `from_ms` (it was showing already),
  and is then in the stretch before as well. A screen with no line and no picture clears. No screens: nothing is said.
  A `screen` is `{canvas?: {width, height}, lines: [{spans: [{text, italic}]}], pictures: [{x, y, width, height,
  forced, png}]}`; `canvas` is what the pictures' places are of. Texts are data, never markup.
- **Offers**: one for each subtitle track of an item that is a stream, those inside the film first, then those in files
  beside it (`Offer::beside`), each `given` by unit, `seek` `units`, with `units` = its length over `UNIT_MS`, rounded
  up. `played` when a take matches `FORMAT`. Measures: `track` (from 0 among the film's subtitle tracks; none for a
  file), `language`, `name`, `forced`, `hearing_impaired`, `default` (each only when so), `content` (`text` or
  `pictures`, where the codec tells). A file's language and marks are read from its name, as `page` reads them.
- **No offer**, said in `why`: a codec the engine does not list, VobSub in files of its own, a film that cannot be
  read part of the way through (tracks inside it, AVI's and program streams' among them), an unknown length, no engine
  with the edges `split` and `cues`.
- **A key** is `t<track>.<16 hex>` or `f.<16 hex>`, over the item, the track or file name and the codec. `open` answers
  `not_found` for a key that is no offer of the item and for a unit it does not have, `bad_value` without a unit.
- **How a unit is read**: `cibucan_kit::slice::between` from 10 s before the stretch to 5 s after it, into the edges
  `split`, `cues` with `text_track`, until a screen past the stretch comes. A screen shown more than 10 s before a
  stretch and not said again may be missing from it. A file beside the film is read whole.
- **Bounds**, each a refusal in words: 16 MiB a file beside the film; 32 MiB and 10000 screens a unit; 100000 screens
  read for one; an engine silent for 40 s, or 120 s in all; a time more than 60 s outside the film. A line holds at
  most 2000 characters, a screen 100 lines of 100 spans.
- A packet the engine cannot decode is passed over, so a track of nothing it can read gives units with no screens.
- A unit is remembered (`Lent::remember`) under `cues-1/<key>/<unit>`, a file's with its digest, and recalled before
  any engine is asked for. A node's refusal of a run (`busy`) is passed on as it is.

## One picture (`stills`)

```rust
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo;   // accompanies, gives image/jpeg, selectors: time
pub fn offers(content_type: &str, item: OutputItem, ask: OutputAsk, lent: Object<dyn Lent>)
    -> Result<Offers, ProviderError>;
pub fn open(content_type: &str, item: OutputItem, wanted: Wanted, lent: Object<dyn Lent>)
    -> Result<Object<dyn ByteStream>, ProviderError>;
```

- One offer, one unit: the first picture of the film, or of `OutputAsk::selector` (`time`; another kind is
  `unsupported`), that is not blank, looked for in the first 10 s and not past the slice; with none there, the first of
  the slice. `max_edge` is its longer side: 512 when not said, 2048 at most, never enlarged. A slice from past the film's
  end is `bad_value`.
- It needs an engine with the edges `split`, `decode`, `filter.picture` and `still.image/jpeg`. The film is read from the
  key frame before the slice until the engine has its picture; one with no way in is read from its beginning, for a slice
  in its first minute only. Nothing is remembered: who asks keeps the picture.
- A key is `<from>.<until>.<edge>.<16 hex>`; `open` answers `not_found` for one that is none of the item's.

## What is remembered

The index of the item's file, through `Lent::remember` under `stream-index-2`: its container, size, duration and the
times it can be begun at, whether it is read from its parts, or that it has none. One that does not read is read from the file again. A source that could
not be read is not remembered.

## Testing (`testing`, feature `testing`)

```rust
pub const APART_MS: u64 = 500;
pub struct Film { pub picture: Option<&'static str> /* Matroska codec */, pub sounds: Vec<(&'static str, u64)>,
                  pub keys_ms: Vec<u64>, pub duration_ms: u64, pub past_ms: u64, pub mark: u8, pub avc_profile: u8,
                  pub said: Vec<Said> /* subtitle tracks */ }
pub struct Said { pub codec: &'static str /* Matroska codec */, pub cues: Vec<(u64 /* at */, u64 /* lasts */, String)> }
pub enum Fault { None, Silent, Endless, Absurd }
pub struct Cued(pub Fault);                                    // `cibucan::Step`, provider id `test_cues`
impl Film { pub fn common(duration_ms: u64) -> Film;           // H.264 1080p with 5.1 AC-3
            pub fn on_the_grid(picture: Option<&'static str>, sound: &'static str, duration_ms: u64) -> Film;
            pub fn times(&self) -> Vec<u64>; pub fn matroska(&self) -> Vec<u8>; }
pub fn begun(stream: &[u8], picture: bool) -> Vec<u64>;       // the times begun in a transport stream `Films` made
pub struct Films;                                             // `cibucan::Step`, provider id `test_films`
```

`Films` hands on the blocks of a film `Film::matroska` made, whatever it is asked to encode, and refuses one not said
to be whole. `Cued` has the edges `split` and `cues` and gives the screens of such a film's text tracks; its faults are
an engine that answers nothing, one that gives screens without end and one whose times are nonsense.
