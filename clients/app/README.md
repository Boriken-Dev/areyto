# areyto app

The Flutter client of an areyto node: sign in, browse the catalog by section in the views the node says apply (cards,
list, map, timeline, graph) with the result's facet filters beside them, and play an item in a target that fits it.
It is a project of its own, outside the Cargo workspace, and talks to one node only, in Guatiao's wire encoding
(`application/vnd.guatiao.wire`).

The app knows no type of content: card shapes, list columns, facet names and the words for targets come from the
node's descriptions, and `test/no_media_names_test.dart` keeps type names out of `lib/`.

## Building

The app needs Flutter `main` at the commit `tools/sdk.lock` names in its `app` group (the commit caney is built
against), with windowing on: stable Flutter lacks the windowing API caney's windows use.

```sh
export FLUTTER_WINDOWING=true
flutter pub get
flutter analyze --fatal-infos
flutter test
dart format --output=none --set-exit-if-changed .
flutter build web
```

`web/flutter_bootstrap.js` is caney's: it starts the engine in multi-view mode, so a window the app opens in a browser
is another view of the one app. No desktop runner is committed: generate one with `flutter create --platforms=windows
.` (or `linux`, `macos`) in a copy before `flutter build windows`.

## Layout

| Path | What |
| --- | --- |
| `lib/api/` | the typed client: `AreytoApi`, `HttpAreytoApi` over the wire encoding, the models it reads |
| `lib/sections/` | a section of the catalog (search, filters, the views) and an item's page |
| `lib/views/` | the card, list, map, timeline and graph views, the facet filters and the item icon |
| `lib/player/` | the chrome by shape: the reader, the transport and live bars, the still view, the parts browser |
| `lib/targets/` | the render targets the app hosts (`system`, `picture`, `pages`, `records`) and the registry that picks one |
| `lib/shell/` | a plain frame with a section switch, standing in for caney's shell |
| `lib/sign_in.dart` | the node's address, then caney's sign-in screen |
| `lib/layout_store.dart` | where the view chosen per section is kept, standing in for caney's |

## The node's API

The app reads `GET /api/v1/items` (a page, its facet counts and the views that apply), `/api/v1/items/{ref}`,
`/parts`, `/targets`, `POST /ticket` and `/play`, `/api/v1/map`, `/api/v1/tiles` and a tile set's tiles, and
`/api/v1/libraries` (its sections, and the check that a key is accepted), `/api/v1/types` (the content types' card
shapes, list columns and facet titles), `/api/v1/timeline`, `/api/v1/graph` and the map's `lines`.

The node also serves what the app does not read yet: each listed item's column values and the person's `state` in
`/api/v1/items` (the list still asks for each row's item), `GET`/`PUT /api/v1/items/{ref}/state`, a session's rows
(`/api/v1/sessions/{id}/rows`, maps a page at a time) and pages (`/api/v1/sessions/{id}/pages/{unit}`, `bgrx` pixels),
and password sign-in (`POST /api/v1/sign-in` answers a token to send as the bearer). The sign-in screen's password is
still sent as a bearer key.

## Targets

A target the app hosts draws one output: `platform` (the browser's media element on the web; none elsewhere yet),
`image`, `pages` (a reader in the item's direction, a double page alone across a spread) and `records` (a virtual table
that follows the clock when the item is live). Pages and rows are drawn by sources the app is given for an item's
format; none ship yet. The node's own targets (replay, export, casting) are offered beside them. An item nothing fits
says "No way to play this here".
