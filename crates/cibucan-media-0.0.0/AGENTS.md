# cibucan-media — API header

Media on top of the core `cibucan`: formats as MIME types, open limits, the forms of decoded pictures and sound with
typed views over a unit, a byte session kind for engines that convert whole streams, and a pure planner of every way
a client can have an item. `unsafe` is forbidden. Feature `testing`: the contract suite and two mock engines.

The step kind is the core's `cibucan_converter`. An engine of byte sessions implements `ByteConverter` (a plain trait
here) and offers it through the kit's `ByteStep`, which answers the core's `Step` with one edge per ability.

## Kinds

```rust
// a plain trait: offered as the core's Step through cibucan_kit::ByteStep
pub trait ByteConverter: Send + Sync {
    fn abilities(&self) -> Result<Abilities, ProviderError>;          // what it can do here, now
    fn open(&self, spec: Spec) -> Result<Object<dyn Session>, ProviderError>;
    fn notices(&self) -> Result<Vec<Notice>, ProviderError> { Ok(vec![]) }
    fn needs(&self) -> Vec<cibucan::Need> { vec![] }                // a program it starts, a library
}
// object kind "cibucan_media_session"
pub trait Session: Send {
    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError>; // readiness bits
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError>;
    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError>;
    fn end_input(&mut self) -> Result<(), ProviderError>;   // no more input; output finishes
    fn info(&mut self) -> Result<SessionInfo, ProviderError>;
    fn close(&mut self) -> Result<(), ProviderError>;       // ends now
    fn again(&mut self, begins_at: u64) -> Result<(), ProviderError>; // default: unsupported
    fn signal(&mut self, signal: Object<dyn cibucan::kinds::Signal>) -> Result<bool, ProviderError>; // default: false
}
pub mod readiness { READABLE = 1, WRITABLE = 2, ENDED = 4, AGAIN = 8 }
pub const KINDS: &[Describe];               // for kind_document: include/cibucan-media.kinds.json
```

`AGAIN`: the session wants its input again from `SessionInfo::again` (a `Range` on the item's clock); the host calls
`again(start)` and writes from there. Only a session whose spec said `StreamSpec::input_again` asks.

`signal`: the host gives a signal once, before the first `poll`; a session that answers `true` tells it whenever
readiness may have changed, and the host then polls with a zero timeout and waits on its own condition. A session
that answers `false` (the default) is waited on in `poll`. The slot changed the session table's hash: an engine built
before it is refused at load.

## Models

- `Abilities { engine, abilities: Vec<Ability>, failed: Vec<DeviceFailure>, why: Option<String> }`: `why` is set
  exactly when `abilities` is empty.
- `Ability { from, to, limits: Vec<String>, options: Option<Value>, seek, streaming, lossless, devices, cost }`.
  `from` may be a pattern (`video/*`); codecs in `to` are what it writes; a lossless ability listing none keeps the
  input's.
- `Device { id, name, kind, decodes, encodes, at_once }`, `kind` in `device_kind` (`software`, `hardware`).
- `DeviceFailure { device, tried, reason }`, `Cost { cpu, ratio = 1.0, latency_ms }`.
- `Spec { from, to, limits, range: Option<Range>, device, options, stream: Option<StreamSpec> }`.
- `Spec::from`, and `Media::format` of a planner's input, may be `video/*` or `audio/*`: an item whose container is not
  known, for an engine whose ability takes that pattern to find out. `Spec::to` is never one.
- `StreamSpec { input: StreamInfo, keep_clock, starts_at_ms, fragment_ms, deinterlace, keep_size, picture, picture_track,
  sound_track, every_sound, downmix, input_again, whole, clock_keyframes }`; `StreamInfo { width, height, rate_kbps, frame_rate, interlaced,
  has_picture }`.
  `starts_at_ms` is the time of the input's first picture, one a decoder can begin at (of its first sound where it has
  none); with `keep_clock` that picture is shown there, and an input whose times say so already is not moved.
  `keep_size`: every picture is given the size of the first, also in a container that could say a new one.
  `clock_keyframes`: with `keep_clock` and `starts_at_ms`, the keyframes of an encoded picture are the first picture of
  every two seconds of the item's clock whatever codec the input's is in. Not said, one encoded in the codec it is in may
  keep the input's own. An engine that does it says so in `SessionInfo::clock_keyframes`, asked for or not; one that does
  not know the word leaves that unsaid.
