# cibucan-hls

[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/LICENSE)

HLS for [cibucan](../cibucan): an outlet that writes the playlists of an item and says what each name below its address
is. It opens no socket and holds no piece: the host lists its pieces, makes them and sends them.

## Features

- **Whole items**: media playlists with `EXT-X-PLAYLIST-TYPE:VOD` and `EXT-X-ENDLIST`, every piece listed, made or
  not, each of the length it has. MPEG transport stream and fragmented MP4 pieces.
- **Several renditions**: a master playlist, with `EXT-X-MEDIA` groups for the sound and WebVTT text that play beside
  the pictures, and `BANDWIDTH`, `CODECS`, `RESOLUTION` and `FRAME-RATE` from what the renditions say. Nothing is made
  up: what is not said is left out, and a list of several variants needs a bit rate of each.
- **Independent segments**: said of pictures only where the host states `whole_start`, that every piece is read whole
  from its own beginning.
- **Live items**: a window of pieces, dated; a clock that began again, and how many such breaks have left the list
  where the host counts them; a list that ended.
- **Parts**: `EXT-X-PART`, `EXT-X-PRELOAD-HINT`, `EXT-X-SERVER-CONTROL`, `EXT-X-RENDITION-REPORT` and the blocking
  reload of `_HLS_msn` and `_HLS_part`.
- **Strict names**: only a name it wrote is a playlist or a piece; every other is missing.

## Use

Behind a host, load the plugin library (`plugin/`): it offers `cibucan_hls`, of the core's outlet kind. Without one,
the lists are plain functions over the same models:

| function | gives |
| --- | --- |
| `listed(item)` | the renditions the playlists name |
| `master(item)` | the master playlist |
| `playlist(item, rendition_id, cuts)` | a rendition's media playlist, from the pieces of every listed one |

## Names

| name | what |
| --- | --- |
| `index.m3u8` | the entry: the master playlist, or the media playlist of an item's only rendition |
| `<rendition>/index.m3u8` | a rendition's media playlist, where there are several |
| `<rendition>/start.mp4` | what every piece of fragmented MP4 needs first |
| `<rendition>/seg-<number>.<ts, m4s or vtt>` | a piece |
| `<rendition>/part-<number>-<part>.<extension>` | a part of a piece |

`<rendition>` is the rendition's id with every byte but ASCII letters, digits and `-` written `_xx`. Every name is
written with the item's query and then the rendition's own.

## License

MPL-2.0.
