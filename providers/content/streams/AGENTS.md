# `areyto-content-streams` — API header

Header-file-style reference for the `areyto-content-streams` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

What the video and audio providers plan and make in pieces: the body of their `areyto_output` and the page of their
content types. It is a library only; the providers that depend on it are what a node loads.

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
  handed on and sound alone are always made with `software`.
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

## What is remembered

The index of the item's file, through `Lent::remember` under `stream-index-1`: its container, size, duration and the
times it can be begun at, or that it has none. One that does not read is read from the file again. A source that could
not be read is not remembered.

## Testing (`testing`, feature `testing`)

```rust
pub const APART_MS: u64 = 500;
pub struct Film { pub picture: Option<&'static str> /* Matroska codec */, pub sounds: Vec<(&'static str, u64)>,
                  pub keys_ms: Vec<u64>, pub duration_ms: u64, pub past_ms: u64, pub mark: u8, pub avc_profile: u8 }
impl Film { pub fn common(duration_ms: u64) -> Film;           // H.264 1080p with 5.1 AC-3
            pub fn on_the_grid(picture: Option<&'static str>, sound: &'static str, duration_ms: u64) -> Film;
            pub fn times(&self) -> Vec<u64>; pub fn matroska(&self) -> Vec<u8>; }
pub fn begun(stream: &[u8], picture: bool) -> Vec<u64>;       // the times begun in a transport stream `Films` made
pub struct Films;                                             // `cibucan::Step`, provider id `test_films`
```

`Films` hands on the blocks of a film `Film::matroska` made, whatever it is asked to encode, and refuses one not said
to be whole.