- `Media { format, properties: Limits }`, `SessionInfo { output: Media, device, again: Option<Range>, clock_keyframes }`,
  `Notice { component, version, license, text }`.
- `seek`: `none`, `by_input`, `by_time`, `by_units`. `downmix::STEREO` is ITU-R BS.775.

## Formats and limits

- `formats::Format::parse(text)`, `with_codecs(essence, families)`, `essence()`, `top()`, `codecs()`,
  `codecs_or_implied()`, `covers(&Format)`, `covers_essence(&str)`; `Display` writes it back. Codec families follow
  FFmpeg's names (`formats::codec::H264 = "h264"`); `family_of("avc1.640028") == "h264"`, `tag_of("h264") == "avc1"`,
  `medium_of`, `implied_codec`. Well-known essences in `formats::known`.
- `limits::Limits` (a sorted map of names to `u64`): `new`, `with`, `get`, `set`, `remove`, `names`, `tightest`.
  Well-known names: `MAX_WIDTH`, `MAX_HEIGHT`, `MAX_EDGE`, `MAX_RATE_KBPS`, `MAX_FRAME_RATE` (thousandths),
  `MAX_CHANNELS`, `MAX_SAMPLE_RATE`, `QUALITY` (1 to 100); `measure(name)` says which `property` and medium.
- `Range { axis, start, end }`, `axis` in `limits::axis` (`time` in ms, `units`, `bytes`). **Two clocks**: a
  `Range`'s `time` is in milliseconds, on the item's clock, for a host; a unit's `start`, `order` and `length` are
  places in its flow's `time_base`, exact. `TimeBase::millis(place)` gives the millisecond a place falls in, and
  `place(ms)` the first place at or after a millisecond, both in exact integers: places counted in the time base
  never drift (44.1 kHz sound and 59.94 pictures a second are tested over two hours), milliseconds added up a unit at
  a time would.
- `check_limits(&Ability, &Spec)`: `bad value` naming the first limit the ability does not hold. `unknown_limit`.
- `ability_for(&[Ability], &Spec) -> Option<&Ability>`.
- `error::{unsupported, not_found, bad_value, busy, gone, internal, is_unsupported, is_busy}`, and
  `error::{CLOCK_WENT_BACK, clock_went_back, is_clock_went_back}` (the core's).

## Forms and views

- Forms: `forms::PICTURE = "picture.frame"`, `SAMPLES = "sound.samples"`, `PACKETS = "media.packets"`,
  `CUES = "text.cues"` (below); the core's `bytes` form carries `type` (a format's essence), `top` and `format`.
