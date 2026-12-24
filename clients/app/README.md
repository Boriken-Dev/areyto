# areyto app

The Flutter client of an areyto node: sign in, start from a home of rows under one item's picture, browse the catalog
by section in the views the node says apply (cards, list, map, timeline, graph) sorted and filtered by the result's
facets, open an item's page, and play it full screen in a target that fits it. It is drawn for a phone first: dark,
the items' pictures carrying the screen, the frame a bottom bar below 600 logical pixels wide, a rail to 840 and an
extended rail beyond.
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

The web build loads the map and the player when first opened (`deferred as` imports through `lib/deferred.dart`), so
the first paint rides a smaller `main.dart.js`; the parts are served beside it and need no policy of their own. A node
updated under an open page serves other part names: the placeholder then offers a reload. A node mounted under a
prefix is reached as the document's `<base href>` says (caney's `servedBase()`, in `lib/node_address.dart`), whatever the
page's own address.

## Layout

| Path | What |
| --- | --- |
| `lib/api/` | the typed client: `AreytoApi`, `HttpAreytoApi` over the wire encoding, the models it reads |
| `lib/sections/` | the home (a hero and rows), a section of the catalog (its views, sort and filters), search, and an item's page (chapters, parts, facets, an entry made from chapters) |
| `lib/views/` | cards and their pictures, rows and the hero, the list, map, timeline and graph views, the facet filters and the item icon |
| `lib/player/` | the full-screen player and the controls it drives a platform player with; the chrome by shape: the reader, the transport and live bars, the still view, the parts browser, the keeper of the person's place |
| `lib/targets/` | the render targets the app hosts (`system`, `picture`, `pages`, `records`), the node's render targets drawn from a session, and the registry that picks one |
| `lib/shell/` | the adaptive frame (bottom bar, rail, extended rail, by width), knowing nothing of the catalog, standing in for caney's shell |
| `lib/theme.dart` | the look: dark, every colour from one seed, and the scrim text over a picture sits on |
| `lib/sign_in.dart` | the node's address, then caney's sign-in screen: a password for a token, or a key |
| `lib/layout_store.dart` | where the layout chosen is kept (a section's view, the filter panel, the rail), in the browser's local storage on the web, standing in for caney's |

## The node's API

| Route | What it drives |
| --- | --- |
| `POST`/`DELETE /api/v1/sign-in` | the sign-in screen's password, for a token sent as the bearer and kept in memory; sign-out |
| `GET /api/v1/libraries` | the sections, and the check that a key typed in the password field is accepted |
| `GET /api/v1/types` | card shapes, list columns and facet titles, asked once a session |
| `GET /api/v1/items` | a section's page, 100 at a time (`library:<id> -parent:exists` until a search or filter): its items with their list values, the person's `state` (cards' progress, the home's row of what was begun) and `art`, the views that apply, and with the first page the facet values to filter by (`counts=true`); `visibility:any` added by "Show hidden" |
| `GET /api/v1/items/{ref}`, `/parts`, `/targets` | an item's page: its facet values and chapters, a container's parts, the node's targets that fit |
| `GET /api/v1/items/{ref}/artwork/{role}?edge=N` | the pictures of cards, rows, the hero and an item's page, only in the roles the item's `art` names, at 256, 512, 1024 or 2048 pixels |
| `POST /api/v1/items/{ref}/parts` | an entry made from a run of chapters (`title`, `first`, `last`) |
| `POST /api/v1/items/{ref}/ticket` | the stream the browser's player and the picture target read |
| `PUT /api/v1/items/{ref}/visibility` | hiding an item for everyone, or showing it again, from its menu |
| `PUT /api/v1/items/{ref}/state` | the person's place and when it was last played: 2 s after it settles, on pause, when the page is hidden, on close and every 30 s while it moves; at the end, played once more and no place |
| `PUT /api/v1/items/{ref}/state/hidden` | hiding an item for the person alone, or showing it again, from its menu; the rest of their state is left as it is |
| `POST /api/v1/items/{ref}/play`, `DELETE /api/v1/sessions/{id}` | a session of the node's targets, stopped when the player closes |
| `GET /api/v1/sessions/{id}/rows` | the records table, a page of maps at a time, columns from their keys |
| `GET /api/v1/sessions/{id}/pages/{unit}` | the reader's pages, `bgrx` pixels at the size drawn |
| `GET /api/v1/map`, `/api/v1/tiles`, a tile | the map's clusters and lines over the node's tiles |
| `GET /api/v1/timeline`, `/api/v1/graph` | the timeline's histogram, the graph's entities and relations |

The token lasts the answer's `seconds`; when they run out, or any route answers 401, the app asks for sign-in again.
The node's target offers do not say what a `render` target draws yet, so the app takes a sequence's as pages and a
stream's as records.

## Targets

A target the app hosts draws one output: `platform` (the browser's media element on the web; none elsewhere yet),
`image`, `pages` (a reader in the item's direction, a double page alone across a spread) and `records` (a virtual table
that follows the clock when the item is live). A `render` target of the node's is drawn the same way from a session:
its rows or its pages. The node's other targets (replay, export, casting) are offered beside them. An item nothing
fits says "No way to play this here".
