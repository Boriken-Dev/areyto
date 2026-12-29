# areyto-content-video

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_video/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Videos as areyto items: movies, episodes placed in their seasons and series, and other videos, told apart by
their names, with their tracks, codecs, languages and length read from the container.
Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Names**: release names read by [hunch](https://crates.io/crates/hunch) (`Film Title (2010)`, `Show S01E02`,
  `Show.1x02`, `Show - 12`), with guards for what it gets wrong: a title ending in a year in parentheses is a
  movie whatever numbers it holds (`Blade Runner 2049 (2017)`), and a date's day is no episode number.
- **Extras**: what is in a film's or a series' `Extras`, `Featurettes`, `Trailers` or alike is a video titled by its
  name, never a film or an episode, so it is not looked up as one. So are a file named after what it came with
  (`Film (2010)-trailer.mov`, `-featurette`, `-behindthescenes`, ...) and a clip in `Specials`, beside the episodes of
  season 0 kept there.
- **Places**: an episode is placed at its season of a `series` and its episode of a `season`, or at its episode
  of the series when numbered across it; a file holding several episodes is placed at each.
- **Parts**: subtitles named after a video (`Film (2010).srt`, `Film (2010).en.forced.srt`) are its parts, and
  the first of several discs (`-cd1`, `.part1`) claims the others.
- **Containers**: Matroska and WebM read through matroska-demuxer, MP4 and QuickTime through mp4-atom from the
  `moov` box, passing over the media data however large; AVI (OpenDML's files too) from its header list; MPEG
  program streams (`.mpg`, `.vob`, MPEG-1's system streams among them) from their first bytes and their two ends;
  MPEG-TS recognised. Each track's kind, codec, language, default and forced flags, size or channels, and the
  video's length.
- **Damaged files**: what stands whole is read. A Matroska film cut short in its media or its index, or naming no
  writer, keeps its tracks and length; an MP4's text that is not UTF-8 is mended; the scan says what was not read,
  and for a file cut short the length it says and the length it has. Damaged tracks or a damaged movie box are
  still a failure.
- **Codec strings**: each track's `codecs` parameter as a browser compares it (`avc1.640028`, `hvc1.2.4.L153.B0`,
  `av01.0.08M.10`, `mp4a.40.2`), with its profile, level, bit depth and interlacing, read from the codec private
  data; the real codec behind Matroska's `V_MS/VFW/FOURCC` and `A_MS/ACM`.
- **Chapters as navigation**: a Matroska file's chapters and an MP4's chapter list, each an entry of the shape's
  table of contents with its title and time; a person may make a part of a run of them.

## Installation

areyto loads the `plugin/` library beside this crate. To use the content type in Rust:

```toml
[dependencies]
areyto-content-video = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_content_video::{kind, parse, parts};

let episode = parse("Show/Season 1/Show S01E02.mkv");
assert_eq!((episode.kind, episode.season, episode.episodes.as_slice()), (kind::EPISODE, Some(1), &[2][..]));

let movie = parse("Blade Runner 2049 (2017).mkv");
assert_eq!((movie.kind, movie.year), (kind::MOVIE, Some(2017)));

let siblings = ["Film (2010).en.srt".to_string(), "Film (2010).nfo".to_string()];
assert_eq!(parts("Film (2010).mkv", &siblings), ["Film (2010).en.srt"]);
```

## API overview

| item | what |
| --- | --- |
| `Video` | the content type `video` (a Guatiao provider): kinds `movie`, `episode`, `season`, `series`, `video` |
| `parse`, `Name` | what a video's path says: kind, title, year, season, episodes, date, disc |
| `parts` | the siblings that belong to a video: subtitles and further discs |
| `sniff`, `Container`, `Streams` | a container by its first bytes, and what it says |
| `kind`, `EXTENSIONS`, `SUBTITLE_EXTENSIONS`, `MAX_MOOV` | the item kinds, names and limits it knows |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-video
```

The tests build their Matroska, MP4, AVI and program-stream files as they run; names are checked against
`tests/vectors/names.json`.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
