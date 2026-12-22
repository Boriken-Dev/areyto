# The app

`clients/app` is the Flutter client of one node. It signs in, shows the catalog by section and plays what a target can
take. It reads only its node's API, in Guatiao's wire encoding, and knows no type of content: every word for an item,
a facet or a target comes from the node.

It is drawn for a phone first, and dark, so the items' pictures carry the screen. The frame follows the window's
width: below 600 logical pixels a bottom bar under a see-through top bar, to 840 a rail, beyond that an extended rail.
Search is one tap away from every section and every item's page. Touch targets are at least 48 pixels, and while a
page loads it shows placeholders shaped like its cards.

## Signing in

The app asks for the node's address, then an account's name and password, which the node exchanges for a token
(`POST /api/v1/sign-in`). The token is kept in memory only and sent with every request; when it runs out (`[access]
sign_in_s`, 12 hours by default) or the node stops taking it, the app asks for the password again. Signing out ends
the sign-in on the node. A key made with `areyto key` (it starts `ck_`) can be typed in the password field instead,
with any name; it signs in until it is removed.

## Home

The home opens on one item's picture edge to edge (one with a backdrop when any has one), its title, Play and More.
Under it, rows scroll sideways, part of the next card showing: first what the person began and has not finished, the
latest first, then each library's first items with a way to see the whole library.

## Pictures

An item's `art` says which pictures the node has of it: a poster, a cover, a backdrop, a thumbnail. A card asks for the
one its shape wants (a poster or cover when tall, a still or backdrop when wide), the hero and an item's page for a
backdrop, at one of a few sizes so the node's cache and the app's hold few copies; the request carries the session's
credentials like any other. An item with no picture is a card tinted by its kind with its symbol.

## Sections and views

Each library is a section, after the home and one for everything. A section shows its items in one of the views the
node's answer says apply: cards and a list always, a map when an item or entity has a place, a timeline when one has
a time, a graph when relations exist. The view chosen is kept per section.

- **Cards** take the shape their item kind names: tall (2:3), wide (16:9), square or portrait (3:4). A bar under the
  picture shows how far the person is through it: their time over its length, or the page reached over its pages.
- **List** columns are the facets the item kind lists, titled as its content type names them; a column header sorts.
- **Map** draws the node's clusters for the box in view and the traffic between placed hosts as lines weighted by
  bytes, over the node's own tiles.
- **Timeline** draws the node's histogram by year; a bar opens to its months, a month to its days.
- **Graph** lays the entities out by their relations, the most connected first, a few hundred at a time.

The result's facet counts are filters, with the sort order, in a sheet behind a button on a narrow window and in a
panel beside a wide one; a hierarchical facet is a tree, and picking a value matches the values under it too. The
page can be put in the node's order, by title, or by a facet its kinds list as a column.

## An item's page

An item's page shows its backdrop behind its title, its poster, its year, its length or count of pages and the facts
its kind shows first, the overview, then Play (Resume when begun). Its chapters are a strip of cards to jump to, its
parts (tracks, episodes, issues) a list, and every facet value is listed with where it came from. "Make an entry" picks
the first and last of a run of chapters and a name, and makes the person an entry spanning them.

## Playing

Play opens the item over the whole window. In a browser the app's own controls drive the media element: play and
pause, back 10 and forward 30 seconds, a scrubber with each chapter's start marked on it, and the list of chapters;
they hide while it plays and come back on a tap.

An item opens in the first target here that fits it, inside the chrome its shape calls for: a reader for a sequence
(right to left when the item reads that way, a double page alone across a spread), a transport bar for a recorded
stream, a live badge for a live one, zoom and pan for a still, and its parts for a container. The node's own targets
that fit (replay, export, casting) are offered beside it. When nothing fits, the app says so.

A target of the node's that draws in the app plays in a session on the node: the app shows the session's rows as a
table (its columns are the rows' fields; a live one keeps the newest row in view) or its pages in the reader, each
rendered by the node at the size it is drawn. The session ends when the player closes.

Where the person stopped is kept on the node: written when play pauses, when the player closes and every 30 seconds
while it moves. The reader opens at the page reached, and the browser's player at the time reached.

## Building

The app is built with Flutter `main` at the commit `tools/sdk.lock` names in its `app` group, with
`FLUTTER_WINDOWING=true`. `clients/app/README.md` has the commands, its layout and the routes it reads.
