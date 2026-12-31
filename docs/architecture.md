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

## The server

`areyto` is one process: a node. It reads `areyto.cfg` (only what launching needs: the catalog, the listen address, the
state directory, the plugin path, what this node has and, optionally, the grants) and keeps everything else as
records in its catalog.

- **Plugins.** One Guatiao registry lives as long as the process. A library is mapped only when it declares an areyto
  or coqui kind, read from the file before mapping; a copy under another name is reported, never loaded twice; a
  provider that cannot be built is a notice and the others load.
- **People.** Bearer keys, password accounts and pinned client certificates come from coqui-access and are kept in the
  catalog, and people may also be an LDAP directory's; rights
  (`list`, `view`, `play`, `play.replay`, `export`, `manage`, ...) are granted to groups and accounts, in the catalog
  or by `[access] grants` in `areyto.cfg`. Every route needs a key or a sign-in's token, except `/healthz` and
  `/readyz`, which say nothing of the catalog's contents, and signing in, which checks a password or a forwarded
  client certificate where the sign-in rules offer it and answers a session's token (or why not, in coqui-access's
  `SignInReply`), the session kept in the catalog
  and lasting as `[access] sign_in_s` and `sign_in_idle_s` say; the account and the rules are asked again on each
  request, and each sign-in is listed and ended on its own ([TLS and signing in](proxy.md)). The
  server writes no file but the catalog.
- **Outputs.** A provider says what an item can be given in and gives it (the [`areyto_output` kind](kinds.md)); the
  server knows no medium. It judges rights and tickets on every request, lends the provider the item's bytes, the
  engines and outlets loaded and a small store, and keeps the pieces made under the item's bytes and the offer's key.
  What only accompanies an item is never one of its playback choices. Units that need an engine are bounded like the
  makings, `[convert] at_once` of them, in a count of their own.
  One place starts, joins and ends every making: it runs 30 s ahead of who watches, at most `[convert] at_once` at a
  time (at least 2 by default), ends unasked, and follows a viewer who jumps or moves to another item. With no place
  free the answer is `503`, code `busy`, with `Retry-After`; a provider that fails, stops answering or gives pieces
  out of order ends its own making and no other.
- **Out of view.** An item is `shown`, `hidden` or `temporary` for everyone (`PUT /api/v1/items/{ref}/visibility`,
  with `edit_metadata`), and each person can hide one for themselves. An item out of view takes everything under it
  along, and is left out of every listing, count, view, collection, playlist and event, unless the query asks with
  `visibility:hidden`, `visibility:any` or `visibility:mine`. A `temporary` item comes back when shown again; when its
  time is up, one with no file of its own is forgotten and one with a file stays hidden; no file is touched. This is
  tidiness, not access control: an item opened by its ref answers as the person's rights allow, hidden or not.
- **Nodes and claims.** A node is what one process has: its devices, sources, interfaces, networks and converters
  (`[node]` in `areyto.cfg`). A job records what it needs (its lane) and the jobs it waits for; a job whose required
  job of the same item is still to run is `waiting`, and queued once that one ends. A node claims only jobs it can
  run, reading the lanes present and then only its own lanes' jobs, for a lease it renews while they run, so nodes
  sharing a catalog never run one job twice and a job whose node stops runs again elsewhere. One node at a time holds
  the `leader` lease for work that must run once, such as forgetting the `temporary` items whose time is up. A worker (`areyto worker`) is a node with
  no catalog: it claims through the server's API with a key holding `node.work`, reads bytes from a mount it shares
  or through the stream API, asks the node for the format an enricher reads, and sends results back; a GPU box beside a
  NAS needs no shared database.
- **The catalog.** In the database a coqui-db location names (a file, memory, a server), through coqui-db's records
  alone: areyto writes no SQL and knows no database. Claims and leases are judged on the database's clock, so nodes on
  several hosts sharing a catalog agree on when a claim lapsed. Items, entities, relations, places, links, people's
  state, collections and their members, nodes, playlists, settings, facet definitions, people's records, entries, the
  audit, leases, facet values, times, jobs and events (kept an hour at most) are coqui-db records: each model's fields
  are typed columns, a nested field one column in Guatiao's wire encoding. A provider's record is kept field by field, each value once: a scalar field as a facet
  value of its layer, ids, people, positions, artwork and children as rows of their own, and any other field whole in
  a row. A provider may declare tables of its own in `describe` (`RecordDecl`, from a Guatiao schema): the catalog
  makes one per declaration, adds a column a later version adds, and for any other change makes it again and has the
  items concerned scanned or enriched again; a field annotated `x-facet` is that facet's value. A table outlives its
  provider's removal, and is read and cleared with its items, until it is dropped. The built-in content types each
  keep a row per probed file (`photo` for pictures, `file` for the others), the labeller a score per label and the
  dissector a row per protocol path and per flow; a provider whose fields are all facet values, parts or places
  declares none. An
  instant is kept exactly, to the nanosecond, from the year 0000 to 9999: in a column as whole Unix seconds and the
  nanoseconds after them, side by side, nested in a field whole. A catalog of an older layout is converted
  when a newer build opens it, and an older build then refuses it: back it up first. One of a layout older than the
  build has steps for is refused, naming its version, and left as it was.
