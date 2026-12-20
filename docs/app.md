# The app

`clients/app` is the Flutter client of one node. It signs in, shows the catalog by section and plays what a target can
take. It reads only its node's API, in Guatiao's wire encoding, and knows no type of content: every word for an item,
a facet or a target comes from the node.

## Sections and views

Each library is a section, after one for everything. A section shows its items in one of the views the node's answer
says apply: cards and a list always, a map when an item or entity has a place, a timeline when one has a time, a graph
when relations exist. The view chosen is kept per section.

- **Cards** take the shape their item kind names: tall (2:3), wide (16:9), square or portrait (3:4).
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

## Building

The app is built with Flutter `main` at the commit `tools/sdk.lock` names in its `app` group, with
`FLUTTER_WINDOWING=true`. `clients/app/README.md` has the commands, its layout and the routes it reads.
