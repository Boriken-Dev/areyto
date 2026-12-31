# Deploying

An areyto catalog is served by one process, or, where its database announces changes to its listeners (a database
server), by several processes behind a load balancer. Every process is `areyto serve` with its own `areyto.cfg`; what each does is its `[server] roles`.

## One process

The default: the catalog is a file in the state directory (`[database] path`, default `catalog.db`), and one process
serves it in both roles.

```toml
[server]
listen = "0.0.0.0:8650"
state_dir = "/var/lib/areyto"
```

`areyto serve` holds `<catalog>.lock` beside the file while it runs. A second `areyto serve` on the same file is
refused ("its database does not support several processes at once"): its play sessions and events would not reach the
first one's clients. Several processes need a database that announces changes to every connection, as a server does. `areyto worker` processes on other hosts may still help it (below).

Items' pictures, as the API fits them to the sizes clients ask, are kept under `<state_dir>/artwork`: a cache, each
picture made again when it is missing, a changed file making new ones. Nothing prunes it; removing the folder while
the node is stopped only costs making them again. Each process keeps its own.

## Several frontends on one database server

Give every process the same catalog, a coqui-db location of a database server:

```toml
[database]
location = "postgres://areyto@db.lan:5432/areyto?sslmode=verify-full"
password_file = "/etc/areyto/db.password"   # read and trimmed; never printed

[server]
listen = "0.0.0.0:8650"
state_dir = "/var/lib/areyto"
roles = ["web"]

[node]
id = "web-1"                                # unique per process
lease_s = 60
```

`[database] path` and `location` are exclusive. A location's relative file is taken from the configuration file's
folder, and a location is printed with its password hidden.

### Roles

- **`web`** serves the HTTP API, the event stream and the health routes, and runs the scans it is asked for. The scans
  nobody asks for run on the process that holds the `leader` lease, whatever its roles.
- **`worker`** claims queued jobs (hashes, enrichers) and runs them on this host's `[node] devices`, asking again
  every `[worker] idle_s` seconds (default 5) when none is left. It also runs the lookups of the metadata providers
  that reach a service or another catalog, each at its own pace ([Metadata from other catalogs](metadata.md)). Idle-priority jobs wait for the compute profile's
  idle hours, counted in UTC.

The default is both. A process with neither is refused. A scan in a process without `worker` enters its items and
queues their jobs, and its report says how many (`jobs.queued`, counting those waiting for another job of their
item); a process with `worker` runs them. A typical layout
is two or more `web` processes behind the balancer and one `worker` per host with the devices the enrichers want.
Claims are exclusive, so any number of workers share the queue and a job whose worker stops runs again elsewhere.

Every process tries for the catalog's `leader` lease, whatever its roles: when the leader stops, another holds the
lease within one `lease_s` of its lapsing.

### The log of plays

The node keeps, for each person, when they played what, how far they got and on which device, and only they can read
it (`GET /api/v1/plays`) or remove it. `[server] plays_days` says how many days it is kept (default 365; 0 keeps none
and removes what there is). Give every process sharing a catalog the same value.

### What the processes share

- **Events.** An event one process sends is kept in the catalog's `events` table and its id announced to the
  database's listeners as it commits; every `web` process listens, and delivers it to its own WebSocket clients, so a client hears a scan run
  by any frontend. An event's `seq` is its id in the catalog: it grows, but skips the ids of events a client does not
  hear. After a lost connection a process reads what it missed from the table, which keeps an hour of events.
- **Tickets.** A stream ticket is signed with a key kept in the catalog, so any frontend streams with a ticket another
  issued, and a ticket revoked by one (a stopped play session) is refused by all.
- **Settings.** Sources, providers and libraries are catalog records; a `web` process rebuilds its providers within
  a few seconds of another changing them, and a `worker` before it next claims.
