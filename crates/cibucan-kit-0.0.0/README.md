# cibucan-kit

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.89%2B-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/cibucan/test.yml)](https://github.com/Boriken-Dev/cibucan/actions/workflows/test.yml)

What a converter engine of [`cibucan`](https://github.com/Boriken-Dev/cibucan) and the host that runs it
share, so that neither writes it twice.

## Features

- **Sessions over what does the work**: `ProcessSession` (a child process: what is written goes to its standard
  input, its standard output is read back, dropping it kills and reaps it), `PipedSession` (work on a thread between
  two pipes) and `ReaderSession` (anything that reads). Each is bounded by its reader: output nobody reads stops the
  work.
- **`ByteStep`**: an engine of byte sessions (`cibucan_media::ByteConverter`) offered as the core's step, an edge
  per ability, its sessions run as flows of pooled units.
- **`Fallback`**: a conversion that goes on when what runs it fails, on the next device and then the processor, from
  the same place a decoder can begin at.
- **Following an output** (`track`, `mpegts`, `mp4`, `fmp4`): whole packets or fragments out, the tables or opening
  boxes a joiner needs first, the places it can be cut and their times; a fragmented MP4 taken apart by track.
- **`segment`**: an output cut on the two-second clock of the item, so outputs begun at different times or sizes are
  cut at the same pictures, and a whole item's segments can be listed before anything is converted; or cut at the
  places a file's own pictures can be begun at, when they are handed on.
- **`slice`**: a Matroska or MP4 file read as a valid stream from a time (an MP4 as a fragmented one), with the time
  it begins at; and every time it can be begun at, read from the file's index alone.

## Installation

```toml
[dependencies]
cibucan-kit = { git = "https://github.com/Boriken-Dev/cibucan" }
```

## Quick start

```rust
use cibucan_kit::segment::{self, Cutter};

// A whole item of 95 seconds is 48 segments, the last one second long, whatever converts it.
let listed = segment::segments_of(95_000);
assert_eq!(listed.len(), 48);
assert_eq!(listed[47], (94_000, 1_000));
// A converted transport stream is cut on that clock as it arrives.
let mut cutter = Cutter::for_format("video/mp2t").expect("a transport stream is cut");
assert!(cutter.push(&[]).is_empty());
```

## API overview

| item | what |
| --- | --- |
| `ProcessSession`, `PipedSession`, `ReaderSession`, `beside` | sessions over a process, a thread, a reader; a program installed beside this one |
| `Fallback` | a session that goes on on the next candidate |
| `Tracker`, `Tracked`, `Cut` | an output followed by its format |
| `segment::{Cutter, Segment, segments_of, segments_at, stretch, GRID_MS}` | the two-second clock |
| `slice::{open, between, places, matroska, Places, Slice, SliceError}` | a file from a time on, or between two, and the times it can be begun at |
| `mpegts`, `mp4`, `fmp4` | the formats themselves |

The shipped `AGENTS.md` beside this file is the full reference.

## Development

```bash
cargo test -p cibucan-kit
```

## License

MPL-2.0.