- **Several frontends.** One process serves a catalog its database cannot share (a file; it holds a lock beside it);
  where the database announces changes to its listeners, several `areyto serve` processes share one, each in its roles
  (`web`, `worker`): tickets are signed with a key in the catalog, events go through an `events` table whose ids the
  database announces as they commit, and every process
  tries for the `leader` lease; keys, accounts and grants are catalog records. Play sessions and scan tasks stay per
  process ([Deploying](deploying.md)).
- **Content fingerprints.** Duplicates are found by a fingerprint of three 1 MiB samples of each file (its start,
  middle and end) and its size, never by reading a file whole.
- **Bytes are proxied.** A client never reaches a source: the server opens the item's bytes (a part's are its slice)
  and serves them with ranges. A stream URL carries a short-lived ticket bound to one item, which is all a player or a
  play target holds; stopping a session revokes it. An item is named in a path by its ref, an encoding of its id, so
  no source path reaches a URL.
- **Settings are forms.** A provider's settings, a library and a source are edited as values; each form comes from its
  schema, so the server never hand-writes a settings screen. A field the schema marks as secret is shown as `[redacted]`,
  and saving the form so keeps the one stored, unless where it is sent to changed: then it is typed again.
- **A library names its sources; a source may say what all it holds.** Films kept in a folder of their own need no
  library of their own: the folder is a second source of the same library, and its setting's `values`
  (`[{"facet": "genre", "value": "kids"}]`) are carried by every item read from it, in a layer of the source's own
  (`source:<id>`), so a filter still finds them. A container (a series, a season) carries a value when every item in it
  comes from a source that says it. Changing the values on `PUT /api/v1/sources/{id}` rewrites them on the items
  already read without reading a file; a person's rejection of one outlasts it. A facet no loaded provider fills is
  refused.
- **Removing a library or a source from one never touches a file.** `DELETE /api/v1/libraries/{id}` removes its items
  a batch at a time, then the entries of the sources no other library names, then its setting last, so a request cut
  off half-way can be made again; a `PUT` that drops a source removes what came from it and the containers left empty.
  Both are refused (409) while a scan of the library runs here, and hold scans until they end; a scan that waited
  reads the library again when its turn comes, so it scans nothing back. A job already running on an item removed
  finds its claim gone and drops its answer.
- **An item whose file is gone stays until somebody clears it**, with its ratings, places and lists: the file may come
  back, and then it is the same item. So does one whose file no extension reads any more. Its page says so,
  `GET /api/v1/libraries/{id}/missing` lists such items, and `DELETE` on it takes them out of the catalog. A folder
  that lists no file at all, as a disk that is not there does, makes nothing missing unless everything is scanned again.
- **Scans run as tasks**, one at a time; the request answers at once and the report follows. A library is also scanned
  by itself, by the leading node, a day after its last scan ended, or as long as its `settings.scan_every_s` says (five
  minutes at least; 0 turns it off); starting a server scans nothing. A source that lists no file at all where it had some,
  as a disk that is not mounted does, is left as it was unless the scan is full. A scan reads an entry
  that is new or whose stamp changed; an unchanged one is read again when a content type or metadata provider covering
  it declares a newer `reader_version` than the one its source's entries were last read with, so a provider's fix
  reaches the files it failed on or declined. Each source keeps the highest version every scan declared, so a node of
  an older build in a mixed fleet reads nothing again. An operator reads every entry again with
  `POST /api/v1/libraries/{id}/scans` and the body `{"full": true}`; no body, or `{}`, is a normal scan.
- **Events** (an item added or changed, a task done, a play session's state) go out on a WebSocket, numbered so a
  client can tell it missed some; a session's events reach only its owner and managers. One who no longer sees an
  item that changed hears only that it left their view (`item.left`), with its ref and nothing more.

## Layout

| path | what |
| --- | --- |
| `crates/areyto-api/` | the kinds an extension implements and the values that cross them |
| `crates/areyto-core/` | the index, facets and query, scanning, pairing, jobs, chains, the play broker |
| `crates/areyto-server/` | the `areyto` server: loads extensions, serves the API, streams and proxies |
| `providers/<group>/<name>/` | one extension each, its loadable `plugin/`, and a program it ships |
| `clients/app/` | the Flutter app |