- **People and rights.** Bearer keys, password accounts and grants are catalog records: a key `areyto key` makes
  with any process's configuration opens every frontend at once, and one rotated or removed (`areyto key --rotate`
  or `--remove`, or their routes) through any process is refused by all from their next request. A name is one
  account across keys and passwords, however many processes make it at once. Grants are the catalog's
  (`areyto grant`) unless `[access] grants` in `areyto.cfg` sets them; then that list is the grants and
  `areyto grant` is refused, so give every process the same one. Sign-in tries are counted on the catalog, so
  `[access.throttle]` holds across the frontends (give them the same one). Nothing is kept on a filesystem the
  processes share.

### Accounts that cannot be used

An account is closed, and everything it was given is refused, when its record is damaged, or when it shares a name,
an id, a key or a certificate pin with another: nobody can say whose it is, so both are closed and the others sign
in as ever. `areyto accounts`, and `GET /api/v1/accounts` with the right `manage`, list every key and password
account and every certificate pin that cannot be used, and why; no key, password or hash is shown. `areyto key
--remove NAME`, `areyto password --remove NAME` or `areyto certificate --remove NAME` takes it away (both, where a key
and a password account share the name), and it can be made again.

A new catalog file is its owner's alone on Unix (mode `0600`, and so are the files SQLite makes beside it): run every
process that shares it as that user. A file already there keeps its permissions.

### Known gaps

- **Play sessions and scan tasks belong to one process.** `POST .../play`, `GET`/`DELETE /api/v1/sessions` and
  `GET /api/v1/tasks/{task}` answer only on the process that started the session or the scan. Route a client to one
  frontend for these (session affinity on `/api/v1/sessions`, `/api/v1/items/*/play` and `/api/v1/tasks`); the
  events they send reach every frontend.

TLS, a proxy in front and signing in from elsewhere have [a page of their own](proxy.md).

## The app in a browser

Build the app for the web from `clients/app` (`dart run guatiao_intake:web`, which makes the module the settings'
forms need, as `clients/app/README.md` says, then `flutter build web --release --no-web-resources-cdn`, which keeps
every file on the node rather than fetching CanvasKit from a CDN), copy `build/web` beside the configuration, and
name it:

```toml
[server]
site = "site"                               # relative to the folder areyto.cfg is in
```

Every path outside `/api/` is then the app: a file of the build when one has that name, else its `index.html`. The
app signs in to the node that served it. Its pages carry a `Content-Security-Policy` allowing only the node's own
files and API: a build that fetches CanvasKit or fonts from a CDN is refused them. The app's deferred parts
(`main.dart.js_N.part.js`) are scripts of the node's own, which `script-src 'self'` allows. 

The files are sent compressed to a browser that takes gzip, and it keeps them, asking at each visit whether they changed.

To mount the node under a path of a proxy, give `public_url` that path (`https://host/areyto`) and have the proxy take the
path off before it passes a request on. The page's `<base href="/">`, as Flutter builds it, then becomes `/areyto/`, and the
app takes that as its node.

## The map and its tiles

The app's map draws the node's first tile set. With nothing set up that is **OpenStreetMap's standard map**
(`areyto-tiles-xyz`), fetched by the node from `https://tile.openstreetmap.org` as people look at the map, and kept
in the cache folder (`areyto/tiles/tile.openstreetmap.org`, 256 MiB at most) for as long as the service says. That is the
user's cache folder; a system service has none, so it is the unit's `CacheDirectory=` or `/var/cache`. Name another with
the setting `kept_in`: a node that cannot write there keeps no tiles, and says so once in its log.

