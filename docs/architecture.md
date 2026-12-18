# Architecture

```text
 app                              node `areyto`                                   extensions
 views: list card map ──HTTP──▶ api ─▶ core: index, facets, query, jobs ──────▶ content types, metadata, vocabularies
   timeline graph       ◀stream─ stream  pairing, collections, broker,  ──────▶ enrichers
 player chrome by shape          convert  chain planner, access, cache  ──────▶ converters
   └ render targets              mesh ◀════ links ════▶ other nodes     ──────▶ sources (disk, object store, ...)
 target picker ────────────────▶ play ─────────────────────────────────▶ play targets: cast, replay, stream, export
```

## The core and the extensions

The core knows no content type, format, protocol, classifier, receiver or tool, and never reads a path: every byte
comes through a source extension. What it does know is what every item has:

| core facet | what it says | what the core does with it |
| --- | --- | --- |
| **shape** | temporality (`live`, `recorded`, `static`), structure (`single`, `sequence`, `stream`, `container`), and the detail of each | which player chrome, which views and which play targets fit; what may be cached or replicated |
| **positions** | where an item sits in a set: volume 3 of a series, episode 2 of a season | ordering and grouping |
| **time** | when it was taken, captured, aired, released | the timeline |
| **place** | where it was taken, where its hosts are | the map |
| **entities and relations** | people, hosts, characters, and how they relate | the graph |
| **sensitivity** | whether it holds personal data, locations, credentials | access and redaction at every exit |

Every other facet (genre, protocol, camera, writer) is declared by an extension and stored generically.

## Extensions are Guatiao providers

Each extension point is a [Guatiao](https://github.com/Boriken-Dev/guatiao) kind declared in `areyto-api`. An
extension is an ordinary library implementing one or more kinds, plus a small loadable `plugin` crate that names its
providers; it can also be written in any language Guatiao loads. The core depends only on `areyto-api`, never on an
extension, and calls every extension through the same tables whether it is built in or loaded from disk.

Calls are synchronous: the server runs them off its async workers. A kind grows only by appending optional methods,
and a model only by optional fields, so an extension built against an older `areyto-api` keeps loading.

## Layout

| path | what |
| --- | --- |
| `crates/areyto-api/` | the kinds an extension implements and the values that cross them |
| `crates/areyto-core/` | the index, facets and query, scanning, pairing, jobs, chains, the play broker |
| `crates/areyto-server/` | the `areyto` server: loads extensions, serves the API, streams and proxies |
| `providers/<group>/<name>/` | one extension each, and its loadable `plugin/` |
| `clients/app/` | the Flutter app |