- `PictureDescription { width, height, layout, frame_rate, interlaced, surface, time_base, detail, matrix, range,
  primaries, transfer, visible, pixel_aspect, rotation, alpha, device, readers, held, fences }` (`to_map`, `of`);
  layouts `RGBA8`, `BGRA8`, `RGB8`, `LUMA8`, `YUV420P`, `YUV422P`, `YUV444P`, `NV12`, and in 16-bit little-endian
  words `P010` (10 bits high, as `NV12`) and
  `YUV420P10`, `YUV422P10`, `YUV444P10` (10 bits low); each layout's planes, the fewest bytes of a row and the rows, are
  `PictureLayout::plane(at)`, a part's `stride` being at least the row. Every optional field absent means "not stated",
  and nothing here or in an engine guesses it. A picture on a device names its `surface` (`d3d11`, see `surface`): its
  unit holds no plane the processor reads. `width` and `height` are of the picture as handed on, from its first pixel; a
  surface may itself be larger, which its own object says.
  - `matrix`, `range`, `primaries`, `transfer`: open names, with constants in `colour::{matrix, range, primaries,
    transfer}`: BT.601 of 625 and 525 lines, BT.709, BT.2020 (and constant luminance), sRGB, PQ, HLG, Display P3,
    linear, RGB; `range::{FULL, LIMITED}`: a layout says nothing of the range, and has no second name for full. A step converting to RGB uses what is stated, and when nothing is, an
    option of the host's.
  - `visible: Visible { left, top, width, height }`: the part shown when smaller than the picture (a texture padded
    to whole blocks).
  - `pixel_aspect: PixelAspect { width, height }` (a pixel's shape); `rotation` (degrees clockwise whoever shows it
    still has to turn it: 0 once a step or the device does).
  - `alpha::{NONE, STRAIGHT, PREMULTIPLIED}`; `layout::OPAQUE`: a device's private format, read by no planes.
  - `device` (as the surface kind says it; different text is another device), `readers` (`surface::reader::{SHADER,
    VIDEO_PROCESSOR, DECODER}`), `held` (how many units a receiver may hold at once), `fences` (`surface::fence`
    names, which a unit's `fence_kind` counts from 1; absent: ask `Unit::ready`).
- Pictures and sound are described as standing alone (the core's `property::ALONE`), so a live chain may drop them;
  packets only when `PacketDescription::alone` says each one does (a codec of pictures coded by themselves).
- `property::{WIDTH, HEIGHT, LAYOUT, BIT_RATE}`; an encoder's `BIT_RATE` may be held anew while it runs
  (`Run::hold`). `request::KEY_FRAME = "media.key_frame"` (`Run::ask`): the next coded picture stands by itself;
  asked of an encoder by a host, or of what feeds it by a decoder that lost its place.
- `TimeBase { num, den }` (`of`, `NANOSECONDS`): what a unit's `start`, `order` and `length` count, said once per flow.
- `PictureDetail { kind, interlaced, top_first, repeat, damaged, reserved, duration }`, 16 bytes, `of(bytes)` and
  `write(bytes)`; named `detail::PICTURE` (`media.picture.v1`) in a flow's description. `damaged` 1: its decoder says
  part of it is made up; 0 says nothing. A decoder that knows says so, or leaves the picture out and flags the next
  `GAP`.
- `PacketDescription { codec, medium, time_base, setup, track, width, height, layout, frame_rate, sample_rate,
  channels, bit_rate, language, title, forced, hearing_impaired, default, alone, framing, length_size, matrix, range,
  primaries, transfer, pixel_aspect, rotation }` (`to_map`, `of`):
  one coded track of a container; `setup` is the codec's extradata; `title`, `forced`, `hearing_impaired` and
  `default` are said of subtitle tracks. `framing` (H.264, HEVC): `framing::ANNEX_B`
  (start codes) or `framing::LENGTH` (each unit after its length of `length_size` bytes, setup in `avcC` or `hvcC`
  form); `framing::of_setup(codec, setup)` tells it where the setup decides it. The colour fields as a picture's.
- `PictureLayout::of(&Map)` checks a description once per flow; then `view(&Unit) -> Result<Option<PictureView>>`
  checks only that the unit's parts are long enough. `PictureView::{width, height, plane(at), row(at, y)}`.
- `SoundDescription { sample_rate, channels, bytes, planar, format, time_base, speakers }` (`to_map`, `of`).
  `format`: `sample::{U8, S16, S24, S24_LOW, S32, S64, F32, F64}`, little-endian, absent an integer of `bytes`.
  `speakers`: where each channel is heard, in order (`speaker::{FRONT_LEFT = "FL", …}`); absent, one is mono, two are
  left then right, more is not stated. `time_base` absent: a place counts frames of samples. `planar`: a part a
  channel, four at most. `SoundLayout::of(&Map)` refuses what cannot hold (a format of other `bytes`, speakers of
  another number); `frames(&Unit)`.
- **Settled**: `PacketDescription`'s and `SoundDescription`'s names, as written into a flow's map, are settled: a host
  of another language may copy them as text. A field may be added, optional and absent meaning "not stated"; none is
  renamed, removed or given another meaning. `PictureDescription` is settled the same way.

## Subtitles (`cues`, form `text.cues`)

A unit is the **whole screen** of subtitles from its `start` on: every line or picture that shows then, or nothing,
which clears it. Whoever draws it, or arrives at a time, needs the last screen at or before that time.

- `start` and `order` are places in the flow's `time_base`; `length` is how long the screen is known to hold, 0 until
  the next. Where an end is known another screen follows at it (cleared, or with what stays), so reading lengths and
  reading screens alone agree; that screen comes once the input showed nothing comes before it.
- Part 0 is a `CueScreen` in guatiao's wire encoding (`CueScreen::of(&Unit)`; `guatiao_wire_decode` from another
  language), a map by field names:
  `CueScreen { canvas: Option<CueCanvas { width, height }>, lines: Vec<CueLine { spans: Vec<CueSpan { text, italic }>
  }>, pictures: Vec<CuePicture { x, y, width, height, forced, png }>, time_out: Option<u64> }`. An absent key is not
  known; `lines` and `pictures` are both empty when the screen is cleared.
- **Text** is plain characters, a list of lines, italics a flag on a span. **Not markup**: it may hold `<`, `&`,
  braces and backslashes, so escape it before writing HTML or anything of the kind. No control characters; any other
  Unicode, invisible and direction-changing ones included. Text has no canvas and no place.
- **Pictures** are PNG with a palette of up to 256 RGBA colours, at `x`, `y` in pixels of the canvas, within it;
  scale the canvas to where the video is shown. `forced`: shown also to a viewer who asked for none.
- `time_out`: how long after `start` the screen may be taken down when nothing replaced it (a broadcast's guard
  against silence), not an end to wait for.
- `CueDescription { time_base, codec, content, track, language, title, forced, hearing_impaired, default }`
  (`to_map`, `of`), `content` `"text"` or `"pictures"` (`cues::content`). Screens are said to stand alone.
- A unit flagged `GAP` says something was passed over before it.
- **Begun at a time** (an input sliced there, a channel joined), a track does not say what already shows: nothing is
  given until its next screen. A host that needs the screen of a time begins some seconds before it.

## Surfaces and fences (`surface`)

One entry a kind, `surface::Kind { name, object, offset, holding, device, fences, readiness, held, shares, shown,
target, proved }`: the exact object and what `offset` means, who holds the reference and how a receiver keeps it longer, how
the device is said, its fence kinds or that readiness is asked, how many units may be held, whether units share, and
whether they are shown rather than read. `KINDS`, `kind(name)`.

- `D3D11` (`d3d11`): `ID3D11Texture2D*` and the array index; the device is the adapter's LUID (`luid(high, low)`):
  equal text is the same adapter, not the same `ID3D11Device`. Both sides hold `ID3D11Multithread::Enter`/`Leave`
  around a sequence on the immediate context. `readers` says whether a shader or the video processor may read it. To
  have the textures on its own device, an application opens the run with a `Target` of kind `target::D3D11_DEVICE`
  (`Step::open_to`), where the step takes one.
- `CVPIXELBUFFER`, `AHARDWAREBUFFER`: defined by their platforms' documentation, not proved here.
- `MEDIACODEC_OUTPUT`: the unit holds a codec's output buffer index; `Unit::present` renders it on the surface the run
  was opened with (`Step::open_to`, a `Target` of kind `target::ANATIVEWINDOW` held for the run); given back
  unshown it is dropped; with the window gone, showing hands the unit back and the run goes on; after the run
  stopped or was flushed, harmless. Never shared nor copied: the planner refuses a tee over it. Not proved here.
- `fence::{D3D11 = "d3d11.fence", SYNC_FILE = "android.sync_file"}`. A shared handle (a surface opened by another
  process) is for later, and not here.

A unit is given back only when its receiver's reads have finished, those queued on a device included: the producer
writes its next picture into that surface.

Every unit is given back by its drop, from any thread, also by a receiver that does not know the kind's name; the
core's mock device proves that, and showing, from other threads.

## Facts of an outlet's renditions (`facts`)

Names in `Rendition::facts` and `Track::facts`, numbers unsigned: `WIDTH`, `HEIGHT`, `FRAME_RATE` (thousandths),
`CHANNELS`, `SAMPLE_RATE` (the limits' properties), `BIT_RATE` (the average, bits a second), `PEAK_BIT_RATE`,
`LANGUAGE` (BCP 47), `TITLE`, `DEFAULT` (a yes), `WHOLE_START` (`"whole_start"`, a yes, of a rendition or its track
of pictures: every piece can be read whole from its own beginning, with no picture dropped). `Track::kind` is `kind::{PICTURE, SOUND, TEXT}`. Readers:
`number(&Map, name)`, `text` (none when empty), `yes`. A rendition's format says its codecs (`codecs=`).

## What outlets share (`outlets`)

- `essence(format)`, `codecs(format)`, `holds(&Rendition, kind)`, `number_of` / `text_of` / `yes_of` (the rendition,
  else its first track of the kind), `rates(&Rendition) -> Rates { average, peak }` (several tracks are not summed).
- `whole_start(&Rendition)`: whether a list may claim each piece is read whole from its beginning (pictures: only
  with `WHOLE_START`; anything else: yes).
- `offered(&Item, takes) -> Vec<Offered { rendition, sound, text }>`: those listed by themselves with what `beside`
  names; `renditions(&offered)`: each once. `Cuts`: pieces by rendition id.
- Names: `folder(id)` (letters, digits, `-`; every other byte `_xx`), `File::{Start, Piece(n), Part(n, k)}`,
  `file_name`, `read_file` (only what is written), `split(name)`, `read_number`, `extension(essence)`, `has_start`.
- Text: `query(item, own)` (`?a&b`, percent-encoded), `seconds(ms)` (`1.500`), `moment(unix_ms)` (ISO 8601, UTC).
- Pieces: `since_jump`, `making_jumped`, `cut_alike(a, b)` (piece starts match within `SAME_MS` over the time both
  list).

## Edges from abilities

`edges::edges_of(&Abilities, needs)` gives one core `Edge` per ability (`ability{at}`): it takes `bytes` whose `type`
is one of the ability's (or whose `top` is the pattern's), gives `bytes` of the target format, keeps input 0's
description and obeys the ability's limits as `at_most`. `spec_of(&Open, &Abilities)` turns an opened edge back into a
`Spec`; the stream's settings travel in `options["stream"]` (`options_of`), the format to make, of those the edge's
covers, in `options["to"]`, and the device in `options["device"]`.

A host that loaded an engine as a plugin has edges only: `abilities_of(&Edges) -> Abilities` reads them back at their
own places (not the devices, nor the codecs an input may have), for `plan`; `open_of(ability, &Spec) -> Open` opens the
way it chose.

## Planner

`plan(&Request) -> Result<Vec<Way>, PlanError>` with `Request { input: Media, accepts: Vec<Accept>, limits, engines:
Vec<Abilities> }` and `Accept { format, limits }`. Pure: the same request gives the same ways. The original is always
in the answer (`route::ORIGINAL`), marked `accepted` or not; then repackaged (`route::CONTAINER`) and converted
(`route::CONVERTED`) ways. A limit the item meets changes nothing. Order: accepted first, then fewest changes, lossless,
the client's liking, hardware over software for the same output, cost. `Way { route, accepted, output, changes, engine,
ability, device, hardware, lossless, cost, spec }`; `first_conversion(&[Way])`, `describe(&Way)`.

Each converted way is confirmed by the core's planner over the ability's edge. `chain(&Request) -> Result<(usize,
cibucan::Plan), cibucan::NoWay>` asks the core's planner for a chain through several engines or abilities, for the
first format the client accepts that can be had (its index in `accepts`).

## Testing (feature `testing`)

- `testing::drive(&mut dyn Session, input, within) -> Result<Vec<u8>, String>`.
- `testing::suite::converter(&dyn ByteConverter, &Case) -> Report`; `Case { spec, input, within }`; `Report::{is_ok,
  failures, broke, assert_ok}`; `UNKNOWN_LIMIT`; `refuses_limit(&ProviderError, name)`.
- `testing::mocks::MockStreams` (streams, with a software and a hardware device), `MockPictures` (pictures to PGM,
  its own limit `MAX_BYTES`), `Copying::new(output, device, room)`, `Picture`, `pixmap(w, h)`.
