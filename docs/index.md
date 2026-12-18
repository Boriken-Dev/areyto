# areyto

areyto is a catalog of content of any kind, with a server and an app around it. Its core knows no content type:
photos, books, comics, films and packet captures are all extensions, and the core indexes, classifies, presents and
plays whatever they describe.

!!! note "Status"
    areyto is being built. `areyto-api` declares the contract every extension implements, `areyto-core` stores and
    queries the catalog, and the `areyto` server serves it over HTTP. There is no app or release to install yet.

## What it does

- **Any content, one catalog.** An extension says what its items are and how they are shaped: a photo is a single
  still, a comic a sequence of pages read left to right or right to left, a film a stream on a media clock, a packet
  capture a stream of packets on a wall clock. The core presents, searches and plays items from that shape alone.
- **Classified by what fits.** Films are filed by genre, captures by protocol, comics by writer and story arc. Each
  extension declares its own facets; the core stores, filters, groups and counts them without knowing what they mean.
- **Places, times and relations.** Anything with a place appears on the map (where a photo was taken, where a
  capture's hosts are); anything with a time on the timeline; entities and their relations in a graph (the people in
  an album, the hosts in a capture and who talked to whom).
- **Played as each thing can be.** Playing is sending an item somewhere that can take it: drawn in the app, cast to a
  receiver, replayed onto a network interface, streamed to a tool, exported to a source.
- **Converted through chains.** Converters are edges between formats; the core finds a path from what an item is to
  what a target accepts, for any format, not only video.
- **Sources of any kind.** Bytes come from source extensions: a local disk, an object store, another server.
- **A mesh of nodes.** Several servers can show each other's catalogs, and back up into a hub.

## Where to go next

- [Architecture](architecture.md): the core, the extensions and the boundary between them.
- [Extension kinds](kinds.md): what an extension implements, and the shape every item has.
- [Changelog](changelog.md).
