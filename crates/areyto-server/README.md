# areyto-server

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_server/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

The areyto server, as the `areyto` binary: the one place clients, sources and play targets meet. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Configuration

`areyto` starts from `areyto.cfg`, which holds only what launching needs; libraries, profiles and people are
records in the catalog. The file is the one `--config` names, else the one `AREYTO_CONFIG` names, else the user's
`areyto/areyto.cfg` (`$XDG_CONFIG_HOME` or `~/.config`; `%APPDATA%` on Windows), else the system's (`/etc`;
`%PROGRAMDATA%`). None is a single node with every default.

```toml
[database]
path = "catalog.db"              # in the state directory; or `location = "<a coqui-db location>"`

[server]
listen = "127.0.0.1:8650"
state_dir = "/var/lib/areyto"    # default: the user's data directory's `areyto`

[plugins]
path = ["/usr/lib/areyto"]       # default: the executable's folder and its `plugins`

[[node.devices]]
device = "cpu"
concurrency = 2
```

A `.cfg` file is TOML unless its first line is `#!json`; `.toml` and `.json` files are read by their extension.
An unknown key is refused, naming the key; no refusal quotes a value. `areyto check` reads the file and prints
where the server would keep its state.

## Running

```sh
areyto key admin --group admin     # a bearer key for a new account, printed once
areyto serve                       # `listening on http://127.0.0.1:8650`
```

`areyto key --rotate NAME` prints a new key for the account, its groups kept, and `areyto key --remove NAME` removes
its key. Every process serving the catalog refuses the old key from its next request, so a leaked key is dealt with
while the server runs. `POST /api/v1/keys/{name}/rotate` and `DELETE /api/v1/accounts/{name}` do the same for a key with
the `manage` right. `areyto accounts`, or `GET /api/v1/accounts` with the same right, lists the accounts and says why
one cannot be used.

One process serves a catalog whose database cannot announce changes to it; where it can (a server), several processes serve one
catalog behind a load balancer, each in the roles its `[server] roles` names (`web`, `worker`); the deployment guide
(`docs/deploying.md` on the site) says how.

Keys, password accounts and grants are kept in the catalog. A fresh catalog grants the `admin` group every right;
`areyto grant group:staff read` gives others theirs, unless `[access] grants` in `areyto.cfg` sets the grants.
`areyto password NAME --group staff` makes a password account from a line of standard input; `POST /api/v1/sign-in`
with its name and password answers a token (`data.token`) that every route takes as its bearer until it expires or is
signed out. From
outside the node's network, `areyto certificate NAME --pin sha256:HEX` lets an account sign in with a client certificate a
trusted proxy forwards.

## What it serves

- **Plugins**: provider libraries from the plugin path, mapped only when they declare an areyto, coqui or cibucan kind;
  `GET /api/v1/plugins` says what loaded, what was skipped and why.
- **Libraries and sources** as records, each source's settings checked against its provider's schema (an unknown key
  is a `400` naming it), and every settings form made from a schema.
- **Items**: queries with facet counts, parts, map clusters, lines and tiles, the timeline and the graph; each
  person's own state of an item; the content types as they describe themselves.
- **Providers' records**: an item's record in each layer, the tables providers keep, and dropping one
  (`areyto records list|drop` too; `areyto records check` names a table of the catalog's that is not as it should be); a query can compare a provider table's column (`@r_type_pcap_flows.bytes>1000`).
- **Workers**: `areyto worker` is a node with no catalog. It checks in with a server, claims the jobs it can run
  (a GPU box beside a NAS), reads their bytes from a mount it shares or through the stream API, asks the server for the
  format an enricher reads, and sends back what they found, with a key holding `node.work`.
- **Scans** as tasks: `POST /api/v1/libraries/{id}/scans` answers at once, and the task's report follows.
- **Bytes, proxied**: `GET /api/v1/items/{ref}/stream` with a short-lived ticket or a key holding `play.stream`, with
  ranges; a part streams as its own slice.
- **Provider outputs**: `GET /api/v1/items/{ref}/outputs` lists representations and their addresses.
  `GET /api/v1/items/{ref}/content` gives the original or chooses by `format=` or `Accept`. For an offer in
  pieces it redirects to a ticketed outlet entry. The node checks every piece request, joins viewers of the
  same making and keeps completed pieces on disk.
- **Item details** include the content type's `page`, with badges and sections, or the item's detail facets
  when the type supplies no sections.
- **Playback choices**: `POST /api/v1/items/{ref}/playback` takes what a client plays and its limits and answers the
  ways this node can serve the item, best first; a page or section opens by itself in a browser
  (`/units/{n}`, `/files/{path}`), sandboxed, with the sign-in cookie or the item's ticket.
- **Films and sound converted as they are watched**, with a cibucan converter engine among the plugins: an HLS playlist
  of the whole item whose segments are made when asked for, the picture handed on as it is when the client plays it.
  `[convert]` turns it off and bounds it, and its `sizes` are what one playlist holds for a player to move between.
- **Play**: an item's targets for the person asking, their sessions (a `records` target's rows, a `pages` target's
  pages), and an audit of what left.
- **Events** on a WebSocket, each numbered, a session's only to its owner; where the database listens every frontend's clients hear
  every frontend's events.
- **Several frontends** on one catalog whose database listens: signed stream tickets any of them checks, events shared through the
  catalog, a background worker role, and the `leader` lease taken over when its holder stops.

Every route needs `Authorization: Bearer <key>`; every refusal is `{"error", "code"}`. An item is named in a path by
its ref, which every answer carries. The routes, their rights and answers are in `AGENTS.md`.

Answers and request bodies come in the format the client chooses, each written or read once from the model:

| Media type | Format |
| --- | --- |
| `application/json` | JSON, the default: no `Accept`, `*/*`, or a body with no `Content-Type` |
| `application/vnd.guatiao.wire` | Guatiao's wire encoding, as the catalog keeps models |
| `application/yaml` | YAML |

`Accept` chooses an answer's (by `q`, then order), `Content-Type` a body's; any other type is `406` or `415`, naming
these. Streams and tiles answer their bytes, and the event stream sends JSON text.
