# cibucan-hls — API header

An HLS outlet of the core's `Outlet` kind, and the playlists as plain functions. `unsafe` is forbidden; it depends on
`cibucan` and `cibucan-media`.

```rust
pub const ENTRY: &str = "index.m3u8";
pub const FORMAT: &str = "application/vnd.apple.mpegurl";
pub const ALSO: [&str; 2];                                     // application/x-mpegURL, audio/mpegurl
pub const TAKES: [&str; 4];                                    // video/mp2t, video/mp4, audio/mp4, text/vtt
pub struct HlsOutlet;                                          // Provider of Outlet, id "cibucan_hls"; Default
pub fn listed(item: &Item) -> Vec<&Rendition>;                 // chosen among first, then those beside them
pub fn master(item: &Item) -> Result<String, ProviderError>;
pub fn playlist(item: &Item, id: &str, cuts: &Cuts) -> Option<String>;  // cuts: of every listed rendition
```

`Cuts` is `cibucan_media::outlets::Cuts`, pieces by rendition id. The names of facts are `cibucan_media::facts`.

## What a host gives

- A rendition's `format` carries `codecs=` for `CODECS`; its `facts` or tracks carry rates, sizes and languages.
- `whole_start` (of a rendition of pictures or its picture track) where every piece is read whole from its own
  beginning, with no picture dropped.
- Sound and text apart from the pictures are renditions of their own, named in the picture rendition's `beside`.
- A live item: `zero_unix_ms` for dates; `part_ms` for parts; `Making` for the piece being made; `jumps` once a
  piece that began the clock again is listed no more.
- `Answer::Later` is held by the host until that piece or part is listed, and the same is asked again. The host says
  itself when it has waited long enough.

## Answers

- An item with nothing in a format it takes, or several variants and one without a bit rate: unsupported. Any option:
  bad value.
- A name it did not write, a piece that is not listed, and a blocking reload that asks what no player of this
  playlist could know of (a part with no piece, a piece more than one past the next): missing. HLS has a server refuse
  such a request; the outlet kind has no answer that says so.

## Choices

- `EXT-X-INDEPENDENT-SEGMENTS` is in a media playlist of pictures only with `whole_start`, and in none where a
  piece's first part does not begin. Without pictures (sound, text) it needs no `whole_start`.
- `BANDWIDTH` is the peak of the variant with the largest of what plays beside it; where only an average is known it
  stands there. `AVERAGE-BANDWIDTH` is written only when the variant and its sound all say one.
- `RESOLUTION` is written for every variant of pictures or for none.
- `TARGETDURATION` is the longest of every listed rendition's pieces, `even_ms`, `longest_ms` and the piece being made, so
  that all playlists of an item say one. The format has it never change: a live host states `longest_ms`, or it comes
  down when the longest piece leaves the list.
- A rendition's pieces cut alike with others are dated from the earliest of their zeros. Pieces from before the last
  jump of the clock have no date: only the newest zero is known.
- A live playlist says `EXT-X-DISCONTINUITY-SEQUENCE` from `Pieces::jumps` when that is over 0. A host that does not
  count leaves it unsaid, and RFC 8216 (6.2.2) wants it of a live list that a discontinuity has left.
