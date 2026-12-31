# Extension kinds

Every extension point of areyto is a [Guatiao](https://boriken-dev.github.io/guatiao/) kind declared in the
`areyto-api` crate. An extension implements one or more of them and is loaded at run time; the core holds no content
type of its own. The full reference, with every signature and model, is the
[`areyto_api` Rust documentation](https://boriken-dev.github.io/areyto/rust/areyto_api/index.html).

## The kinds

| kind | what it is | required slots |
| --- | --- | --- |
| `areyto_content_type` | what an item is: its item kinds and their shape, recognising entries by name, its icon; `page` (optional) lays out its details | `describe`, `recognise`, `icon` |
| `areyto_metadata` | reading and writing what is said about an item, at one location: embedded, a sidecar, extended attributes, another catalog (remote), online | `describe`, `find`, `read` |
| `areyto_source` | where bytes live: a disk, an object store, a share, another server | `describe`, `list`, `open` |
| `areyto_vocabulary` | the terms a facet takes, when several types share them or there are too many to describe | `describe`, `terms` |
| `areyto_enricher` | facets added as a job: labels, faces, text, protocols, places | `describe`, `enrich` |
| `areyto_converter` | conversion edges between formats, which the core chains | `describe`, `open` |
| `areyto_output` | what an item is given in: whole, by unit, or in pieces made on demand | `describe`, `offers` |
| `areyto_geocoder` | coordinates to place names | `describe`, `reverse` |
| `areyto_tiles` | map tiles for the map view; `fresh_tile` (optional) says how long a copy stays good | `describe`, `tile` |
| `areyto_play_target` | somewhere an item can be played to: drawn in the app, cast, replayed onto a network, streamed, exported | `describe`, `destinations`, `fit`, `open` |

Eight object kinds carry what crosses during a call: `areyto_byte_stream` and `areyto_byte_sink` (bytes),
`areyto_source_access` (an item's source, lent to a metadata provider), `areyto_enrich_input` (an item, lent to an
enricher), `areyto_play_session` and `areyto_play_events` (a session and what it reports), `areyto_lent` (what a node
lends an output) and `areyto_making` (pieces being made).

## The shape of an item

A content type gives each of its item kinds a default shape, which recognising and probing refine per item. The core
presents and plays any item from its shape alone.

| temporality | means |
| --- | --- |
| `live` | unbounded and happening now |
| `recorded` | bounded, with a duration on a clock |
| `static` | no time of its own |

| structure | means | presented as |
| --- | --- | --- |
| `single` | one thing presented at once | a still: zoom and pan |
| `sequence` | ordered units: pages, frames, slides | a reader, one or two units at a time, in the item's direction |
| `stream` | continuous data on a clock, in tracks | a transport, or rows that follow the clock |
| `container` | an item made of items | a browser |

A comic issue is `static` and a `sequence` of fixed pages read left to right with spreads after the cover; a manga
chapter is the same read right to left; an EPUB book is a `sequence` of reflowable sections; a packet capture is
`recorded` and a `stream` of packets on the wall clock.

A chapter is navigation inside one item, never an item of its own: a book's, a film's or an audiobook's chapters are
the shape's table of contents (a page range, or a time slice), and an entry of the catalog is made of them only by a
person. A content type reports a part only for separate works it identifies inside a file, such as a cue sheet's tracks
or a capture's flows.

A track's `detail` says what a client compares before it plays: `codecs` (the RFC 6381 string, `avc1.640028`,
`hvc1.2.4.L153.B0`, `mp4a.40.2`), `profile`, `level`, `bit_depth`, `interlaced`, `frame_rate`, `width` and `height`
or `channels` and `sample_rate` (the spellings are `areyto_api::shape::detail`).

## Units and playback

An output plugin declares what it takes and what it can give. The node lists an item's original, the outputs'
judgements of it, and their offers at `GET /api/v1/items/{ref}/outputs`. The response includes each output's
title, measures, options schema, limits and selectable tracks.

`GET /api/v1/items/{ref}/content` gives the original by default, including validators and byte ranges when the
size is known. Use `?format=…` or a weighted `Accept` header to choose a representation. The query takes
precedence. Use `output=` to choose a provider, `unit=` for a unit counted from zero, and `limit.NAME=` and
`track.NAME=` for declared limits and tracks. Other query names are provider options. An unknown name is
`400`, and `406` gives the list of available representations. A choice given in pieces redirects to an
outlet entry under `/content/{ticket}/{provider}/{key}/`. Follow the names the outlet gives. Each request
checks the ticket and the current grant.

An item detail answer includes `page` with badges and titled sections of label-and-text lines from the
content type. When the type supplies no sections, the node uses the kind's detail facets and their units.

A content type that can hand out the units of a sequence offers the optional slot `unit` and lists in
`unit_formats` the formats whose units it answers: unit `n` (a page, a section) in its own format, or a picture
fitted to an `edge` in a format the client `takes`; a reflowable book's section answers its member's `path`, and a
member is asked by path, its manifest's alone. A format it lists nothing for answers no units, saying so.

An output whose offer has one unit gives the item whole: `GET /api/v1/items/{ref}/content?limit.max_edge=1024` with an
`Accept` of what the client draws answers the item as it is, or as the offer makes it, with a validator, or 406 and
`why`. A picture's output is one: a camera's raw, a TIFF or a HEIC becomes a JPEG of the size asked. A thumbnail its
content type answers `unsupported` for is asked of the item's outputs in the same way, since only they are lent the
node's converters.

A client asks a node how to play an item with one contract for every kind (`areyto_api::playback`): what it
`takes` (media types, with `codecs` or a pattern, each with optional `limits`), its own `limits` (`max_width`,
`max_height`, `max_edge`, `max_rate_kbps`, `max_frame_rate`, `max_channels`), whether it `prefer`s the `original`
or what plays `automatic`ally, and which `tracks`. The node answers the item as it is and its choices, best first:
the original always, then each unit or picture it can fit, then what its converter engines make of a film or a sound
(see [Deploying](deploying.md#films-and-sound-converted-as-they-are-watched)), each saying whether the client takes it,
what it changes, the `sizes` it holds when a player can move between several, how it seeks (`range`, `time`, `units`)
and where it is. Nothing is offered that the node cannot
serve. Fitting an item of one unit is its output's to offer: the node fits the pages of a sequence alone.

A play target describes the destination's formats and limits as an `OutputAsk` in `fit`. The node uses the same
ordered choices for a target and the playback route. A receiver provider appears as a cast target. Its session
reports available commands and the device's observed position, saves the owner's place, and tries the next playable
choice if the device refuses the format. The owner and managers can send `POST /api/v1/sessions/{ref}/commands`
with `{name, value?}`. Ticketed reads and Range preflights carry CORS headers.

A converter engine is a library of cibucan's kind `cibucan_converter`, loaded beside the kinds here from the same
folders, its settings a record of its provider like any other's. It says which formats it reads and writes and on which
devices; the node decides from that and from what an item's probe found.

## What an item is given in

An extension that knows a medium says what it can give an item of it in, with the `areyto_output` kind: the formats,
by open names of its own measures and limits, and for each way whether who asks plays it, what differs from the
original, and whether it comes whole, a unit at a time or in pieces. Pieces are listed for a cibucan outlet and made
when the node asks for them. The extension opens no file and no socket: the node lends it the item's bytes, the files
beside it, the engines and outlets it has loaded, and a place to keep what it worked out. The node judges who may ask,
keeps the pieces and stops asking once far enough ahead. A content type can also lay out its items' page, as badges and
sections of titled lines.

An output may say it `accompanies`: what it offers goes with an item and is no way to play it. The node lists its
offers with the others and gives one when the output is named, and never puts one among an item's playback choices.

### Subtitles, a stretch at a time

The video provider's `areyto_output_video_cues` gives each subtitle track of a film, inside it or in a file beside it,
30 seconds at a time. A client finds the tracks in `GET /api/v1/items/{ref}/outputs`, each an offer with its `units`,
its measures (`track`, `language`, `name`, `forced`, `hearing_impaired`, `default`, `content`) and a `path` ending in
`&unit=0`, and asks for unit `n` of one by putting its number there, with the sign-in it already has.

The answer is `application/vnd.areyto.cues`: a map in guatiao's wire encoding.

| field | |
| --- | --- |
| `from_ms`, `to_ms` | the stretch, on the film's clock |
| `screens[].at_ms` | when a screen begins to show, on the same clock |
| `screens[].end_ms` | when it stops, where known |
| `screens[].screen` | `lines` of `spans` (`text`, `italic`), or `pictures` (`x`, `y`, `width`, `height`, `forced`, `png`) on a `canvas`; neither clears the screen |

A unit stands alone: before its first screen nothing shows, and from a screen's time on that screen does, until the
next one or its end. So the first screen may begin before the stretch, and a unit with none is a stretch in which
nothing is said. It needs a converter engine that reads subtitles (FFmpeg's).

### The picture of a chapter

An output may give a slice of an item alone: it names the kinds of slice in `selectors`, and is asked for one by
`selector`. The video provider's `areyto_output_video_stills` gives a picture of a `time` slice of a film, the first in it
that is not blank, and the server shows it as the chapter's: `GET /api/v1/items/{ref}/artwork/thumb?chapter=N`.

## Rules every extension keeps

- **Words are lowercase strings, never enums.** A content type, an item kind, a format or a facet this build has not
  heard of is kept and shown as it is. The one closed list is a play target's `needs`: what it does to the world,
  which the person sees and allows before its first use.
- **A slot is offered only when it is honoured.** A source lists its capabilities, and the core calls only those.
- **No extension opens a path.** A metadata provider reads and writes beside an item through what the core lends it;
  an enricher reads the item through its input: its record, its bytes, or a format the node's outputs make of it.
- **What leaves the machine is declared**: `sends_content` and `sends_coordinates` in a provider's description.
- **A probe says what it could not read.** It gives what stands whole and names the rest in `notices`, which the scan
  reports under the entry's name.
- **A change in how entries are read raises `reader_version`.** A content type or metadata provider that now
  recognises, probes, finds or reads a file differently raises the version in its description, and the next scan
  reads again the entries it covers, those it failed on or declined included. An unchanged version reads nothing
  again.
- **A kind may grow.** A slot added after a kind came out is marked with its generation; an extension built before it
  loads as it is, and the server does without the slot. An extension built against a newer kind loads in an older
  server too.
- **Every provider passes its kind's contract suite**, in `areyto-api`'s `testing` feature.

## Other languages

`include/areyto_api.kinds.json` in the crate describes every kind; Guatiao's generators write the kinds from it for
other languages, so an extension needs no Rust.