**What the tile service sees**: the node's address, and which parts of the map are looked at (each tile's zoom,
column and row, and when). It never sees who is looking, nor any item, place of an item or anything else of the
catalog: tiles are asked by the node, with one fixed `User-Agent` naming areyto, and carry no person's name, key,
cookie, address or header. A tile kept is not asked again until it is due, so the service sees fewer requests than
people make. The node keeps to [OpenStreetMap's tile use policy](https://operations.osmfoundation.org/policies/tiles/):
nothing is fetched ahead or in bulk, at most two requests go at once, and a refusal stops every request for a while.

The online map is the settings of the provider `areyto_tiles_xyz`, set through the API (`PUT
/api/v1/providers/areyto_tiles_xyz/settings`, the right `manage`), and changed without a new
build:

- **Another service**: `{"address": "https://tiles.example/{z}/{x}/{y}.png", "title": "...", "attribution": "...",
  "copyright": "https://tiles.example/terms", "max_zoom": 18}`. Give its credit with it: the map shows what
  `attribution` says.
- **A map of your own, without the network**: set up `areyto_tiles_pmtiles` with a PMTiles file (`{"path":
  "/srv/maps/world.pmtiles"}`). A tile set someone set up comes before one that works with no settings, so the file
  is drawn and the online map is asked nothing while the file answers.
- **No online map at all**: `{"enabled": false}`. The provider is then not built, and no request leaves the node for
  tiles; the map says it has no tile set and draws the places on a plain background.

## Play on a receiver

Install a receiver plugin alongside the node's other plugins. The Google Cast plugin is
`cibucan-chromecast-plugin`. The device fetches the item's ticketed address from `server.public_url`, so set a URL
it can reach and, for HTTPS, a certificate it trusts. Install an output provider, converter engine and outlet when
the device needs a converted listing. Each receiver fetches the selected original or converted item itself.

A person needs the right `play.cast` (beside the `play` that all playing needs). The target needs `net.connect`,
which the default play profile allows. The device is not authenticated by the Cast plugin. Its access is limited to
the ticketed item and its artwork during playback.

To add a device by address, put a `[[plugins.receivers]]` entry in `areyto.cfg` with `provider = "cibucan_chromecast"`
and `addresses = ["192.168.1.50"]`, then restart the node. The provider asks the device at that address for its id.
The device appears as a destination in `GET /api/v1/items/{ref}/targets` for people whose cast rights and profile allow it.

## Films and sound converted as they are watched

A browser plays few of the formats films are kept in. The video and audio libraries offer what a node can make of such
an item beside the original, and make it while it is watched: a playlist (HLS) of the whole item, whose two-second
segments, or a little longer, are made when a player asks for them, from any place.

What costs least is offered first. A picture the browser plays is handed on as it is and only its sound converted, at a
small part of what encoding a picture takes; a picture is encoded again only when the client plays none like it, or
asked for less (a height, a rate). An item nobody has probed yet is offered as it is only.

The video library reads the tracks and length of Matroska, WebM, MP4, QuickTime, AVI (OpenDML's too) and MPEG program
streams (`.mpg`, `.mpeg`, `.vob`); a transport stream is listed without them, so it is offered as it is only.

A film that is cut short, or odd at one place, keeps what can be read of it, and the scan says what was not: a Matroska
film plays up to where it ends, and one cut before its index of places is converted with its picture encoded. An MP4 cut
in its media is offered as it is only. Damaged tracks or a damaged movie box are reported as a failure.

Films in
AVI and program streams are converted with these limits:

- the picture is always encoded again, never handed on, whatever its codec; the sound is handed on where a segment
  carries it (AAC, MP3, MP2, AC-3, E-AC-3);
- the subtitle tracks inside them are listed and not given; subtitle files beside them are;
- an AVI with no index, or a program stream whose clock begins again part of the way through (a disc's parts joined
  into one file), is offered as it is only.

A node needs, in a folder of `[plugins] path`:

- the video or audio provider library, which plans and cuts the pieces;
- a converter engine, such as `cibucan_ffmpeg` with the FFmpeg libraries it needs beside it;
- `cibucan-hls-plugin`, which writes the playlists.

Without one of them, items are answered as they are. `GET /api/v1/conversions` says what the engines here do: they are
asked in the background when the server starts, which takes seconds for one that proves its devices.

What concerns the node is in `areyto.cfg`:

```toml
[convert]
enabled = true          # false: nothing is converted
at_once = 2             # conversions at once; default a quarter of the processors, at least 2
cache_mb = 2048         # disk cache in MiB, at least 256 to hold one maximum-size piece
```

What concerns films and sound is in the settings of the outputs, set through the API with the right `manage`: `PUT
/api/v1/providers/areyto_output_video/settings` and `PUT /api/v1/providers/areyto_output_audio/settings`.

```json
{"device": "software",
 "sizes": [{"name": "720p", "height": 720, "rate_kbps": 3000},
           {"name": "480p", "height": 480, "rate_kbps": 1200}]}
```

`device` is where pictures are encoded, and the engine chooses when it is absent.
Changing the video output settings restarts what viewers are watching when their players ask for playback again.

A film's subtitle tracks, and the subtitle files beside it, are read 30 seconds at a time as a viewer reaches them
([Subtitles](kinds.md#subtitles-a-stretch-at-a-time)). The engine reads them as it is set, in its worker program where
it has one; `[convert] at_once` bounds how many stretches are read at once, a count apart from the conversions'.

With `sizes`, the one playlist of a film lists its own size and each of these smaller than it, and the player moves
between them as its link allows. A size as tall as the film is offered when it takes at most three quarters of what the
film does. None is larger than the film, and with nothing to list beside its own size, or no `sizes`, the playlist holds
that one alone. Names are unique and the numbers above zero, or the settings are refused. A client that asks for a
height or a rate is given one size within it. A player that moves to another size has one conversion still: the size it
left finishes only the segments already asked of it.

Where no engine has hardware that encodes H.264, or `device` is `software`, a film with more than 1920 on its longer side
is converted to 1920: a processor makes a 4K picture slower than it plays, and each takes up to 2 GB of memory. One 1080p
conversion of a 4K film takes about 900 MB; set the service's memory limit to hold `at_once` of them.

A size's rate is what its picture and sound are held to together. The FFmpeg engine takes its sound's rate (its
`audio_kbps` setting, 160) out of it and gives the picture 200 at least, so a size under about 400 takes more than it
says. So does a size whose sound is handed on as it is and takes more than that setting.

- One conversion serves everybody who watches the same thing at about the same place. It keeps about 30 seconds ahead of
  them, and ends 30 seconds after the last segment was asked for.
- When `at_once` conversions run, one that nobody asked for 10 seconds makes room; else the answer is 503 with
  `Retry-After`, and players ask again.
- The segments are kept in `output-pieces` in the state directory, those unused longest going first. The same numbered
  piece of a film or song can be served from any making of the same offer, even when produced bytes differ.
  A file that changed is converted anew. Each web process has its own conversions and its own cache. Behind a balancer,
  send one viewer to one process, or each of them converts.
- The proxy must pass `/api/v1/items/…/content/…` like any other route. Its addresses hold a ticket, as a stream's do:
  keep them out of the logs you share.

## Health checks

`GET /healthz` answers 200 while the process answers; `GET /readyz` answers 200 `{status: "ready", node, roles,
leader, busy}` while the catalog reads and 503 otherwise. Neither needs a key. Point the balancer's health check at
`/readyz`. A process without `web` serves no HTTP.

## Workers on other hosts

`areyto worker` is a node with no catalog connection: it claims jobs through a server's API with a key holding
`node.work`, reads bytes from a mount it shares with the server or through the stream API, and sends results back. An
enricher that reads a format (a JPEG of a photo) is given it by the server, made as for a person and behind them.
Use it for a host that should not reach the database (a GPU box beside a NAS); use `roles = ["worker"]` for one that
may. Either kind works with either catalog.

```toml
[worker]
server = "https://media.example.org"
key_file = "worker.key"
```

It trusts the certificate authorities its host trusts and goes through the proxy its host names
([what the node asks of other servers](proxy.md#what-the-node-asks-of-other-servers)).
