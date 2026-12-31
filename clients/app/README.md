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
dart run guatiao_intake:web
flutter build web
```

`dart run guatiao_intake:web` builds the module the settings' forms are checked by, from the pinned guatiao sources,
into `web/guatiao_intake.wasm`, which `flutter build web` then copies; it is not committed. It needs cargo and the
target `rustup target add wasm32-unknown-unknown`. A build without it shows everything but the Settings pages that
draw a form (Playback, Libraries, Extensions), which say the forms could not be loaded. Off the web, and in the tests,
the same library is built by cargo as the app is.

`web/` holds caney's start (`caney_bootstrap.js`, `caney_splash.css`, `caney_splash.js`, copied by `dart run caney:web
--to web`; `--check` says whether they are caney's): `flutter_bootstrap.js` calls `caneyStart()`, which starts the
engine in multi-view mode where caney measured it, so a window the app opens in a browser is another view of the one
app, and draws the splash until the app's first frame. No desktop runner is committed: generate one with `flutter create --platforms=windows
.` (or `linux`, `macos`) in a copy before `flutter build windows`.

The app's own font has Latin, Greek and Cyrillic. For other scripts, `♪` and emoji the engine asks for Noto files under
`assets/fonts/fallback/`, which `flutter build web` does not put there; without them those letters are boxes. With the
files in a folder under the engine's own paths (`notosansjp/v<n>/…`), caney's command places them with their licences,
each file held to `tool/fonts.sha256`: `dart run caney:fonts --from <folder> --to build/web --digests tool/fonts.sha256
--no-monospace --yes`. Without `--from` it fetches them from Google's font host.

The web build loads the map, the player and the settings (with their forms' module) when first opened (`deferred as` imports, drawn by caney's `DeferredView`), so
the first paint rides a smaller `main.dart.js`; the parts are served beside it and need no policy of their own. A node
updated under an open page serves other part names: the placeholder then offers a reload. A node mounted under a
prefix is reached as the document's `<base href>` says (caney's `servedBase()`, in `lib/node_address.dart`), whatever the
page's own address.

Every page has an address, a path under that base (`usePathUrlStrategy()`; the node answers `index.html` for any path it
lacks, so a reload or a link loads the app): `/` the home, `/all` everything, `/library/<id>` a library, with what its
list shows in the query (`view`, an `f` per term picked, `sort` as `title` or `facet.<id>` with `-` for the reverse,
`hidden=1`, `q`), `/item/<ref>` an item (its ref is the id as base64url, so any character of the id passes),
`/item/<ref>/play` playing it, `/search?q=`, `/settings` and below it the person's own `you` (the account),
`devices` (the devices it is signed in on), `playback` (what they prefer) and `hidden` (what they hid), then, for an account that may `manage`, the server's `libraries`, `libraries/<id>`,
`extensions`, `extensions/<id>`, `people`, `people/<name>` and `server`.
`lib/routes.dart` reads and writes them, and caney's `PageStack` keeps the pages over the browser's history: a page
opened adds an entry, a list's filters or the search's text replace it, back in the app is back in the browser, to a
section too where the history already shows it. A dialog, a sheet or a menu closes at Back before the page does. After
a reload an item's page goes back to the home. An address the app has no page for, or to an item gone or out of view,
says so with a way home. A middle click on a card or a row, or a click with Ctrl or Cmd, opens the item in a new tab (caney's
`openLink`, in the click); the parts of an item's page and the home's hero do not yet.

A section's cards and list keep the item at the top there when the window's width, the filter panel or the rail changes
the columns, and so do the cards of a container's members on its page. A return from an item reads the first page: the
pages loaded after it stay while it and the total are as they were, and are read again when they are not, so none
repeats an item or misses one of what moved them. Where large text leaves no line for both, a section's controls go below
its count. Only the last question's answer is shown: a page, a filter or a search asked since drops the earlier one and
ends its request. A page that did not load says why in the app's words, with Try again, under the header and its filters;
a later reading that failed keeps what is shown, and a next page that failed waits at the end of the list. The
home says so too over its rows, and reads them again when a player's last write lands after it read. An item's page
whose detail did not come says why, and a refused action says so in the app's words, never the refusal's text.

## Layout

| Path | What |
| --- | --- |
| `lib/api/` | the typed client: `AreytoApi`, `HttpAreytoApi` over the wire encoding, the models it reads |
| `lib/sections/` | the home (a hero and rows), a section of the catalog (its views, sort and filters), search, and an item's page (chapters, parts, facets, an entry made from chapters) |
| `lib/settings/` | Settings, a deferred part: the person's own sections and the server's, the one chosen, the node's routes they ask, and caney_forms over the schemas the node answers, secrets kept and refusals said at their fields |
| `lib/views/` | cards and their pictures, rows and the hero, the list, map, timeline and graph views, the facet filters, the item icon, the rows that keep their place and what a page that did not load shows |
| `lib/player/` | the full-screen player, the bars' and keys' hold on the shared player; the chrome by shape: the reader, the transport and live bars, the still view, the parts browser, the keeper of the person's place |
| `lib/players/` | what only some media have, which the rest of the app does not name: a link's sizes, the sound and quality picks, a picture's enhancement, subtitles, what a person can set of playing (by its own schema) and what an open player starts each item with; a device of the node's made caney's `DeviceLink` |
| `lib/elsewhere/` | playing on another device: what the app holds of it from sign-in, and, in the player's deferred part, caney's `PlayElsewhere` over the node and the player of the page open now |
| `lib/targets/` | the render targets the app hosts (`system`, `picture`, `pages`, `records`), the node's render targets drawn from a session, and the registry that picks one |
| `lib/shell/` | the adaptive frame (bottom bar, rail, extended rail, by width), knowing nothing of the catalog, standing in for caney's shell |
| `lib/theme.dart` | the look: dark, every colour from one seed, and the scrim text over a picture sits on |
| `lib/sign_in.dart`, `lib/sign_in_backend.dart` | the node's address, then caney's `SignInFlow` over `caney_access`: password or key, certificate, the browser's cookie or an in-memory token, the check for a cookie when the page opens, and the look caney's `SignOutFlow` shares while a sign-out has not reached the node |
| `lib/routes.dart` | every page's address, and the pages under one opened by it |
| `lib/layout_store.dart` | where the layout chosen is kept (a section's view, the filter panel, the rail), in the browser's local storage on the web, standing in for caney's |

## The node's API

| Route | What it drives |
| --- | --- |
| `GET /api/v1/account` | asked first when the page opens: whether the browser's cookie still signs it in, whose it is and the seconds it has left; asked again when the app's count of them runs out. Its `rights` say whether Settings has the server's sections |
| `GET /api/v1/account`, `PUT /api/v1/account/password`, `POST /api/v1/account/key`, `GET /api/v1/account/certificates`, `DELETE /api/v1/account/certificates/{fingerprint}` | Settings' You: the name, groups and what the account may do; the password changed, or a new key (which a client signed in by its key goes on with); the certificates, where the node takes them |
| `GET`, `PUT /api/v1/account/settings` | the account's own record of what a person prefers: read as a player opens, and by Settings' Playback page, which writes what its schema names and keeps the rest |
| `GET /api/v1/items?q=visibility:mine`, `PUT /api/v1/items/{ref}/state/hidden` | Settings' Hidden: what the person hid, every page of it, each shown again by its button; the lists are then read again |
| `GET /api/v1/libraries`, `PUT`/`DELETE /api/v1/libraries/{id}`, `GET`/`POST /api/v1/libraries/{id}/scans` | the libraries' settings: the list and each library's page, its scans (asked every 2 s while one runs) and what the last one reported |
| `GET`/`POST /api/v1/accounts`, `PATCH`/`DELETE /api/v1/accounts/{name}`, `DELETE /api/v1/accounts/{name}/sign-ins`, `POST /api/v1/keys/{name}/rotate`, `GET /api/v1/grants`, `PUT`/`DELETE /api/v1/grants/{subject}` | the people: each account, its groups, password or key and sign-ins, and who may do what |
| `GET /api/v1/server`, `POST /api/v1/jobs/retry` | the server page: version, uptime, nodes, catalog, tasks and why some failed, free space and what areyto.cfg says; a failed task tried again |
| `GET /api/v1/sources`, `PUT`/`DELETE /api/v1/sources/{id}` | a library's folders, added, changed and removed on its page |
| `GET /api/v1/plugins`, `GET /api/v1/providers/{id}/form`, `PUT /api/v1/providers/{id}/settings`, `GET /api/v1/forms/library` | the extensions, on or off and why, and each one's form, saved on its page; which of them read files; a library's own settings |
| `GET /api/v1/sign-in`, `POST /api/v1/sign-in?cookie=true`, `POST /api/v1/sign-in/certificate?cookie=true`, `DELETE /api/v1/sign-in` | in coqui-access's `SignInReply`: what methods the node offers from where the caller is, or that the cookie still signs somebody in (a kind the app does not know is said to be a newer node's, and anything else no sign-in), signing in with a password or the browser's or system's client certificate for the browser's cookie on the web (`?cookie` left out elsewhere, or where the node sets no cookie: a token sent as the bearer and kept in memory); sign-out, which takes the cookie back (its request is ended after ten seconds with no answer) |
| `GET /api/v1/account/sessions`, `DELETE /api/v1/account/sessions/{id}` | Settings' signed-in devices: each sign-in of the account, this one first and marked, the rest latest used first, each signed out by its button (this one's is signing out here) |
| `POST /api/v1/sign-out?others=true`, `POST /api/v1/sign-out?everywhere=true` | that section's Sign out all others, and the menu's Sign out everywhere, each once the person says so again |
| `GET /api/v1/libraries` | the sections, and the check that a key typed in the password field is accepted |
| `GET /api/v1/types` | card shapes, list columns and facet titles, asked once a session; again every 15 s while the node cannot be reached or cannot answer just then |
| `GET /api/v1/items` | a section's page, 100 at a time (`library:<id> -parent:exists` until a search or filter): its items with their list values, the person's `state` (cards' progress, the home's row of what was begun) and `art`, the views that apply, and with the first page the facet values to filter by (`counts=true`); `visibility:any` added by "Show hidden" |
| `GET /api/v1/items/{ref}`, `/parts`, `/targets` | an item's page: its facet values and chapters, a container's parts, the node's targets that fit |
| `GET /api/v1/items/{ref}/artwork/{role}?edge=N` | the pictures of cards, rows, the hero and an item's page, only in the roles the item's `art` names, at 256, 512, 1024 or 2048 pixels |
| `GET /api/v1/items/{ref}/artwork/thumb?chapter=N&edge=512` | the picture of a chapter, on the item's page and in the player's list, where the item says `chapter_art`; one at a time |
| `POST /api/v1/items/{ref}/parts` | an entry made from a run of chapters (`title`, `first`, `last`) |
| `POST /api/v1/items/{ref}/playback` | how the node can give the item to this browser, by what the shared player says this browser plays, the sound track and quality picked: the player tries the choices it takes in order |
| `POST /api/v1/items/{ref}/ticket` | the stream the picture target reads |
| `GET /api/v1/items/{ref}/outputs` | what accompanies the item, asked once its playing is under way: the player takes the offers in `application/vnd.areyto.cues` as subtitle tracks |
| an offer's `path`, `unit=N` | 30 seconds of the track showing, the unit for the time now and then the next; `503` is asked again after its `Retry-After` |
| `PUT /api/v1/items/{ref}/visibility` | hiding an item for everyone, or showing it again, from its menu |
| `PUT /api/v1/items/{ref}/state/place` | the person's place: 2 s after it settles, on pause, when the page is hidden, on close and every 30 s while it moves; at the end, played once more and no place. The rest of their state is left as it is |
| `GET /api/v1/items/{ref}/state` | the person's state where an item's page was given none (a link, a reload), and before the end of an item is sent again |
| `PUT /api/v1/items/{ref}/state/hidden` | hiding an item for the person alone, or showing it again, from its menu; the rest of their state is left as it is |
| `POST /api/v1/items/{ref}/play`, `DELETE /api/v1/sessions/{id}` | a session of the node's targets, stopped when the player closes; on a device, sent with the place and `paused`, and stopped by Stop there, Play here or signing out |
| `GET /api/v1/sessions` | what the person has on a device, taken up at sign-in; then each second while a device is held and the app is shown, and at once after a command |
| `POST /api/v1/sessions/{id}/commands` | play, pause, seek, volume, mute and track of what is on a device |
| `GET /api/v1/sessions/{id}/rows` | the records table, a page of maps at a time, columns from their keys |
| `GET /api/v1/sessions/{id}/pages/{unit}` | the reader's pages, `bgrx` pixels at the size drawn |
| `GET /api/v1/map`, `/api/v1/tiles`, a tile | the map's clusters and lines over the node's first tile set, dimmed for the dark theme; its `attribution` on a plate over the tiles, linking its `copyright` page; a line when there is no set or no tile answers |
| `GET /api/v1/timeline`, `/api/v1/graph` | the timeline's histogram, the graph's entities and relations |

The frame's account button (on the top bar on a phone, at the foot of the rail) opens a menu under the name signed in:
Settings, Sign out, and Sign out everywhere. A screen reader names it "Account:" and the name; Enter or Space
opens it, arrows move through it and Escape closes it.

A sign-in lasts the answer's `seconds` (the account route's, when the page opens again), and each use of it pushes its
end on. When the app's count runs out it asks the account route again: still answered (another tab kept the sign-in
going) is a count from the new `seconds`; a 401 asks for sign-in again, as any route's 401 does (another tab signed
out). A node that cannot be asked then is asked again a minute later. A node that cannot be reached when the page
opens is said to be so, with Try again: it is not signed out.
The node's target offers do not say what a `render` target draws yet, so the app takes a sequence's as pages and a
stream's as records.

## The player

Playing that cannot go on says so in words, with Try again (from the place it was at) and the way back. The item's page
shows the new place once the player has written it.

An item plays over the whole window, in caney's `PictureFrame`: what plays it edge to edge, a bar at the top (back, the
title, how it plays, the chapters) and, over a stream the app's controls drive, one at the foot (what is converted, the
chapter playing, the scrubber, the skips, play, the time, subtitles, full screen). Over a moving picture that plays the
bars go by themselves after three seconds, but not while a mouse is over them or a list is open; paused, or over a
sound, a still or a page, they stay. A tap shows or hides them, and a mouse that moves brings them back. The whole
picture answers a tap where the app's controls drive it; over a reader or a still view, whose edges and corners have
buttons of their own, its middle does.

The chapters, how it plays and the subtitles are lists over the picture, at the side of a wide window and from the foot
of a narrow one, the row that is on marked, focused and in sight. A tap outside or Back closes one; the player behind it
goes on as it was.

OK or an arrow on the picture brings the bars, with the keyboard on play where there is a foot bar; a reader's left and
right arrows turn its pages instead. With a remote, Back closes a list, then takes the bars off, then leaves. The player
knows a remote by its keys (caney's `Steering.automatic`): a key only a remote has, as `select`, or an arrow among the
bars. Until then, and again once a mouse moves or a finger comes down, Back and Escape close a list, else leave. `c`
turns subtitles off and on wherever the keyboard is.

## Targets

A target the app hosts draws one output: `platform` (the shared player, on the web; none elsewhere yet),
`image`, `pages` (a reader in the item's direction, a double page alone across a spread) and `records` (a virtual table
that follows the clock when the item is live). A `render` target of the node's is drawn the same way from a session:
its rows or its pages. The node's other targets (replay, export) are offered beside them, and those that cast are the
devices under the player's button. An item nothing fits says "No way to play this here".

The `platform` target is `AppPlayer` of caney's `caney_player`: the browser's own element for a file, and
[hls.js](https://github.com/video-dev/hls.js) for a choice that is a playlist (`application/vnd.apple.mpegurl`). The app
asks the node for choices and gives the player those it takes, in order, as the ways of one opening: when one fails the
next is tried from the same place, and a converted one is given 60 s to show. hls.js is an asset of the package
(`assets/packages/caney_player/assets/hls/hls.min.js` in a web build), fetched when a playlist is first played. Of a
choice of several sizes it begins by what the link carried last (kept in the browser's local storage under
`areyto.layout.link`), or by what 3 Mbit/s carries where it has no measure, and moves by itself; the menu holds one
through `PlayerControls.hold`. A browser with neither
`MediaSource` nor `ManagedMediaSource` (an iPhone before iOS 17.1) plays files only. The full screen button asks the
window where it can (`WindowFullscreen`), else the picture itself where the browser offers that alone
(`AppPlayer.pictureFullscreen`, an iPhone).

## Playing on another device

The button, the list, the picture's place, the bar and the words of what a move came to are caney's
(`elsewhere_widgets.dart`). One `PlayElsewhere` lasts as long as the sign-in: its devices are the cast offers of the
item last asked, its "here" is the player of whichever page is open, and each device it holds is a `DeviceLink` whose
states are the node's sessions. The node's offers leave out a device that cannot take the item, so the list does too.
The code is in the part the player is loaded in, fetched at sign-in only when something is found on a device.

## Subtitles

The player of an item with subtitle tracks has a button beside the full screen one. Its list is Off and each track by
its language, name and marks (forced, for the hard of hearing, a file beside the item). The key `c` turns them off,
and on again as last chosen. What shows as an item starts is what the account asks (Settings' Playback): a language,
and always, only for another language, or never; with nothing set, a forced track in the language of the sound shows by
itself and no other. A choice made while playing goes on for as long as the player is open, matched by language and on
or off in whatever it opens next, and is kept nowhere after.

## What a person prefers

`lib/players/settings.dart` says by a schema what of playing a person can set; Settings draws it with caney_forms and
keeps it with the account. A player that opens reads it once (`PlayStart`): the sound asked of the node is the
preferred language's where the item has one and would give another, and the subtitles start as above. A pick in the
player's menu holds over it until the player closes. Where an item was left is the item's own and is not touched.

The app draws them over the picture: text in its lower part, pictures where their canvas puts them on the film's own
picture, both kept clear of the player's bars, at the top and the foot, and of a list that comes from the foot. They
never take a tap, a screen reader does not read them by itself, and choosing one does not touch the player.
