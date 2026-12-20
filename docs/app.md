# The app

`clients/app` is the Flutter client of one node. It signs in, shows the catalog by section and plays what a target can
take. It reads only its node's API, in Guatiao's wire encoding, and knows no type of content: every word for an item,
a facet or a target comes from the node.

## Signing in

The app asks for the node's address, then an account's name and password, which the node exchanges for a token
(`POST /api/v1/sign-in`). The token is kept in memory only and sent with every request; when it runs out (`[access]
sign_in_s`, 12 hours by default) or the node stops taking it, the app asks for the password again. Signing out ends
the sign-in on the node. A key made with `areyto key` (it starts `ck_`) can be typed in the password field instead,
with any name; it signs in until it is removed.

## Sections and views

Each library is a section, after one for everything. A section shows its items in one of the views the node's answer
says apply: cards and a list always, a map when an item or entity has a place, a timeline when one has a time, a graph
when relations exist. The view chosen is kept per section.

- **Cards** take the shape their item kind names: tall (2:3), wide (16:9), square or portrait (3:4). A bar under the
  picture shows how far the person is through it: their time over its length, or the page reached over its pages.
- **List** columns are the facets the item kind lists, titled as its content type names them; a column header sorts.
- **Map** draws the node's clusters for the box in view and the traffic between placed hosts as lines weighted by
  bytes, over the node's own tiles.
- **Timeline** draws the node's histogram by year; a bar opens to its months, a month to its days.
- **Graph** lays the entities out by their relations, the most connected first, a few hundred at a time.

Beside each view, the result's facet counts are filters; a hierarchical facet is a tree, and picking a value matches
the values under it too.

## Playing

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
