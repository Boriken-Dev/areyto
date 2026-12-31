# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Everybody signed in has Settings in the app's account menu (`/settings`): their own sections first, then the server's
  for an account with `manage`. Signed-in devices is one of them, at `/settings/devices`.
- Settings' Hidden: what you hid for yourself, each with Show again.
- Settings' Playback: the language of sound and of subtitles you prefer, and when subtitles show, kept with your
  account (`GET`, `PUT /api/v1/account/settings`), so that it follows you to every device. What was picked while
  playing goes on while the player is open; the browser no longer keeps a subtitle choice of its own.
- Settings' You: your name, groups and what you may do; your password changed, or a new key made; your certificates
  removed. `PUT /api/v1/account/password` and `POST /api/v1/account/key` are a person's own; `GET /api/v1/account`
  says `may`, `groups` and `kind` too, and `GET /api/v1/account/certificates` says `taken`.
- Items whose files are gone, or that no extension reads any more: an item's page says so, a library's page in Settings
  lists them and clears them from the catalog (`GET`, `DELETE /api/v1/libraries/{id}/missing`).
- A device that cannot take an item is in the list of devices with why (`GET /api/v1/items/{ref}/targets`), and one
  that stopped answering is shown as away (`away` of a session's state). A session's state says `live`, `live_moves`
  and `behind_ms` too, so that a live item on a device has its live controls in the app.
- Playing on a device answers at once, and the session is `starting` while the device wakes; it waited for the device.
- A content type names the terms of its facets (`ContentTypeInfo::terms`), and the app shows the names in filters, lists
  and an item's page: games are browsed under Nintendo, then Game Boy Color, in place of `nintendo/gbc`.
- The app sets the server up, under Settings. Libraries are listed
  with their item counts and last scan, added by a name and where their files are, their folders added, changed and
  removed, scanned, set up and removed. Extensions are listed, each on or off and why, and set up by their own
  forms. Forms are drawn from the node's schemas, secrets never shown. The web build
  needs the forms' module (`dart run guatiao_intake:web`).
- The server's page in the app's Settings, and `GET /api/v1/server` and `POST /api/v1/jobs/retry` under it.
- People in the app's Settings: accounts added with a password or a key, their groups, password or key changed, signed
  out, turned off and on, removed; who may do what, by group and person.
- `POST /api/v1/accounts`, `PATCH`/`DELETE /api/v1/accounts/{name}`, `DELETE /api/v1/accounts/{name}/sign-ins`,
  `GET /api/v1/grants`, `PUT`/`DELETE /api/v1/grants/{subject}`; `GET /api/v1/accounts` lists the directory's signed
  in too. `DELETE /api/v1/keys/{name}` is gone: remove the account.
- `GET /api/v1/plugins` names each provider and says why one is off.
- `GET /api/v1/libraries/{id}/scans`: whether a scan of the library runs, and what the last one reported.
- A chapter's picture can be set from a time of the item and taken back (`PUT`, `DELETE
  /api/v1/items/{ref}/artwork/thumb?chapter=N`, `edit_metadata`), and a metadata provider can name chapter pictures
  (`ArtRef::slice`).
- A log of plays: each sitting of a person with an item, on their own player or a device. Its person reads and removes
  it (`GET`, `DELETE /api/v1/plays`), `played-within:30d` asks by it, and `[server] plays_days` says how long it is
  kept (a year by default, 0 keeps none).

### Changed

- **Breaking:** a game's kind is its platform (`ps1`, `gbc`, `wii`), with the platform's name and a card in the shape
  of its boxes, in place of one kind `game`. The next scan gives the games already in a catalog their platform's kind;
  their ids, marks and places stay.
- **Breaking:** options and settings that take a few values or a path say so in their schema, so a form offers the
  choices and an unknown one is refused by name: replay's `timing` and `profile`, Wireshark's `pace`, and the paths of
  the files source, the export, Wireshark's pipes, GeoIP, GeoNames and PMTiles. GeoIP's `date` and PMTiles' `title` and
  `attribution` are absent, not empty, when not set (`Database::open`, `PmTiles::open` take an `Option`).
- **Breaking:** the catalog is at records version 15. One of version 14 is brought up as it opens, every row but its
  leases kept, and the server says how long that took. An older build no longer opens it. What a scan read each
  source with is a table of its own (`Store::readers`), no longer the `scan_readers` setting (`scan::READERS`).
- **Breaking:** leases are coqui-db's (`DbStore::leases`, `nodes::LEADER`): `Store::hold_lease`, `release_lease`,
  `lease_holder` and the `lease` module are gone.
- **Breaking:** an enricher asks its item in a format (`EnrichInput::convert`), and the node makes it as it makes what
  people are given. `frames`, `frame` and their types are gone, and `EnricherInfo::input` says `record`, `bytes` or the
  format read. Rebuild enricher plugins with this version. `labels`, whose every job failed for want of a picture, asks
  for a JPEG.
- A job whose form nothing gives is `blocked` with the reason, and one that cannot be made now is queued for later.
  Every blocked job is looked at again when a node builds its providers. A job waits behind whoever is watching.
- A worker on another host asks the node for the form, at an address whose ticket opens that format of that item. Update
  the server and its workers together.
- Cancelling a capture's replay stops it also when the helper already holds every frame: a short capture went on being
  sent to its end. A cancelled replay is no longer reported as failed.
- The map refuses a zoom past 30 whatever `max_zoom` is set to; one past 31 overflowed.
- The app's sizes, rates, sign-out questions and search box are caney's: a rate reads `5.6 Mbit/s`, a question's button
  takes no press for its first half second, and Escape clears the search.
- What the export, Wireshark and replay targets did each in its own way is in `areyto-kit`: `feeding`, and
  `capture::pace` with `Timing` and `Pacer`, which leave `areyto-target-replay`.
- A capture's flow keys, its item kinds and the services file's names are `areyto-kit`'s `capture::flow`, `capture::kind`
  and `network`, and an enricher's walk over a capture is its `capture::job`. `flow` leaves `areyto-content-pcap`,
  `parse_services` leaves `areyto-vocabulary-basic`, and `MAX_FLOWS` leaves the two capture enrichers. No provider
  depends on another.
- Games read the header of Wii and GameCube discs, WBFS files too: their title, code and maker. A disc image in no
  console's folder is known by it. The next scan reads such files again.
- `areyto_api::testing::Folder`: a folder of a test's own, gone when the test ends or fails. The providers' tests use it;
  the tile tests left theirs behind.
- **Breaking:** a play target's `fit` answers what its destination takes, an `OutputAsk`, in place of `direct` and
  `needs_format`; `PlayRequest` and `SessionState` say more. Rebuild play target and output plugins with this version.
- macOS's `._` files beside others are no items of their own, and a scan reports the parts of a changed item as changed;
  a full scan reported every chapter of every film as new.
- A scan says which files a source passed over because their names are not UTF-8 text; they were skipped in silence.
- A scan leaves a source that lists no file at all as it was, and says so: a disk not mounted had every one of its files
  marked gone, and read again once it was back. A full scan takes it at its word.
- A stream ticket is coqui-access-kit's. One asked for under a sign-in names the session and no longer the account, and
  those given out before open nothing.
- A library whose metadata `order` nobody chose keeps none and follows the build's, so a kind of place a later build adds
  is asked too. It kept the order of the day it was made.
- A provider's and a source's settings are checked against its schema before they are kept, and a field it marks secret is
  answered as `[redacted]`. Sent back so, it keeps the stored one; where the address it is sent to, or the source's
  provider, changed, it has to be typed again. What no schema describes is hidden too.
- A picture whose longer side is over 1920 is encoded with 1920 at most where the node has no hardware that encodes
  H.264: a 4K one was made at less than half the speed it plays, and could take all of the node's memory. A client that
  plays the file as it is still gets all of it.
- A viewer who moves to another size of a film ends the conversion of the one before at once, which ran on beside it for
  up to three more pieces.
- The conversion engine's worker is found beside its plugin.
- **Breaking:** `GET` and `POST /api/v1/sign-in` and `POST /api/v1/sign-in/certificate` answer coqui-access's
  `SignInReply`, refusals included: `{kind: "more", methods, next, certificate}`, `{kind: "done", data}` with the
  token, seconds, name, rights and device in `data`, or `{kind: "refused", reason, ended, again_in_s}` with the status
  they had. The reasons are that library's words: `failed` (was `unauthorized`), `certificate_expired` (`expired`),
  `certificate_not_enrolled` (`unpinned`), `too_many_attempts` (`too_many_tries`). The first question answers `done`,
  with no token, to somebody whose cookie or bearer still stands, and renews the cookie. Every other route answers as it did.
- A refused sign-in takes `refusal_s` from when its tries' wait is over, so its time no longer tells an account kept
  here from one of the directory's after the fourth failure.
- A sign-in that could not be judged (503 `unavailable`) is answered no sooner than a refused one.
- A sign-in refused for too many tries says how long to wait, in `again_in_s` and in `Retry-After`: the whole window
  where a shorter time would tell of other people's tries.
- A sign-out that did not succeed is said to have failed, with Try again, and that the browser is still signed in; the
  app went on to the sign-in screen as if it had.
- The app's player begins a film it has no measure of the link for at the size 3 Mbit/s carries, and no longer at the
  smallest. Where a browser gives the full screen to the picture alone, as on an iPhone, the player's full screen button
  asks for that one.
- In the app a dialog, a sheet or a menu closes at Back before the page does, the browser's Back included. Choosing a
  section the browser's history already shows goes back to it, and adds no entry.
- The app uses Caney's shared sign-in backend for offers, refusals, and waits. When the flow gives up an attempt,
  it aborts the request and clears any leftover browser session before asking again.
- To a node that answers signing in in a newer way the app says that it is newer, and to anything else at the address
  that no sign-in was found.
- A piece of a film or song is made once and served to anyone, after a pause, a seek back or a restart; a piece may be
  up to 256 MiB. A request has 60 seconds in all.
- `POST /api/v1/items/{ref}/playback` offers a picture at another size through the item's outputs alone; the node itself
  fits only the pages of a sequence.
- `areyto-api`: `Choice::limits` and `Size::limits` are maps by measure name, so a measure of any medium reaches the
  client; `OutputInfo::pieces` says an output needs an outlet; `Offer::varies`, for pieces, says whether one made
  again can stand in for the first.
- `Cargo.lock` names what a build with the documented `--features coqui-access-ldap/gssapi` needs, so such a build works
  from the vendored crates with no network. No other build takes more.
- Built on newer revisions of Guatiao, coqui-access, coqui-db, coqui-peer-tls, coqui-syshttp, anycfg and cibucan.
  Sign-ins already given out stand.
- An account that cannot be used is closed: one whose record is damaged, and every one that shares a name, an id, a
  key or a certificate pin with another, a key and a password account included.
- A hop in a trusted proxy's address header may carry a port, which is left out (the address was unknown, and so held
  to the rules of an unknown one), and `client_address_header = "forwarded"` is read as RFC 7239.
- Lowering `[access] sign_in_s` also shortens the sign-ins already given out, from when each was made.
- On a Unix machine with no certificate authority, plain `http` requests are now sent; an `https` one fails naming
  the system's certificate store.
- A new catalog file is readable and writable by its owner alone on Unix. One already there keeps its permissions.
- The app offers every way to sign in that the node offers from where you are (`GET /api/v1/sign-in`), in the node's
  order: a password (or a key typed in its place) and a client certificate, where it asked for a password even when the
  node would refuse one. It says why a sign-in was refused and counts down a wait the node names. A page its node
  served offers no way to another node.
- The app is built on a newer revision of caney: up and down in a text field on a page whose text can be selected move
  the caret, where they raised an error.
- The app's player is caney's `PictureFrame`. A mouse over its bars keeps them and a move brings them back; OK or an
  arrow reaches them, with the keyboard on play, and with a remote Back closes a list, then the bars, then leaves. The
  chapters, how it plays and the subtitles are lists over the picture, at the side of a wide window. Captions keep
  clear of the top bar too, and Escape leaves the player. The bars go by themselves while a remote or a keyboard is in
  them too; the next key brings them back.

### Added

- The app plays an item on a device the node can cast to. A button on the player page lists the devices and moves what
  plays there, from where it is; the page's transport then drives the device, and Play here brings it back. A bar at the
  foot of the app shows what is on a device, signing in takes it up again and signing out stops it. A device is no
  longer a chip over the player.
- An item is sent to a device to stand paused (`paused` of `POST /api/v1/items/{ref}/play`), and a session says where
  it plays, whether it is the asker's own and how old its position is.
- The node plays an item on a receiver (`cibucan_receivers`), with the same format and conversion choices it offers
  browser players. A session takes commands, keeps the person's place and tries the next choice when the device
  refuses a format.
- Ticketed item bytes, pictures and pieces are read from another origin, as a receiver's page reads them.
- The chapters of a film have pictures, `GET /api/v1/items/{ref}/artwork/thumb?chapter=N`: the first picture of the
  chapter that is not blank, made when it is first asked for and kept. An item says by `chapter_art` whether its
  chapters may have one. An output says by `OutputInfo::selectors` that it gives a slice of an item alone, and is asked
  for one by `OutputAsk::selector`.
- A client certificate nobody pinned signs in as the directory account it names, where `[[access.certificate_match]]`
  says how and the proxy checks certificates against an authority.
- `areyto records check` names what of the catalog's tables is not as this build keeps it.
- `areyto-kit`: `web::Client::look_up` asks a service whose search takes its question as a body.
- A library is scanned again by itself a day after its last scan, or as often as its `settings.scan_every_s` says; 0
  turns it off.
- The capture replay's isolated interfaces, Wireshark's folder of pipes and the picture labels' model folder are settings
  of their providers. The environment variables stand where a setting is absent; what names a program or a library to
  run (`AREYTO_REPLAY_HELPER`, `ORT_DYLIB_PATH`) is no setting.
- Every photo opens in a browser, at the size of the screen. A camera's raw is shown as the picture its camera put
  inside it, a TIFF is decoded, and a HEIC is drawn from its tiles by the node's converter engine, a tile at a time. The
  app asks for a picture as large as the window and for a larger one when it is zoomed; one that cannot be drawn says
  which kind of file it is and why, and offers the file. The pictures library gives them as an output,
  `areyto_output_pictures`; what it makes is kept, and what all outputs keep may now take 256 MiB.
- Camera raws are catalogued under their own formats (`image/x-sony-arw`, `image/x-canon-cr2`, ...) and no longer as
  `image/tiff`. A scan reads the pictures again.
- `GET /api/v1/items/{ref}/content` answers an output's offer of one unit without `unit`, with an `ETag`.
- `areyto-kit`: `picture::Picture`, `Header`, `header`, `fitted` and `check_edge`, `thumbnail::written`; a picture made
  smaller is turned as its file says and keeps its RGB colour profile; TIFF is read.
- areyto has a mark of its own, a ring of dancers (`brand/`): on the app's tab and home-screen icons, its loading and
  sign-in pages, this repository's README and the documentation site.
- A film in AVI (OpenDML's too) or in an MPEG program stream (`.mpg`, `.mpeg`, `.vob`, MPEG-1's system streams
  among them) has its tracks and length read, and is converted as it is watched, from any place. Before, such a file
  had no tracks and no length, a `.mpg` was never converted, and a `.vob` was not catalogued at all. A scan reads
  these files again. Their picture is always encoded again; the subtitle tracks inside them are not given.
- The app shows subtitles: a button in the player lists a film's tracks, `c` turns them off and on, they are drawn
  over the picture in every way it is played. A forced track in the language of the sound shows by itself.
- A film's subtitle tracks, and the subtitle files beside it, are given 30 seconds at a time as what shows on the
  screen, text or pictures (`application/vnd.areyto.cues`), by the video library's second output,
  `areyto_output_video_cues`, listed by `/outputs`. It needs a converter engine that reads subtitles.
- `areyto-api`: `OutputInfo::accompanies`, for an output whose offers go with an item and are no way to play it.
- Units that an output reads with an engine are bounded to `[convert] at_once` at once, apart from the makings: a
  request waits for a place, then is answered `503` with `Retry-After`.
- `areyto accounts` and `GET /api/v1/accounts` [manage]: the catalog's key and password accounts, and why any of
  them, or a certificate pin, cannot be used.
- The settings that decide who receives a stored secret are marked in their schemas (`x-destination`,
  `x-secret-name`, `x-identity`): the address and trust of the Emby and TMDB providers, the database's location, the
  worker's server and a source's provider. A host that hides secrets with Guatiao's `redact` does not put one back
  after one of these changed.
- The video and audio providers describe their items and supply HLS offers through the shared
  `areyto-content-streams` library. Install `cibucan-hls-plugin` beside the engine. Set the device
  and film sizes on the output provider: `[convert]` in `areyto.cfg` takes neither. On-demand playlists use the content route.

- The repository: README, changelog, ignore rules and line-ending rules.
- `tools/sdk.lock`, the only source for the toolchain (Rust 1.100.0 with clippy and rustfmt) and the docs tooling
  (Python 3.14.7, MkDocs 1.6.1, Material 9.7.7, pymdown-extensions 12.3); `tools/build.py` installs them under a prefix
  of your choosing (`python3 tools/build.py sdk install --prefix DIR`) and `sdk check` holds `Cargo.toml` and the
  workflows to it.
- The documentation site (`mkdocs.yml`, `docs/`), built strictly, at <https://boriken-dev.github.io/areyto/>.
- Workflows: `test.yml` (on demand; Linux x86_64 and arm64, macOS, Windows) and `docs.yml` (the only one that deploys
  the site).
- `areyto-api`: the `areyto_output` kind, by which an extension says what it gives an item in and gives it: whole, by
  unit, or in pieces made on demand for a cibucan outlet, with what the node lends it (`areyto_lent`) and the pieces'
  making (`areyto_making`); `ContentType::page`, a type's own badges and titled sections; their contract suites and
  mocks. `areyto-api` now depends on `cibucan`.
- The server loads outputs and outlets from plugins. Item details include the type's `page`, and
  `/outputs` and `/content` discover and serve representations, including ticketed pieces made on demand.
  Playback appends the providers' offers to its choices. A full making service answers `503` with the
  `busy` code and `Retry-After`.
- `areyto-api`, the extension contract: nine Guatiao kinds (content types, metadata, sources, vocabularies, enrichers,
  converters, geocoders, map tiles, play targets) and six object kinds, with the models they exchange; an item's shape
  (`live`, `recorded`, `static`; `single`, `sequence`, `stream`, `container`), facets, entities, relations, times and
  places; the agreed spellings in `names`, `formats` and the closed list `needs`. Its `testing` feature has a contract
  suite per kind and a mock provider of each. `include/areyto_api.kinds.json` describes every kind for other
  languages.
- The documentation site's "Extension kinds" page and the Rust API reference under `/rust/`.
- `areyto-core`, the catalog's store: items and the facet values, entities, relations, times and places each source
  says about them, kept in layers so a rerun replaces only its own and a person's rejection outlasts it; one query
  model (`all`, `any`, `not`; hierarchies, boxes, spans, full text) with facet counts, the views a result fills, map
  clusters, timeline histograms and the graph; smart and manual collections. SQLite, built from source with FTS5 and
  R*Tree. It names no content type.
- `areyto-core`'s item index: scanning (sources diffed by stamp, entries recognised by the surest content type, shaped
  by their item kind and grouped into containers), pairing with metadata by a library's profile (candidates linked at
  its `auto_accept`, records merged in its order with provenance, a person's edits on top and written back only when
  `write_metadata` is on), icons from a chain of sources, enrichment and content-hash jobs on the devices a compute
  profile allows (concurrency per device, `requires` order, idle reruns after a model changes, nothing sending
  content unless allowed), duplicates by a content fingerprint that reads at most three 1 MiB samples of a file
  however large, playlists and each person's state of an item.
- `areyto-kit`, what providers share: a source's byte stream, or a key of the source lent to a metadata provider,
  read through `std::io`; errors that keep their meaning across `std::io` in both directions; and a written date
  (`2010`, `2010-07-16`, `2010:07:16 12:30:00`) as the span of time it names, and back.
- `areyto-content-pcap`, packet captures as items: pcap and pcapng recognised by their magic, ring-buffer files
  grouped into a capture session, and a probe of link types, interfaces, packet count and capture time that reads
  through a fixed buffer and refuses a block larger than it; each frame in file order, and flows keyed by their
  transport and endpoints, with the frames a key selects.
- `areyto-source-fs`, a local folder as a source: a walk in pages that resumes from a cursor, stamps from size and
  modification time, reads at any offset, extended attributes on Unix, writes that land whole or not at all, and
  keys that cannot leave the folder.
- `areyto-metadata-xattr`, metadata in extended attributes: `user.areyto.<facet>` read and written, and the
  `user.xdg.*` and `user.dublincore.*` attributes desktops write read as summary, labels, title and creator.
- `areyto-metadata-nfo`, Kodi-style NFO files: found beside a film, an episode or a series folder; titles, plot,
  year, genres, tags, studios, ids, cast and crew, dates and an episode's season and number read; and written back
  changing only the elements the record speaks for.
- `areyto-content-audio`, audio as items: FLAC, MP3, MP4 audio, Ogg Vorbis and Opus, and WAV told by their first
  bytes; tags and stream properties through `lofty`; a file with a cue sheet beside it or inside it (a FLAC
  `CUESHEET` comment or block) is an `album` of `track` parts, an M4B an `audiobook` whose chapters are its table of
  contents.
- `areyto-metadata-cue`, cue sheets beside audio files: the album's title and performer, and each of the file's
  tracks as a part of kind `track` with its title, performer and time from its index to the next track's.
- `areyto-content-pictures`, pictures as items: JPEG, PNG, TIFF and RAW, WebP, HEIF, AVIF and GIF told by their
  first bytes; a RAW and its JPEG grouped into a stack; the time taken, camera, lens, focal length, aperture and
  ISO from EXIF; and, as embedded metadata, the GPS point the picture was taken at.
- `areyto-content-books`, books and comics as items: EPUBs as reflowable sequences of sections with their table of
  contents, direction and series; CBZ comics as fixed pages in pairs after the cover, with covers, double pages and
  bookmarks from `ComicInfo.xml`, placed in their series, volume and story arc; CBR and PDF recognised.
- Nodes and claims (`areyto-core`): a node registry (`nodes`: devices, sources, interfaces, networks, converters),
  jobs that record what they need and which jobs they wait for, claims a node renews while it runs them (one IMMEDIATE
  transaction each, so nodes sharing a catalog never run a job twice; a lapsed claim returns its job), and named
  leases (`lease`, the `leader`). The scheduler runs through claims. A file catalog uses WAL and waits on locks.
- The server's `[node]` (id, interfaces, networks, converters, `lease_s`), recorded at start, with the `leader` lease
  held on its own connection; `/healthz` and `/readyz`, answered without a key.
- Remote workers: `areyto worker` checks in with a server, claims the jobs it can run, reads their bytes from a
  source it mounts itself or through the stream API, renews its claims and sends back each result, with a key
  holding the new right `node.work`; the server's routes `nodes/{id}/checkin`, `nodes/{id}/claim`,
  `jobs/{id}/renew`, `jobs/{id}/result` and `jobs/{id}/fail` take an answer only from the claim's holder. The core
  describes a claimed job for a node with no catalog (`jobs::describe`, `Work`) and writes its answer
  (`Scheduler::accept`). `PluginHost::register_local` adds providers a host links.
- `areyto-content-games`, games as items: cartridge images, zipped images and disc images filed under their
  platform (23, Atari 2600 to Nintendo 3DS) by extension, archive entry or folder, with the platform's maker,
  generation and launch year as facets; GoodTools and No-Intro names read for title, regions, languages, revision,
  disc and dump flags; a cue sheet's tracks and later discs as parts; cartridge headers (iNES, Game Boy, Advance,
  DS, Nintendo 64, Mega Drive, Master System and Game Gear) read for the internal title and code, inside ZIPs too.
- `areyto-content-video`, videos as items: movies, episodes placed in their seasons and series, and other videos,
  told apart by their release names; subtitles and further discs as parts; tracks, codecs, languages and length
  from Matroska, WebM, MP4 and QuickTime, passing over the media data.
- `areyto-vocabulary-basic`, the first vocabularies: film genres with the spellings they come in, IANA's service
  names as the system's services file lists them (or a file its settings name), found by name, alias or port, and
  the tree of network protocols as paths (`eth/ipv4/tcp/tls`).
- `areyto-enricher-pcap-dissect`, the first enricher: a capture's frames classified as protocol paths, DNS, TLS,
  HTTP and FTP told by their content, server names, flows as parts selected by their key, hosts and who talked to
  whom by bytes, and credentials in the clear marking the capture secret.
- `areyto-enricher-labels`, labels for photos from MobileNetV2 on ONNX Runtime, loaded at run time and never linked:
  on the CPU, or on the NPU or GPU a job names, failing with the reason where the runtime cannot serve it; the model
  and the runtime fetched by an example into `$AREYTO_MODELS`, each checked against its pinned SHA-256.
- `areyto-kit` feature `fetch`: a file downloaded once from a pinned address and kept only when its SHA-256 and size
  match.
- `areyto-tiles-pmtiles`, map tiles from a PMTiles archive on this machine, described by its header and metadata,
  compressed tiles answered decompressed; an example fetches a small world map to start with.
- `areyto-tiles-xyz`, map tiles from a tile server addressed by a `{z}/{x}/{y}` template, on with no settings as
  OpenStreetMap's standard map (credit and copyright page included), so the map shows a real map out of the box. It
  keeps to the service's tile use policy: one fixed `User-Agent` naming areyto and its repository and nothing of who
  asked; HTTPS unless the service is on the same machine; a tile only when a map asks for it; each tile kept on disk
  as long as `Cache-Control`/`Expires` say (a week when they say nothing), then asked again by `ETag` and date; a tile
  fetched once however many ask, at most two requests at once; a kept tile past its time answered while the service
  cannot be reached; a refusal (`403`, `429`) waited out longer each time, with one log line a pause; kept tiles under
  a limit (256 MiB), the longest unused going first; coordinates outside its zooms, an answer that is no picture and
  one past 1 MiB refused. `{"enabled": false}` turns it off; another `address` uses another service. The privacy of
  it is in its README and in the deploying page.
- `areyto-api`: `Tiles::fresh_tile` (optional), a tile with how long a copy stays good (`Tile { image, fresh_s }`);
  `TilesInfo::copyright`, a page spelling the credit out; `error::off`/`is_off`, a provider turned off by its settings.
- `areyto-kit` `web`: `Client::ask`, a `GET` answered whatever its status, with its headers and extra headers of the
  request's own; `Reply::fresh_s`, how long an answer stays fresh by `Cache-Control` and `Expires`.
- The app's words can be selected and copied on every page and in its questions and filters: by a mouse's drag and
  Ctrl+C, or a held finger. Not in the player or on the map, where a drag moves what is shown.
- The app's map: the tile set's credit on a plate readable over any tile, linking its copyright page; the tiles
  dimmed for the dark theme with the places drawn over them untouched; a failed tile asked again at the next move;
  a line over the map when there is no tile set or none of its tiles answers.
- `areyto-geocoder-geonames`, place names for coordinates from GeoNames, offline: the nearest city within a distance,
  with its region and country, found on the sphere with no edge at the antimeridian; search by any spelling.
- `areyto-kit` `fetch_latest`, for data published only as its latest version: downloaded whole or not at all, its
  SHA-256 answered to be recorded.
- `areyto-enricher-geoip`, where a capture's hosts are, from DB-IP's IP to City Lite: a point per public host, and the
  capture's `source` and `destination` places by bytes; private and reserved addresses are never looked up.
- `areyto-content-pcap` `flow::syn` and `flow::orient`: which end of a flow opened it, shared by the dissector and
  GeoIP.
- The map's flow lines: `Store::lines` joins hosts' places with the traffic between them, weighted by bytes, over a
  query's items; `Store::places` answers an item's places.
- Reverse geocoding: places an enricher or metadata writes are named by the geocoder given to the core, when it keeps
  coordinates on this machine.
- Parts: entries inside an item (a track, a capture's flow, a person's cut) kept as items of their whole, their bytes the
  whole's sliced by a selector. A content type's probe, a metadata record and an enricher report parts as their own
  layer, replaced on each run; a person makes, edits and deletes their own parts (`parts::{create, edit, delete}`),
  which no provider's rerun touches. A provider's part is kept only once its type accepts the selector, and not when
  another layer reports the same slice or when it is reported of a part. A part has its own facets and times, is
  queried like any item (`part exists` for parts), and an enricher runs on it when its `Applies::selectors` names the
  part's kind of slice, reading the slice given in `Job::selector`; it runs again when the slice changes.
- Selectors: `time`, `units` and `region`, read and written plainly by `areyto_api::selector`; an item kind declares
  the slices its type makes (`SelectorDef`), and `ContentType::check_selector` and `ContentType::select` check a
  person's selector and cut the slice's bytes.
- `areyto_kit::cue`: a cue sheet read without panicking on what is not one, and its tracks as timed parts;
  `areyto_kit::chapters`: a recording's chapters as timed table-of-contents entries.
- Chapters as navigation: a Matroska file's chapters and an MP4's chapter list in `areyto-content-video`, an M4B's in
  `areyto-content-audio` and an EPUB's contents in `areyto-content-books` are the shape's table of contents, not
  entries of the catalog; a video is cut by `time`, a book or comic by `units`.
- The scan tells a content type the names beside each entry (`Probe::siblings`).
- `areyto-content-pcap` slices: a capture is cut by time, by flow, or by a `tcpdump` capture filter compiled to BPF
  and run in memory (`pktbaffle`, no libpcap), into a capture of the frames kept in the whole's own format.
- `areyto_api::Memory`, bytes in memory as a stream that seeks: what a slot that built its answer hands back.
- The play broker (`areyto_core::play`): the targets that can take an item for a person, by the target's `accepts`,
  the person's right on the item and their play profile (which needs they allow, which privileged targets they named),
  and its `fit` (a target needing another format is offered with the notice "needs a converter"); opening one with the
  item's format and a part's slice; an audit line for every opening that is not `render`; a part's bytes cut by its
  whole's type; an export of an item or a part into a source.
- `areyto-target-replay` and its helper `areyto-replay`: a capture's frames sent onto one network interface, as
  recorded, faster, at a fixed rate or at once, by a helper that alone holds `CAP_NET_RAW`; an interface not marked
  isolated is refused unless the person's profile is `any`.
- `areyto-target-wireshark` and `areyto-extcap`: a capture streamed into a named pipe Wireshark reads, as its bytes or
  as a pcapng paced as recorded; the extcap program lists a person's captures as Wireshark interfaces.
- `areyto-target-export`: an item, or a part's slice, written as a new file in the operator's export folder.
- `areyto_kit::capture` (feature `capture`): the capture walk and the pcapng and pcap writers, shared by the pcap type
  and the targets; `areyto_kit::fetch::open`, a URL's body read as it arrives.
- `areyto_api::testing::http`, a test HTTP server, and `suites::EventLog`, a recording `PlayEvents`.
- The `areyto` server (`areyto-server`): `areyto.cfg` found and read through anycfg (TOML, or JSON by its first line;
  an unknown key refused by name, no value quoted); a plugin host mapping only libraries that declare an areyto or
  coqui kind; bearer keys, password accounts and rights through coqui-access; the HTTP API under `/api/v1`: plugins,
  sources, libraries, scans as tasks, provider settings checked and edited with forms from their schemas, items
  named by ref with facet counts, parts, the map's clusters and tile sets, streams with tickets and ranges (needing
  `play.stream`), play targets and sessions owned by who started them, and a numbered event WebSocket; every refusal
  `{"error", "code"}` JSON. `areyto check`, `serve`, `key` and `grant`; `server.public_url` for the URLs it hands
  out.
- `areyto_kit::fetch` names a URL in an error without its query.
- `areyto-core` settings records (`Store::put_setting`, `setting`, `settings`, `remove_setting`): libraries, sources
  and profiles kept in the catalog.
- `areyto-target-export` takes its folder from its settings (`ExportConfig`), else `AREYTO_EXPORT_DIR`.
- Several frontends on one PostgreSQL catalog: `[database] location` and `password_file`, `[server] roles` (`web`,
  `worker`: a background loop running queued jobs) and `access_dir`, the server's `postgres` feature; `/readyz` says
  the roles. Events are kept in the catalog and announced with `NOTIFY`, and every web process delivers them to its
  clients; a web process rebuilds its providers when another changes their settings. `areyto serve` on a SQLite file
  holds a lock beside it and refuses a second process, as on any database that cannot be shared. The deployment
  guide (`docs/deploying.md`).
- `[access] grants` in `areyto.cfg`: the grants, checked when the file is read; while set, `areyto grant` is
  refused. `Access::remove`, `Access::grants_configured` and `access::kinds`. A name is one account across keys and
  passwords even when processes make it at once.
- `areyto-core`: people's records kept by kind (`SqlStore::access_records`, `access_revision`, `access_record`,
  `update_access`; `store::AccessRecord`, `AccessRecords`, `AccessChange`), each kind with a revision, changed in one
  write transaction that no other connection interleaves.
- `areyto-core`: `Store::add_setting` (kept only when absent), an `events` table (`SqlStore::put_event`, `event`,
  `events_after`, `last_event`, `prune_events`, `listen`; `store::EVENTS_CHANNEL`, `EventRow`) and
  `SqlStore::connect_with_password`.
- The HTTP API speaks three formats, chosen per request: answers by `Accept` (`q` weights honoured; no `Accept`,
  `*/*` and `application/*` are JSON), bodies by `Content-Type` (none is JSON): `application/json`,
  `application/vnd.guatiao.wire` (Guatiao's wire encoding, as the catalog keeps models) and `application/yaml`.
  Another is 406 or 415, naming the supported ones; answers carry `Vary: Accept`. Refusals follow the same choice.
  `areyto_server::negotiate` (`Format`, `answer`, `answer_with`, `Model`), `error::Refusal`,
  `ApiError::NotAcceptable` and `ApiError::UnsupportedMediaType`, `api::Referenced`, `health::Health`,
  `node::Happening` and `node::Task`.
- `areyto-core`: `wire::{encode, decode}`, a model in the catalog's encoding; `FacetCount` and `Cluster` are
  `ToValue`.
- `areyto key --rotate NAME` (a new key for the account, its groups kept, printed once) and `areyto key --remove NAME`,
  and the routes `POST /api/v1/keys/{name}/rotate` and `DELETE /api/v1/keys/{name}` [manage]; every process on the
  catalog refuses the old key from its next request. `Access::rotate_key` and `Access::remove_key`.
- `clients/app`, the Flutter client of one node (Flutter `main` at the commit `tools/sdk.lock` names in its new `app`
  group, with caney and Guatiao's Dart package pinned by commit): sign-in through caney's sign-in screen with an
  account's key; a section per library with the views the node's answer says apply (cards in their kind's shape, a
  list of the kind's columns, a map of the node's clusters and lines over its tiles, a timeline that opens from years
  to days, a force-directed graph) and the result's facet filters, the view chosen kept per section; items played in
  the targets the app hosts (`system`, `picture`, `pages`, `records`) inside the chrome their shape calls for, or in
  the node's own targets; every answer read in Guatiao's wire encoding. The documentation site's "The app" page.
- The routes the app draws from: `GET /api/v1/types` (each content type as it describes itself: card shapes, list
  columns, facet titles), `GET /api/v1/timeline` (`{unit, buckets}`), `GET /api/v1/graph` (`{nodes, edges}`) and
  `lines` in `/api/v1/map`'s answer; a page of `/api/v1/items` carries each item's values of its kind's list columns
  and the asking person's `state`; `GET`/`PUT /api/v1/items/{ref}/state`, a person's own place, plays, favourite,
  rating and hidden flag; `GET /api/v1/sessions/{id}/rows` (a `records` target's rows, a page at a time) and
  `GET /api/v1/sessions/{id}/pages/{unit}` (a `pages` target's unit as `bgrx` pixels). `areyto-core`'s `Bucket`,
  `Graph` and `Line` are `ToValue`.
- Providers' records read back: `GET /api/v1/items/{ref}/records` (the item's record in each layer, own rows
  included), `GET /api/v1/records` (the tables the catalog keeps) and `DELETE /api/v1/records/{table}` [manage];
  `areyto records list|drop`; `areyto_server::records`. The query term `@<table>.<column> <op> <value>`
  (`query::field::RECORD`) matches the items whose rows in a provider's table compare.
- Signing in with a password: `POST /api/v1/sign-in` checks a name and password with coqui-access's password accounts
  and answers a token every route takes as its bearer, lasting `[access] sign_in_s` (12 hours by default);
  `DELETE /api/v1/sign-in` revokes it for every process. Each request looks the account up again
  (`Access::by_person`), so a removed or disabled account is refused at once. `areyto password NAME [--group G]`
  makes an account from a password on standard input, `--remove NAME` removes one. `Node::sign_in`, `signed_in`,
  `set_sign_in_lasts`, `with_session`; `Tickets::issue_lasting`, `tickets::SIGN_IN`.
- The app on those routes: a password signs in at `POST /api/v1/sign-in` for a token kept in memory (a key, `ck_…`,
  in the same field still signs in as it is), sign-in is asked again when the token's seconds run out or the node
  refuses it, and signing out deletes the sign-in; the types are asked once a session; lists read each row's values
  and cards the person's progress from the items page, with no request per item; a render target of the node's plays
  in a session whose rows (columns from their keys, a live session followed) or pages (`bgrx` pixels drawn as a
  picture) the app draws, stopped when the player closes; the person's place is written with `PUT
  /api/v1/items/{ref}/state` on pause, on close and every 30 s while it moves, and the reader and the browser's player
  start from it.
- A provider's reader version: `ContentTypeInfo::reader_version` and `MetadataInfo::reader_version` (`Option<u32>`,
  `None` being 0). When a content type or metadata provider declares a version above the one a source's entries were
  last read with, the next scan reads again every unchanged entry it covers, those it failed on or declined included:
  a type's are the entries its name hints match and those whose item is of its type, a metadata provider's those
  whose item is of a type it covers. Each source keeps the highest version every scan declared, in the setting
  `scan_readers` (`scan::Readers`), never lowered, so a node of an older build sharing the catalog reads nothing
  again. Adding the fields leaves every kind's table hash as it was.
- A forced scan: `scan::scan_with` and `ScanOptions { full }` read every entry again, unchanged ones too, and
  `POST /api/v1/libraries/{id}/scans` takes them as its body (`{"full": true}`; no body is a normal scan, an unknown
  key 400), still under `manage`. `Option<Model<T>>` reads an empty body as `None`.
- The app in a browser: `[server] site` names a folder holding the app's web build (`flutter build web`), served at
  every path outside `/api/`, with `index.html` for any path that names no file so the app's own routes load, under
  a `Content-Security-Policy` that loads nothing from elsewhere. The web app signs in to the node that served it
  without asking its address.
- `areyto-server` serves TLS itself: `[server] tls = { certificate, key }`; a key file others can open is refused.
- `areyto-server` takes a client's address and certificate from the headers of a trusted proxy, and from no other peer:
  `[access] trusted_proxies`, `client_address_header`, `certificate_header`.
- People of an LDAP directory or Active Directory sign in with their password there: `[access.ldap]`, which takes
  coqui-access-ldap's settings as they are (Kerberos for the search with `bind_method = "gssapi"` in a build with
  `--features coqui-access-ldap/gssapi`), the search account's password only from `bind_password_file`.
- Client certificates pinned to an account sign in: `POST /api/v1/sign-in/certificate`, `areyto certificate`, and
  `/api/v1/account/certificates` for a person's own; `GET /api/v1/certificates/waiting` lists those nobody pinned.
- Sign-in rules by network, person and purpose (`[[access.sign_in_rules]]`), asked before a sign-in, after it and at each
  request its token makes; `GET /api/v1/sign-in` answers the methods offered to the caller.
- Every sign-in try is counted and held to limits before an account or a directory is asked (`[access.throttle]`): 429
  `too_many_tries`.
- `?cookie=true` on either sign-in keeps it in the `__Host-areyto` cookie for a page of `[server] public_url`; every route
  and the event stream take it, anything but a read only with that page's `Origin`.
- The documentation site's "TLS and signing in" page.
- Items' pictures: each item answered lists `art`, the roles it has pictures in (`poster`, `cover`, `backdrop`,
  `thumb`, `logo`), and `GET /api/v1/items/{ref}/artwork/{role}?edge=N` answers one fitted to the edge asked (rounded
  up to 64, 128, 256, 512, 1024 or 2048), with an `ETag` and kept under the state folder's `artwork`. A metadata
  layer's pictures come first; `thumb` is also the content type's thumbnail when `ContentTypeInfo::thumbnails` says
  it makes them: a picture itself, the cover in an audio file's tags, an EPUB's cover, a CBZ's first page. The NFO
  provider names the pictures beside a video (`poster.jpg`, `<name>-fanart.jpg`), with or without an NFO.
  `areyto-kit`'s feature `thumbnail` fits a picture to an edge. The catalog's records are at version 9 (`items.art`).
- `library` is a query field: `library:<id>` matches the items a library holds.
- The app drawn for a phone first, dark and led by the items' pictures: a frame that is a bottom bar, a rail or an
  extended rail by width (the rail folds to its icons); a home of a hero and rows (what was begun, by when it was last
  played, then each library's top); sections that list the top of the catalog until a search or filter, load the next
  page as they scroll, and keep their sort and filters behind one button (a sheet, or a side panel shown and hidden);
  an item's page with chapters, parts, a container's members as cards and a line saying why nothing plays it; a
  full-screen player whose bars a tap in the middle toggles, a still view that steps through its set and retries a
  picture that failed. Reaching the end counts an item played; every saved place records when it was last played.
  Layout choices outlast a reload in the browser's local storage.
- Lookups: a metadata provider at location `online` or `remote` is asked by jobs off the scan, not inside it
  (`areyto_core::lookup`). Each provider's jobs are claimed only by a node asking its service, at the pace it states
  (`MetadataInfo::pace`); a service asking to wait (`429`, `503`, `Retry-After`) is waited out, a failure retried
  after 1 min, 10 min, 1 h and 6 h, then given up. A match at or above `auto_accept` is linked, read and merged as a
  paired record (titles and the item's `art` included); one below waits as `pending` with its candidates. A match is
  kept with the provider's `reader_version`: a linked item is read again by its key, never searched again, unless a
  newer reader or a person asks. Containers are looked up before their members, and members that found nothing are
  asked again when their container links.
- Choosing a match: `GET /api/v1/items/{id}/matches` answers each lookup's link with its candidates; `POST` with
  `provider` and one of `key`, `none` or `again` picks a candidate, declines them all (the provider's record is
  cleared and the name's title comes back) or searches again; it needs `edit_metadata`. A candidate's picture is at
  `…/matches/{provider}/candidates/{n}/picture?edge=N`. `GET /api/v1/notices` lists what providers' terms ask to be
  shown.
- The item detail answers `people` (the most preferred record naming any) and `notices` (those of the providers its
  records came from). An item with no backdrop shows its nearest container's (an episode its series').
- `GroupKey::within` (`Outer`): the group a group sits in. The video type puts a season in its series, so episodes
  are in a season container inside a series container, each looked up and pictured on its own.
- The app shows a `still` (an episode's frame from a catalog) on wide cards and behind a page with no backdrop.
- `areyto-metadata-emby`: an Emby or Jellyfin server as a source of what it knows of the same files, matched by file
  through path pairs it can discover, with people, ratings, ids and pictures fetched at the size asked; it only reads,
  and its key is read from a file only its owner may read.
- `areyto-metadata-tmdb`: films and series from TMDB by their ids, else by name and year scored as Jellyfin does
  (exact title or original title, first words, a year apart at most), seasons and episodes through their series'
  match, pictures by reference; off until a key file is set, and carrying TMDB's notice.
- `areyto-metadata-cinemeta`: films, series and episodes from Cinemeta, Stremio's public catalog, with no account and
  no key: summaries, people, ratings, genres, ids, posters, backgrounds, logos and stills, found by IMDb id, else by
  name and year. It is on as loaded and sends films' and series' names; `enabled = false` turns it off.
- A series is looked up with the year its folder gives (`Title (2007)`), and of two films with one name and year Cinemeta's
  first, the better known, is taken.
- A film Cinemeta lists under another of its names is matched when it is of the film's own year and no other hit is like it.
- A file whose contents cannot be read keeps the title and the year its name gives, and a series left with no episode when
  its files are read as something else is removed by the scan.
- A film's name is read whole when tags follow its year (`Film - Part Two (2015) [1080p]`), and a hit of the film's own
  year is surer than one a year apart.
- The video type reads what is in an `Extras` folder (or `Featurettes`, `Trailers`, `Behind the Scenes` and alike) as a
  plain video titled by its name, no longer as a film or an episode by a number in it.
- `areyto_kit::score`: how sure a search's hits are, shared by the providers that search (it was the TMDB provider's);
  `web::Client::following`, redirects followed only to addresses named; `error::is_not_found`.
- `areyto_kit::web` (feature `web`): an HTTPS client for a provider's service: the system's trust, a CA file, or one
  certificate pinned by its SHA-256 (names and dates not asked); no redirect followed; a key sent only in headers and
  never shown; `Retry-After` read; `read_private` for key files.
- `MetadataInfo::pace` and `notices`; `Candidate::artwork`; `ItemRef` carries `title`, `year`, `ids`, `indexes`,
  `parents` and `members` for a lookup; `ArtRef::edge`, the size a picture is asked at; `names::art::STILL`;
  `error::busy_for` and `retry_after`.
- The app: an item's page shows its people, its rating and age rating among its facts, the notices its metadata
  carries, and a lookup's waiting candidates with their year and picture, to pick one or none of them (with the right
  to change metadata); a match made can be searched again.

- Chapters in the API: `GET /api/v1/items/{ref}` answers `chapters` (each a title and the `time` or `units` slice it
  spans); `POST /api/v1/items/{ref}/parts` makes a person's part from a run of chapters (`first`, `last`) or a
  selector, and `PATCH`/`DELETE /api/v1/items/{ref}` change or delete a part its person made (right `edit_metadata`;
  another's or a provider's part is 409). `areyto_api::selector::union` spans a run of slices, `Shape::chapters`
  resolves a table of contents to slices, and `areyto_core::parts::create_of` makes a part of a chosen item kind.

- Units of a sequence, for a browser: the content type kind's optional slot `unit` (unit `n`, fitted to an
  `edge` when a picture, in its own format) and `ContentTypeInfo::unit_formats`. Books answer a CBZ's pages in
  reading order and an EPUB's sections and manifest members (never a script); pictures answer themselves, fitted.
  `GET /api/v1/items/{ref}/units/{n}?edge=` (with a validator and private caching), and
  `GET /api/v1/items/{ref}/files/{path}` (or `.../tickets/{ticket}/files/{path}`), a section's member under a
  sandboxing `Content-Security-Policy`; each takes the sign-in cookie or the item's ticket. The site's policy allows
  frames and media from the node.
- `areyto-kit`'s `pictures` feature: `picture::fit`, a picture fitted to an edge in a format a client takes (JPEG,
  PNG, WebP), decoding bounded.
- Films and sound converted as they are watched: with a cibucan converter engine among its plugins (`cibucan_converter`),
  a node offers after the original what it can make of an item for the client asking, cheapest first (the container
  changed, the sound alone converted, the picture encoded, a lower quality when asked), each an HLS playlist of the
  whole item whose segments are made when asked for and kept in a bounded cache. `[convert]` in `areyto.cfg` turns it
  off and sets how many run at once and the cache's size. `areyto_core::playback::plan` answers the choices of bytes and
  units alone; what is made is the outputs' to offer.
- Several sizes in one playlist: with `sizes` in the video output's settings (a name, a height, a rate), a converted
  choice's address lists the item's own size and each smaller one, its `sizes` say them
  (`areyto_api::playback::Size`), and a client that asks for less is given one size. A viewer moving between sizes has
  one conversion: the size left finishes what was asked of it, and a segment no longer waited for begins nothing.
- A film converted as it is watched begins sooner and is converted faster: its first piece leaves the engine as soon as
  it is made, and the encoder is told that the item is all there, so that it may look ahead.
- The app plays what the browser cannot play as it is through those choices, says what is converted, and has the sound
  tracks and the quality in the player's menu.
- Playback choices: `areyto_api::playback` (what a client takes, its limits, its preference and tracks; a choice's
  `how`, `takes`, `changes`, `seek` and address), matched by `areyto_core::playback::plan`, which names no content
  type; `POST /api/v1/items/{ref}/playback` answers the item, its choices best first and why none fits, and
  `GET /api/v1/conversions` the node's converters' edges. The server now builds `areyto_converter` providers.
- Codec strings: the video probe reads `avcC`, `hvcC`, `av1C`, VP9, MPEG-2, AAC and the codecs behind Matroska's
  `V_MS/VFW/FOURCC` and `A_MS/ACM` into each track's `codecs`, `profile`, `level`, `bit_depth` and `interlaced`
  (`areyto_api::shape::detail`); the audio probe names its codec.
- Hiding items: an item is `shown` (every item kept before), `hidden` or `temporary` for everyone
  (`areyto_api::names::visibility`), kept with who set it, when and, for `temporary`, until when, through rescans,
  pairing and changed files; a person's `UserState::hidden` hides it for them alone. Out of view takes everything under
  an item along, parts included, and leaves it out of every listing, count, view, collection, playlist, duplicate group
  and item event, decided in one place, the query (`Query::person`, the `visibility:` term: `hidden`, `temporary`,
  `shown`, `any`, `mine`). `PUT /api/v1/items/{ref}/visibility` and `PUT /api/v1/visibility` set it with
  `edit_metadata` in one write, all or none; `PUT /api/v1/items/{ref}/state/hidden` hides an item for the asking person
  alone, the rest of their state untouched (`Store::set_hidden`); a listener for whom an item changed out of view hears
  `item.left`, its ref alone. `GET /api/v1/items/{ref}/parts` takes `q`. The leader forgets a `temporary` item with no file of its
  own when its time is up and hides one with a file (`areyto_core::visibility::sweep`). It is tidiness, not access
  control. The app hides and shows again from an item's menu (with Undo) and lists hidden items with "Show hidden".
- Pages that load fast: answers in every model format (JSON, YAML, the wire form) and CSV are gzip when the client takes
  it and they are 256 bytes or more, with `Vary: Accept, Accept-Encoding`; bytes (a stream, a range, a picture, a unit,
  a tile) and the event stream never are. A text query's `state:` term (`going`, `played`, `favourite`, `rated`) asks
  the person's own state, and `GET /api/v1/items?sort=played` puts the latest played first, so what a person is going on
  with is one query however far down the catalog it is (`areyto_core::query::{state, sort}`, `Store::query_sorted`);
  `Store::items`, `values_of` and `user_states` read a page in one go. The app's home asks each row on its own and draws
  it as it comes, a box of the row's size meanwhile, a failed row with Retry; the home and a library shown again draw
  what they held at once, keep their scroll and refresh, and a page left drops its requests. A section is built when
  first shown. The card view builds the cards near the view alone, however many pages are loaded.
- Signed in stays signed in: in a browser the app signs in for the node's cookie (`POST /api/v1/sign-in?cookie=true`) and
  holds no token, and asks `GET /api/v1/account` (new: `{name, rights, by, seconds}`, who is asking, by what and for how
  long) when it opens, so a reload goes straight to the page. A node that cannot be reached says so and is not "signed
  out". "Sign out everywhere" beside "Sign out". Off the web, and for a key, the bearer in memory stays.
- Every page of the app has its own address: `/`, `/all`, `/library/<id>`, `/item/<ref>`, `/item/<ref>/play` and
  `/search?q=`, a list's view, filters, order and hidden items in its query. Back, forward, reload and links work, the
  tab's title names the page, and a middle click or Ctrl+click opens an item in a new tab.
- What a file is made of: `GET /api/v1/items/{ref}` answers `media`, the file (library, name, the folder within its
  source to those with `edit_metadata` or `manage`, format, size and modified as its source says now, the bit rate over
  the whole file), a line for each video, audio and subtitle track (codec, size, profile and level, frame rate, bit
  depth, interlaced, HDR, bit rate; language, channels as `5.1`, sample rate, default; forced; subtitles in files beside
  it too, as its content type pairs them from the names the last scan saw in its folder (`Store::entries_in`),
  `external`), a book's pages or a picture's size, and badges (`1080p`, `H.264`, `DTS 7.1`). `areyto_api::codecs` holds
  the names people read for codecs, layouts, resolutions, formats and subtitle files; `shape::detail` gains `forced`,
  `bit_rate` and `hdr`. The app shows the badges under the title and a Media info part.
- `ContentTypeInfo::thumbnail_formats`: the formats a type makes thumbnails of; an item of another lists no `thumb`.
- `GET /api/v1/account`: who is asking (the account a key, a sign-in's bearer or the browser's cookie names), its
  rights, what it was proved with (`password`, `certificate`, `key`) and the seconds the sign-in has left; 401 for
  nobody. `node::SignIn` gained `left`, `Tickets::left` how long a ticket has.
- The app keeps a sign-in in the browser: on the web it signs in with `?cookie=true` and holds no token, opening the
  page asks `GET /api/v1/account` first and goes to the page asked for, or to the sign-in and then to it; a node that
  cannot be reached says so and is not "signed out". Sign out everywhere, asked once more.
- Every page of the app has its own address: the home, everything, each library (its view, filters, order, hidden
  items and text in the query), an item, the item playing, the search. Back, forward and a reload go as a person
  expects, a list's filters and the search's text add no history entry, the tab's title names the page, and a middle
  click or a Ctrl or Cmd click opens an item in a new tab.
- `DELETE /api/v1/libraries/{id}` (`manage`): its items go a batch at a time with all that was said of them, then the
  entries of its sources no other library names (another library's are cleared, so its next scan reads them as its
  own), then its setting; sources and files stay. 409 while a scan of it runs. A `PUT` of a library that no longer
  names a source takes that source's items and the containers left empty the same way. A scan that waited meanwhile
  reads the library anew when its turn comes. In the core: `library::forget` with `Gone::{Library, Sources}`, and
  `Store::remove_items` and `Store::remove_entries`.
- A source may say what all it holds: `SourceSetting::values`, a list of `{facet, value}` (`library::SourceValue`),
  none by default. Every item read from it carries them in the layer `source:<id>` (`names::source::SOURCE`), and a
  container carries those all its items' sources say; a person's rejection outlasts them. A `PUT` of the source
  changes them on the items already read without reading a file (`library::say`); a facet no loaded provider fills is
  refused (`library::check`, `Providers::knows_facet`). Films kept apart in a folder of their own join the same library
  and are still found by a filter.
- A test that only providers know a medium: no crate under `crates/` but `areyto-kit`, and nothing of the app, is to
  name a format, a codec, a medium or a measure of one, or depend on a library that knows one. What still does is held
  at a count for each part, which only goes down.
- `testing/loom`, a made-up medium (weaving drafts) the server's tests load as a library and nothing else, to show what
  a new medium gets today; what it cannot get yet is a test marked ignored, saying what is missing.
- App: the player fills the screen with a button beside the time, or in the bar at the top over a picture or pages,
  wherever the window can be asked (a browser; not on an iPhone, which has none for a page). Leaving the player gives
  the screen back.
- App: in a browser the media keys play, pause and move in what plays, and the system shows its title and, where the
  browser is signed in by its cookie, its picture; what has no length has no keys to move in it. The screen stays on
  while a moving picture plays, and may go off when it is paused, over sound alone and after the player.
- App: a photo opens as the node's own picture of it at the screen's size, and its file is read once a person zooms in,
  where the screen shows more than that picture has, where the node has none, and for the formats that may move. A
  circle turns until something is there. The file is drawn at up to 4096 pixels a side.

### Changed

- A node follows its machine for the servers it asks: it trusts the certificate authorities the machine trusts, not a
  list built into areyto, and goes through the machine's proxy (`HTTPS_PROXY` and the like, else the system's setting).
  `areyto worker` can now work for a server whose certificate a private authority issued, once that authority is added to
  the worker's machine. What may change: a machine with no authorities at all (a container without `ca-certificates`)
  can no longer send requests; a request that went straight may now go through the proxy the system names, so list the
  services of your own network in `NO_PROXY`; addresses on the same machine never go through it. See "What the node asks
  of other servers" in `docs/proxy.md`.
- **Breaking:** `areyto_server::worker::Worker::new` answers a `Result`: `WorkerError::Unprepared` when the system's trust
  cannot be read. `areyto-kit` has a feature `http`, its `http::agent` the `ureq` agent `fetch`, `web` and the worker share.

- **Breaking:** the job queue is claimed through coqui-db's claims, by lane. A job keeps what it needs as its `lane`
  (`Needs::lane`, one text; `Needs::from_lane` reads it back) and its claim's end and wait as instants on the
  database's clock; the queue is indexed by `(state, lane, priority, id)`
  in place of `(state, priority)` and `(state, lease_until)`. A claim reads the lanes present, keeps those its node
  meets and takes queued jobs and lapsed running ones of those lanes in one statement, stopping at its limit: with
  50,000 queued, half of them in lanes the node may not take, a claim takes about 2 ms on SQLite and 9 ms on
  PostgreSQL from the first claim to the last, where it took 340 to 900 ms. A lapsed claim stays `running` until a
  node that may take it claims it.
- **Breaking:** a job whose required task of its item is queued, running or waiting is in the new state `waiting`
  (`jobs::state::WAITING`) and no claim looks at it; it is queued in the same write as that task's job ends (done,
  failed, blocked or stale), whichever was queued first. `Store` gains `job_needs` and `jobs_needing`; blocking reads the queue by need and
  the cycle check reads the waiting jobs alone. A scan's `jobs.queued` counts the waiting jobs it queued.
- **Breaking (API):** a sign-in is a session kept in the catalog (coqui-access-kit's `session`), not a ticket with a
  fixed end: its token is `<id>.<secret>`, and a client that stored a token signs in again once the old one ends. It
  lasts as `[access] sign_in_s` (the most from when it is made) and the new `[access] sign_in_idle_s` (it ends when
  unused for so long; each use moves its end) say: with both, whichever comes first; with neither, 12 hours from the
  sign-in as before; a certificate's never past the certificate. A use is written off the request, at most every few
  minutes, so two processes on one catalog agree. `GET /api/v1/account` answers the seconds left now and renews the
  browser's cookie with them. A sign-in made before is nobody's: whoever holds one signs in again.
- Where an account is signed in: `GET /api/v1/account/sessions` lists each sign-in (an id to end it by, the device in
  a few words from its `User-Agent`, the addresses it was made from and last used from, when it was made and last
  used, by what, when it ends unused, and which is this one); `DELETE /api/v1/account/sessions/{id}` ends one of the
  account's own; `POST /api/v1/sign-out?others=true` ends all but this one. A key lists and ends its account's.
- A directory's account is asked again by its id at most every 15 minutes, off the request once the process has an
  answer, its groups with it: one disabled or gone there loses every sign-in and stream ticket. A directory that does
  not answer is no refusal for a day since its last answer; then requests are 503 `unavailable` until it answers.
- A stream ticket names the session it came from and ends with it, and lasts one play of its item: the running time
  twice over and an hour more (an hour for an item with none), never past the most its sign-in can last. A film longer
  than an hour no longer stops. A key's tickets stand as before.
- Certificate pins name their owner (coqui-access's ownership): every pin kept before is claimed for its own account's
  id when the catalog opens, and a pin that names none opens nothing.
- coqui-access at 2bbb57b and coqui-db at 0f084be, together, on guatiao db837c5.
- The app: one account menu (the name signed in, Signed-in devices, Sign out, Sign out everywhere) in place of the two
  sign-out buttons; a page of the devices signed in, this one first, each ended on its own or all
  the others at once; and when its own count of the sign-in runs out it asks the node before saying it has ended,
  since another tab may have kept it going.
- The tile route's `Cache-Control` follows how long the tile set says a tile stays good (a PMTiles archive's a day),
  `private, no-cache` when it does not say, in place of a fixed hour; a tile set's refusal is 404 (no such tile), 400
  (outside its zooms), 503 (its service asks to wait) or 502 (its service failed or cannot be reached).
- `GET /api/v1/tiles` lists the tile sets someone set up first, then those that need no network: the app draws the
  first. `/api/v1/tiles` answers each set's `copyright`.
- A kind grows without refusing the extensions already built: a slot added later is marked with the generation it came
  in. `fresh_tile` of `areyto_tiles` is the first: a tile set built before it loads and draws, and a browser asks for
  its tiles again each time. One built between that slot's arrival and this change is built again.
- A provider whose settings turn it off (`error::off`, as `enabled = false` does for Cinemeta and the online map, and
  no `key_file` for TMDB) is left out without a notice, and `PUT /api/v1/providers/{id}/settings` takes those settings instead of refusing them.
  `PluginError::Off` and `Assembled::off` are new: a breaking change of the documented server API (pre-1.0: a minor
  version).

- **Breaking (API):** a list says what a list shows. Items in `GET /api/v1/items` and in an item's `parts` leave out
  their chapters (`shape.toc`) and their stream's tracks unless asked with `full=true`; `GET /api/v1/items/{ref}`
  has all of it. An item's `source` (where its bytes lie) is answered only to those with `edit_metadata` or `manage`.
  A page's facet counts come only when asked with `counts=true`, the 200 commonest values of each facet and none over
  120 characters: every title and summary used to go with every page. An item's pictures are kept by browsers a day (`max-age=86400`, was an hour), checked again by their `ETag`.
- **Breaking:** `Store::collection_items` and `Store::duplicates` take the `Query` whose view they answer, `Item` has
  `visibility` and `out_of_view`, and `Query` has `person`.
- The pins move together: Guatiao at 2e2de02 (the server and the app), coqui-access at 6be470f and coqui-db at 02411b6,
  the revisions coqui-access itself pins, so a build holds one of each; coqui-peer, coqui-peer-tls, coqui-net-acl,
  coqui-builder and anycfg stay where they were (anycfg pins no Guatiao). The app is on caney 8e9adc7 and finds the
  node that served it with caney's `servedBase()`: with no `<base href>` that is the page's folder, not its origin.
- **Breaking:** the people's records are coqui-access-kit's tables (`coqui_access_kit::db`), declared in the catalog's
  schema: `DbStore::access_records`, `access_revision`, `access_record` and `update_access`, and `store::AccessRecord`,
  `AccessRecords` and `AccessChange`, are gone; `DbStore::into_people` gives a connection over to them (`People`).
  Each record says whose it is (`access_records.account`). Removing an account (`areyto password
  --remove`, `areyto key --remove`, `DELETE /api/v1/keys/{name}`) takes its key or password, its pins and the grants
  naming it at once, so one made again under the name holds nothing of it.
- A people's record that cannot be read is an account that is there and refused: its name is never the directory's,
  and a sign-in, a key or a pin it may be is refused (and logged) rather than taken for nobody. When the accounts, the
  pins or the directory cannot be asked at all, a sign-in or a request is answered 503 `unavailable` ("could not find
  out", formerly 500 `internal`), logged, and counts no try.
- **Breaking:** sign-in tries are held to coqui-access-kit's throttle; `areyto_server::throttle` is gone and
  `config::Access::throttle` is `config::Throttle`, the kit's `ThrottleLimits`. `[access.throttle]` keeps its seven keys
  and gains `per_network`, `per_account_all`, `per_device`, `per_unknown`, `per_person`, `per_person_day`, `day_s`,
  `held_most` and `records_most`; an unknown key is still refused by name. `per_account` is 5 when absent, not 3: a file
  that relied on 3 writes `per_account = 3`. Names are counted as digests under a key derived from the catalog's, and
  where several processes share the catalog (PostgreSQL) on a table of it, so the limits hold across them. A try past
  the limits is answered no sooner than `refusal_s`.
- Known devices: a full sign-in answers `device`, a mark of the device it came from, and with `?cookie=true` also sets
  it as the cookie `__Host-areyto-device`; a password sign-in presenting it again (body `device`, or the cookie) counts
  apart from guessers elsewhere, who can no longer hold the account from that device.
- **Breaking:** a sign-in's token names its account's sign-in generation, and `POST /api/v1/sign-out?everywhere=true`
  raises it: every sign-in of the account ends in every process and every device's mark is nobody's; keys are
  untouched (`Access::end_sign_ins`, which a password change will call too). Removing an account removes its
  generation, and one made again starts at a random one. Tokens made by an earlier build are refused: everyone signs in
  once more. `Node::sign_in` takes the generation and `Node::set_gate` keys the gate and answers a `Result`.
- **Breaking:** the proxy's headers are read by coqui-access-claims' `forwarded`: `caller::Proxies` is that crate's
  (built by `caller::proxies`, read by `caller::caller`), and `Forwarded` and `Presented` are its own, `Presented`
  gaining `verified`; `MAX_CHAIN` and `MAX_HEADER` are gone (the bounds stay eight certificates and 16 KiB).
  `certificate_header` also takes PEM, plain or percent-encoded (nginx's `$ssl_client_escaped_cert`). New
  `[access] certificate_verified` (false): whether the proxy checks the certificate against an authority, which a match
  by a name in it will need. The keys and their refusals keep areyto's names.
- Tickets are signed with coqui-access-kit's `secret::mac` (domain `areyto/ticket`), over what they covered before and
  under the catalog's key as kept: a stream ticket or sign-in made by an earlier build is refused once, and revocations
  are kept by the ticket's name in base64url. `tickets::random_hex` is gone (session and task ids come from
  `secret::identifier`), and so is the server's own HMAC, hex and constant-time code and its `coqui-net-acl`
  dependency.
- The content type kind's table changed (`unit`, `unit_formats`): every content type extension is built again.
- `areyto-content-video`'s and `areyto-content-audio`'s `reader_version` is 4: the next scan reads their files
  again, for the codecs.
- The web app's first paint on a smaller bundle: the map and the player load when first opened (`deferred as` imports
  with one placeholder that offers a retry, and a reload when the node was updated under the open page); `main.dart.js`
  went from 3.23 MB (954 KB gzipped) to 3.10 MB (911 KB).
- A password signs in from 10.0.0.0/8 and the server's own machine only, unless `[[access.sign_in_rules]]` say otherwise;
  clients on other networks, 192.168.0.0/16 included, need a rule naming theirs or a certificate. Bearer keys are
  unaffected.
- Sign-ins made before this version end: their tokens did not say how they were made. A refused sign-in takes at least two
  seconds to be answered. The event stream closes when the sign-in that opened it ends.
- `Node::sign_in` takes how the sign-in was made and `Node::signed_in` answers it; `tickets::SIGN_IN` is
  `SIGN_IN_PASSWORD` and `SIGN_IN_CERTIFICATE`.
- A query term on a facet whose name starts with `@` is a provider column: one naming a table or column there is not
  is refused, where it matched nothing before.

- **Breaking:** the catalog keeps nodes, playlists, settings, facet definitions, people's records, entries, the audit
  and collections as typed columns, one per field of each model (coqui-db's records, which `coqui-db` is now pinned
  with), rather than each model whole as a wire blob; a setting's and a person's record's open value is one column in
  the wire encoding. The schema is version 5: opening an older catalog copies each of those tables into its columns
  once, a row that does not decode refusing the upgrade with every row kept, and an older build refuses an upgraded
  catalog. A facet definition no longer keeps which type declared it, which was never read. Back a catalog up before
  opening it with this build.
- **Breaking:** items, entities, relations, places, links, people's state, stale marks, collections' members and leases
  are kept as typed columns too, an item's shape, the part it is and its source a column per field; relations and
  places keep the order they were written in by a number of their own. The schema is version 6: opening an older
  catalog copies those tables into their columns the same way. A person's position past `i64::MAX` ms is refused.
- **Breaking:** facet values and times are kept as typed columns too (`facet_values(id, item, text, num, rejected,
  value_<field>...)`, `times(id, item, time_<field>...)`), the view `effective` and the indexes by facet and text made
  beside them; opening a catalog of schema version 5 or older copies them into their columns with the rest, in the
  order they were kept.
- **Breaking:** every instant the catalog keeps reads back exactly, to the nanosecond, from the year 0000 to 9999: one
  kept as a column (a time's `start` and `end`, a value's `at`, a person's `last_played`, an audit line's `at`) is two
  columns, `<name>` of whole Unix seconds and `<name>_nsec` of the nanoseconds after them (coqui-db's `TimeSpec`,
  `coqui-db` pinned at dcca67a), and one nested in a field is kept whole. A `during` term compares an instant's
  seconds and nanoseconds as one, so a time a nanosecond before a month's end is in that month. Opening a catalog of
  schema version 5 converts its audit's times, kept as Unix seconds in a double, to the nearest microsecond; one
  outside those years refuses the upgrade with every row kept.
- **Breaking:** jobs are kept as typed columns too (`jobs(id, item, task, device, state, priority, attempts,
  model_version, reason, needs_<field>..., requires, node, lease_until)`), `id` the job's own field and the key the
  database assigns, indexed by `(state, priority)`, `(state, lease_until)` and `item`; the devices a job needs and the
  tasks it waits on are a column each in the wire encoding. Opening a catalog of schema version 5 or older copies its
  jobs into their columns, each keeping its id and new ids following the largest, and a job that does not decode
  refuses the upgrade with every row kept. A removed job's id is never given to another, on SQLite too.
- **Breaking:** a provider's record is kept in columns rather than whole: each field a layer's record states is a
  facet value of that layer (`facet_values` gains `position`, the place in a list, and `own`, the provider's table a
  value belongs to), a field that is neither a scalar nor a list of them a row of `layer_fields` in the wire encoding,
  and its ids, people, positions, artwork and children rows of `external_ids`, `people`, `layer_positions`,
  `artwork` and `layer_children`; its times, places and parts are the layer's own rows and items. A provider may
  declare tables of its own (`RecordDecl` in `describe`, rows sent as `OwnRows`): the catalog makes one table per
  declaration, adds a column a later version adds, and makes the table again (its rows emptied and the items
  concerned scanned or enriched again) for any other change; a field annotated `x-facet` is kept as that facet's
  value rather than as a column. `Store::put_record` is gone: `write_record` writes a layer whole in one
  transaction, `record`, `records` and `layer_fields` read it back, `declare_records`, `record_tables` and
  `drop_records` keep the tables. The schema is version 7: opening an older catalog decodes each record kept whole
  into these rows once and drops `records`. An enricher's `ItemRecord` carries the type's facts and the merged record.
  Pictures keep their size and what each was taken with as a `photo` row, videos their format, size and length as a
  `file` row, rather than as facts.
- **Breaking:** the other built-in providers keep what they read as rows of their own tables rather than as facts
  and loose facets, each value once. Audio, books, games and captures each send one `file` row per probe (its
  format and what else only the file says as columns, its facets as `x-facet` fields): audio its bitrate and track
  number, games the archive entry, size, header format, maker and mapper; a capture's packet count is no longer also
  a fact, an audio file's length, sample rate and channels are only its stream shape's, and a book's kind and count
  of sections or pages only its item's. The labeller keeps each label's score in a `score` row keyed by the label
  (`labelled` builds its answer), and the dissector counts each protocol path's frames and bytes in `protocol` rows
  and each flow's client, packets and bytes in `flow` rows. NFO, cue sheets, extended attributes, book metadata and
  GeoIP declare none: everything they read is a facet value, a part, a place or a row the catalog already keeps.
- **Breaking:** a play target's `fit` sees the item with its type's facts and merged record, as an enricher does:
  `play::offers` takes the store.
- **Breaking:** each answer is its model written once, straight into the body, and each body read once into the
  route's model: no JSON text parsed again. A JSON answer's keys come in the model's order rather than sorted; an
  integral float (a cluster's `lat`/`lon`) is written `12`, not `12.0`. `api::item_json` is gone (`Referenced`);
  `to_json` takes a `Walk` and, with `from_json`, converts in one step for the worker's client. `Node::send` takes a
  `Happening`, `task_started` a `Map`, `task_finished` a `Value`, and `task` answers a `Task`; `Feed::publish` takes a
  `Happening`.
- **Breaking:** the catalog keeps events as Guatiao values in the wire encoding: `SqlStore::put_event` takes any
  `Walk` model and `EventRow::event` is a `Value` (`EventRow` is no longer `Default` or `Eq`). The schema is version
  3; opening a version 2 catalog drops its kept events (an hour's at most) and keeps the column as bytes, and an
  older build refuses it.

- **Breaking:** the server keeps bearer keys, password accounts and grants in the catalog, so every process on one
  catalog shares them, and writes no other file. `[server] access_dir` is gone (refused as an unknown key) and the
  access folder's `keys.json`, `passwords.json` and `grants.json` are no longer read: make keys and accounts again
  with `areyto key`, and grants with `areyto grant` or `[access] grants`. `Access::open` takes a catalog connection
  and the configured grants; `areyto check` no longer prints an access folder.
- The catalog's schema is version 2 (people's records); a catalog of version 1 gains their tables when opened, and
  an older build refuses a version 2 catalog.
- `areyto-extcap` lists captures by item kind (`kind:capture`; `type` is a content type's id) and names each by its
  ref.
- The map's clusters count items, once per cell, rather than places.
- `areyto-content-pcap`'s `walk` is `areyto_kit::capture`, re-exported.
- `DerivedPart` is `Part`, with positions and times; the `pages` selector is `units`. The content type kind gains two
  slots, so a content type extension is rebuilt against this version.
- Metadata paired with an item writes its record's times and places beside its facets, so a photo's GPS position
  reaches the map and the timeline.
- The README describes areyto as a catalog of content of any kind rather than a media library; captures, books and
  comics are among its first content types.
- Stream tickets are signed (HMAC-SHA256 under a key kept in the catalog) rather than remembered, so any process on
  the catalog checks them, and a revocation is kept in the catalog; `Tickets::issue`, `check` and `revoke` take the
  store (`Node::issue_ticket`, `check_ticket`, `revoke_ticket` lock the node's). A scan's report counts the jobs it
  `queued`, and runs them only in a process with the `worker` role.
- `areyto-core`'s store is `SqlStore` over coqui-db, on SQLite (feature `sqlite`, the default; `SqliteStore` names it
  there) or PostgreSQL (feature `postgres`, `SqlStore::connect("postgres://...")`): text by FTS5 or a `tsvector`,
  places by an R*Tree or a `box`, claims and leases on the database's clock, the schema versioned. Catalog files open
  unchanged. `Error::Database` holds a `coqui_db::Error`.
- `areyto-core`'s query, its facet counts and the map, timeline and graph views are built with coqui-db's typed
  queries rather than SQL text, still one statement each; only full-text search and the spatial index are read in
  each database's SQL. An `under` term compares bytes on both databases: on SQLite it matched ignoring ASCII case.
  A whole real number (`width=1200.0`) compared for equality with a provider's integer column matches on
  PostgreSQL too, where it matched nothing.
- A query's terms on an item's own columns (`type`, `kind`, `temporality`, `structure`, `part`), in `all` or `not`,
  filter the items in one read rather than each joining the query as a set operation: `type:video -kind:episode`
  reads the items once instead of three times.
- `areyto-core`'s text search and places are coqui-db's declared indexes, kept with every write: a text index of each
  text value's words and a bounds index of each place's box, so the query has no SQL of its own left.
- A `text` term reads words the same way on both databases: runs of Unicode letters and digits, a phrase being its
  words in a row, with accents and case ignored on both (each side decomposed, its non-spacing marks dropped, then
  lower-cased by Unicode). On PostgreSQL `pelicula` now finds `película` and `naive` `naïve`, as on SQLite already;
  on both, a decomposed accent matches a composed one and `istanbul` finds `İstanbul`. On PostgreSQL a path, an
  address, a URL, a hyphenated word or a number with a point (`/music/a.mp3`, `user@example.com`, `foo-bar`, `3.14`,
  `AC/DC`) is its words, so a part of it (`mp3`, `example`, `14`, `dc`) finds it, as on SQLite already; letters are
  lower-cased by Unicode rather than the server's locale, and `x²` is the word `x²`, not `x`.
- A place whose box runs west past the antimeridian (its west above its east) is kept on SQLite, where the R*Tree
  refused it and with it the whole layer, and lies in no `within` box on either database (PostgreSQL found it in
  the boxes holding the box between its two longitudes). A `within` side of `inf` or `-inf` lies past every place.
- **Breaking:** `areyto-core`'s store is `DbStore` (`store::db`), on coqui-db's records alone: areyto writes no SQL and
  the database is the location's to choose. `DbStore::open(Location, settings)`, `open_with_password` and
  `in_memory` replace `SqlStore`'s `connect`, `connect_with_password`, `open(path)` and `in_memory`; `dialect()`,
  `compile_options()`, `SqliteStore` and the `sqlite` and `postgres` features of `areyto-core` and `areyto-server` are
  gone, both drivers always built (coqui-db at 176b23c, features `records` and `databases`). `DbStore::listens()` says
  whether the database announces to listeners, and `store::Location` is coqui-db's.
- **Breaking:** the events are a record table (`events`, keyed by its `id`, indexed by `at`), and the catalog's
  `catalog_version` table is no longer read.
- `areyto-server`: `[database] location` is read as a coqui-db location, a relative file taken from the configuration
  file's folder rather than the state directory (`path` stays in the state directory); `Loaded::catalog()` answers a
  `Location` or a `ConfigError`, `Catalog` is gone, and `serve` shares a catalog by `DbStore::listens()`.
- Breaking: `MetaLink` has `version` and `candidates` and is no longer `Eq`; `Job` has `not_before`; `Node` has
  `services` and `Needs` has `service` (a job naming a service is claimed only by a node asking it, and a node asking
  one takes only those).
- The default metadata profile ranks `remote` (a catalog that already paired the item) before `online`.
- Pairing at scan asks only providers at `embedded`, `sidecar` and `xattr`; `online` and `remote` are asked by lookups.
- An artwork request passes its edge to the provider (`ArtRef::edge`), and a container with no source has its
  pictures fetched from a provider that needs none.

- **Breaking** (a minor version, before 1.0): chapters are navigation inside an item, not entries of the catalog. A
  video's, an M4B's and an EPUB's chapters are the shape's table of contents instead of parts; `TocEntry` gained
  `selector: Option<Selector>` (a timed entry's slice, `unit_index` 0) and `unit_index` may be left out;
  `areyto_kit::chapters::parts` is `chapters::toc`; `Probed::parts` is for separate works a file holds (a cue sheet's
  tracks, a capture's flows). A rescan that no longer reports a type's chapter parts removes them, and leaves a
  person's alone.
- The app pins caney at 25434de: its web start is `caney_bootstrap.js` (`caneyStart()`) with caney's splash, and
  `pageRouteInformationProvider()` keeps the page's address.

### Removed

- **Breaking:** a library's `grace_s`, which nothing read: an item whose file is gone stays in the catalog.
- **Breaking:** what earlier builds left. A sign-in made before sign-ins were sessions, and a ticket of version 1, are
  refused: sign in again. `[convert] device` and `[[convert.sizes]]` in `areyto.cfg` are unknown keys, which the server
  does not start with: set `device` and `sizes` in the settings of the video and audio outputs. The `segments` folder
  of the state directory is no longer cleared at start; it can be deleted. The app writes a place by
  `PUT /api/v1/items/{ref}/state/place` alone.
  API: `Node::legacy_sign_in`, `node::Legacy`, `tickets::SIGN_IN_PASSWORD`, `tickets::SIGN_IN_CERTIFICATE`,
  `convert::cache::retire_segments` and `config::Convert::device` are gone; `SignIn::session` is a `String`.
- Upgrades of catalogs whose records are older than version 14, this build's: such a catalog is refused (`Error::Invalid`, naming its
  version) and left as it was. An areyto build of main at commit 103d36ae brings one of version 4 to 13 up to it.
- The `chapter` item kind of `areyto-content-video`, `areyto-content-audio` and `areyto-content-books`.

### Fixed

- A window made larger than the items loaded so far showed no more of them until it was scrolled; the next page is asked
  for at once.
- Archives and `.bin` files in folders of homebrew, settings and art under a console's folder are no longer games.
- A change of quality or a player opened again was answered busy while what it had just left was still ending; it waits up
  to a second for that.
- An item whose file no extension reads any more kept standing with nothing leading to it; it is listed with the items
  whose files are gone.
- A film with surround sound played on a Chromecast-built-in television had no sound there: it is sent stereo AAC, which
  every such device plays.
- A card whose picture waited for the converter when its viewer left was taken for one that cannot be made, and was never
  tried again until its file changed.
- A person's place in an item is written alone (`PUT /api/v1/items/{ref}/state/place`): opened by a link or after a
  reload, or beside another device, playing no longer takes away their favourite, rating, hidden mark or count, and
  the item's page offers Resume. `areyto-core` gains `Store::set_place` and `state::Place`.
- A player opened by its address, as after a reload, begins at the person's place, not at the start.
- The cards of a container's members on its page keep the top one there when the window's width changes.
- An item's page says why its detail did not come, with Try again, and a refused action is said in the app's words.
- A sign-out given up on after ten seconds ends its request, so a late answer does not clear the next person's cookie.
- A section's header holds large text on a phone and a medium window. A return to it reads again the pages loaded after
  the first only when the first page or the total changed, so an item that left does not make the list repeat or miss
  one. The content types are asked again when the node could not be reached for them. The home says when a later reading
  failed, with Try again, and shows a place written after it read.
- The app's lists keep their place: turning a phone or opening the filter panel no longer goes back to the top, and the
  item at the top stays there as the columns change. A late answer is dropped, so a list shows what was asked last. A
  page that does not load says so in words with Try again, an item's page shows the new place after playing, and playing
  that cannot go on offers Try again and the way back.
- Chrome no longer lays its own cast button over a film in the app.
- A Matroska or WebM film that is cut short, in its index, its tags or its media, or whose information names no
  writer, gives its tracks and length and plays up to where it ends, where it gave nothing. The scan says once that
  the file is cut short, with the length it says and the length it has. A title that is not UTF-8 is read as far as
  it is; damaged chapters cost only the chapters.
- An MP4 or QuickTime film with text in its movie box that is not UTF-8 (a handler's name, a chapter's title) is
  read, where the whole file was refused. One cut short after its movie box says so.
- A probe may give notices beside what it read, and a scan reports them under the entry's name. The video type reads
  every film again at the next scan.
- A conversion of an item that ends before its length gives the pieces it made before it says so.
- A Matroska file is told to the conversion planner as Matroska; every one was told as MP4. What was kept
  of each file's index is read from the file again.
- A trailer or another extra named after its film (`Film (2010)-trailer.mov`) is an extra, no second film.
- A film or a sound whose file says it runs more than 30 days is offered as it is only: planning its conversion listed
  a piece for every two seconds it claimed, which a damaged or made-up file could turn into more memory than there is.
- The player's menu names each sound by its language and its name. It showed the name in place of the language, and
  tracks all named `Surround 5.1` could not be told apart. An item's details name languages in words too.
- The app shows pictures and plays films from whichever address its page was opened at. It read them from the node's
  `public_url`, which a browser refuses to a page opened at another name or by an IP address. A session's page also comes
  with its pixels where the node is served under a prefix.
- An episode looked up beside its series, before the series was matched, is asked for again once it is; the first of a
  new series could stay without its title and picture.
- A clip in a series' `Specials` folder is a video called by its file's name, not a film. The next scan reads a library's
  videos again.
- An RAR comic or a PDF no longer lists a `thumb` that answered 404: books draws EPUB and CBZ covers alone.
- The web app's files are compressed, and a browser keeps them and asks whether they changed: a visit downloaded all of
  them again, several megabytes, uncompressed.
- The app's page under a path of a proxy: its base is the path of `[server] public_url`.
- The web app served under a mount prefix: it takes the document's base (`<base href>`, the origin and the prefix) as its
  node, not the page's origin, and every request, address the node answers as a bare path (`url`, `path`) and tile or
  picture address stays under that prefix; without a base tag the origin is used.
- The server answers while a library is scanned: a scan has a catalog connection of its own (`Node::set_scan_store`).
  Every request that read the catalog waited until the scan ended.
- An episode whose name gives no title is called by its number, not by a label found in the file; a container shows a
  member's thumbnail as its own.
- Every scanned item has a title: what its name says (a film's, an episode's, a game's), else what its bytes say, else
  its file name. The values a type reads in a name (`Recognition::hints`: a film's year, a game's region) are kept.
- An item's format is the one its type recognised (`Recognition::format`), not the first its type lists: an MP3 was
  called FLAC and a CBZ an EPUB. The next scan reads audio, books, captures, games, pictures and videos again.
- A container opens to its members: `GET /api/v1/items/{id}` and `.../parts` answered none for a photo stack, a season
  or a series (`Store::members`). `parent` is a query field; `-parent:exists` lists the top of the catalog.
- The NFO provider covers the `video` content type by its id: `video/*` named no type, so it was never asked.
- A person's rejection no longer removes the layer's other values of that facet from text search: the full-text
  rows were kept per layer and facet, and a rejection dropped them all.
- A provider's own table new to the catalog, or columns added to one, fill in for the items already catalogued:
  `records::register` clears the entries of a type's or a metadata provider's items so the next scan reads them
  again, and queues an enricher's done jobs again at idle priority, as a table made again did. A provider declaring
  a lower version than the catalog's table, the same declaration opened again, or an index added recompute nothing.
- A catalog written before providers' tables fills them in: a type's new table recomputes every item of that content
  type and a metadata provider's every item linked to it, not only the items with a record of the layer, which an
  older build never wrote for a type. Entries are cleared a thousand items to a statement, so a type with more items
  than SQLite's or PostgreSQL's limit on a statement's parameters is read again too.
- An `under` term narrows the map's lines and the graph again with a coqui-db that holds a filter's SQL to a plain
  subset: `facets::under_pattern` escapes `LIKE`'s wildcards with `!` (`facets::UNDER_ESCAPE`), not a backslash.
- On PostgreSQL, a job put under its own id moves the jobs' id sequence past it, so a new job is no longer given that
  id and refused as a duplicate.
- On SQLite, a text search over a value most items share is linear again: each match asks only whether its value was
  rejected (5,000 items: 47 s to 0.14 s in a debug build).
- On SQLite, writing a layer no longer reads every full-text row of the catalog to remove its old texts: they are
  found by rowid (a layer written among 5,000 items: 10.4 ms to about what it costs among 500).
- The books type probes a CBR: the probe has no file name, and a RAR was told only by a `.cbr` name, so every
  CBR was refused ("not an EPUB, a comic archive or a PDF") and kept no row in the books table.
- The audio type reads an MP3 whose first frame sits more than 1 KiB past its ID3 tag, or behind a stray sync in
  the padding there: lofty's guess gave up or took it for AAC ("unreadable audio: failed to parse file"). A file
  whose first bytes said MPEG is read again as MPEG.
- The games type reads a ZIP that opens with a split archive's `PK\x07\x08` marker: it listed no entries for
  recognition and did not open the archive in the probe, so the game kept no row.
- The books, audio and games types declare `reader_version` 1, so the next scan reads their files again and the
  CBRs, padded MP3s and split-marker ZIPs that an earlier build failed on get their rows.
