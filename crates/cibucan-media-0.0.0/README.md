# cibucan-media

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.89%2B-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/cibucan/test.yml)](https://github.com/Boriken-Dev/cibucan/actions/workflows/test.yml)

Media on top of [cibucan](../cibucan)'s flows: formats, limits, the forms of decoded pictures and sound with typed
views over a unit, and the byte session an engine of whole streams implements. A video engine, a picture resizer, a
document renderer or a capture rewriter each says what it can do on this machine now. A client says what it can play,
the engines say what they can do, and the planner answers every way the client can have an item, best first.

## Features

- **`ByteConverter` and the session kind `cibucan_media_session`**: `abilities()` (what this engine can do here, now,
  with the devices that proved themselves), `open(spec)` (one conversion as a session: bytes in, bytes out, end of
  input, a poll with a timeout, close) and `notices()`. The kit's `ByteStep` offers it as the core's step kind.
- **Forms and typed views**: `picture.frame` and `sound.samples`, described once per flow; a `PictureView` over a
  unit's planes, checked once.
- **Subtitles as what shows** (`cues`): a unit is the whole screen from its time on, plain text with italics or
  PNG pictures placed on a canvas, or nothing, which clears it.
- **Formats are MIME types with parameters**, as text (`video/mp2t; codecs="avc1,mp4a.40.2"`, `image/png`); patterns
  (`image/*`) stand for a whole top-level type.
- **Open limits**: named whole numbers, the well-known ones constants (`max_width`, `max_height`, `max_edge`,
  `max_rate_kbps`, `max_frame_rate`, `max_channels`, `max_sample_rate`, `quality`). A limit nobody knows is refused
  by its name, never ignored. A `Range` on the item's own axis (`time`, `units`, `bytes`) says which part is wanted.
- **The planner**: pure, and only the differences. `original`, `container` or `converted`, each with what comes out
  and what changes, named one by one. The original is always in the answer.
- **Hardware as abilities**: each ability lists the devices it would run on, software or hardware, what each decodes
  and encodes and how many conversions it runs at once.
- **A device that fails part of the way** can be replaced without ending the output: a session asks for its input
  again from a time (`readiness::AGAIN`), for a host that can give it.
- **For outlets**: the names of a rendition's facts (`facts`), and what a list of media is written with (`outlets`).
  A list says of pictures that each piece can be read whole from its beginning only where the host states it
  (`whole_start`).
- `testing` (feature): the contract suite any engine runs, a mock engine of streams and one of pictures.

## Installation

```toml
[dependencies]
cibucan-media = { git = "https://github.com/Boriken-Dev/cibucan" }
```

## Quick start

```rust
use cibucan_media::limits::{self, property};
use cibucan_media::models::{Abilities, Media};
use cibucan_media::plan::{Accept, Request, plan, route};
use cibucan_media::Limits;

let request = Request {
    input: Media {
        format: "video/x-matroska; codecs=\"avc1,mp4a.40.2\"".to_string(),
        properties: Limits::new().with(property::HEIGHT, 1080),
    },
    accepts: vec![Accept {
        format: "video/mp2t; codecs=\"avc1,mp4a.40.2\"".to_string(),
        limits: Limits::new().with(limits::MAX_HEIGHT, 1080),
    }],
    limits: Limits::new(),
    engines: Vec::<Abilities>::new(),
};
let ways = plan(&request).expect("a plan");
// With no engine at hand the original is all there is, marked as not taken by the client.
assert_eq!(ways[0].route, route::ORIGINAL);
assert!(!ways[0].accepted);
```

## API overview

| item | what |
| --- | --- |
| `ByteConverter`, `Session`, `readiness` | the engine's trait, the session kind and what `poll` answers |
| `forms` | `PictureDescription`, `PictureLayout`, `PictureView`, `SoundDescription`, `SoundLayout` |
| `edges` | an engine's abilities as the core's edges, and an opened edge back as a `Spec` |
| `models` | `Abilities`, `Ability`, `Device`, `Cost`, `Spec`, `StreamSpec`, `Media`, `SessionInfo`, `Notice` |
| `formats` | `Format` (a MIME type read), well-known formats and codec names |
| `limits` | `Limits`, `Range`, the well-known limit names and the properties they measure |
| `plan` | `plan(&Request) -> Vec<Way>`, `chain(&Request)` through several engines |
| `error` | the refusals an engine answers with |
| `facts` | the names of `Rendition::facts`, `Track::kind` and `Track::facts`, and how to read them |
| `outlets` | path-safe ids, strict piece names, queries, times, which renditions go together and are cut alike |
| `testing` | `suite::converter`, `mocks::{MockStreams, MockPictures}`, `drive` |

The shipped `AGENTS.md` beside this file is the full reference.

## Development

```bash
cargo test -p cibucan-media --all-features
```

## License

MPL-2.0.
