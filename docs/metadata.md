# Metadata from other catalogs

A file with no side file and no tags has only what its name says. Three providers ask catalogs that already know it:
`cinemeta`, a public catalog of films and series that needs no key and works as installed; `emby`, an Emby or Jellyfin
server that has matched the same files; and `tmdb`, TMDB by name and year. The last two are off until their settings
name a key file.

## Lookups

A provider at location `online` or `remote` is not asked during a scan, which would wait on the network item by item.
A scan queues a lookup job for each new or changed item and each container it is in, one per provider, and for each
item a provider was never asked about, so one set up later is asked at the next scan; the process
with the `worker` role runs them, each provider's at the pace it states (`MetadataInfo::pace`: requests a second, at
once). A lookup job is claimed only by a node asking that provider's service, so an enricher worker never takes one.

- **A sure match** (at or above the library's `auto_accept`, 80 by default) is linked, read, and merged with the
  item's other records in the library's profile order: a person's edits, then side files, extended attributes and
  embedded tags, then a catalog that paired the item (`remote`), then an online service (`online`). Its title replaces
  the one the name gave; its pictures become the item's.
- **A doubtful one** waits as `pending` with what was found, for a person to choose on the item's page. Nothing of it
  is applied.
- **A match is kept**, with the provider's `reader_version`: a changed item is read again by the key it matched,
  never searched again. A provider declaring a newer `reader_version` searches again for matches no person chose.
- **A busy service** (`429`, `503`) is waited for as long as `Retry-After` says, else a minute. A failure is retried
  after 1 minute, 10 minutes, 1 hour and 6 hours, then given up.
- **Containers first**: a series, a season or an album is looked up before its members. A season's and an episode's
  TMDB match follow their series'; members that found nothing are asked again when their container links.

A person with the right `edit_metadata` picks a candidate, says none of them is right (the provider's record is
cleared and the name's title comes back; it is not asked again), or asks for a search again:

```text
GET  /api/v1/items/{ref}/matches
POST /api/v1/items/{ref}/matches     {"provider": "tmdb", "key": "movie/348"}
                                     {"provider": "tmdb", "none": true}
                                     {"provider": "tmdb", "again": true}
GET  /api/v1/items/{ref}/matches/{provider}/candidates/{n}/picture?edge=256
GET  /api/v1/notices
```

## Cinemeta (`areyto_metadata_cinemeta`)

Films, series and episodes from [Cinemeta](https://v3-cinemeta.strem.io/manifest.json), the public catalog behind
Stremio: summaries, people, ratings, genres, posters, backgrounds, logos and episodes' stills. It asks for no account
and no key, so there is nothing to set up: scan a library and its films and series are looked up.

It sends the names of films and series (never a file, a path or a person's name), and scores what it finds as the
table under TMDB says. An item that already carries an `imdb` id is read by it instead. An episode follows its
series' match by its season and number. Of two films with the same name and year, the one it lists first, the better
known, is taken; a season of its own has nothing there. To send nothing, turn it off
(`PUT /api/v1/providers/areyto_metadata_cinemeta/settings`, or the app's form):

```json
{"enabled": false}
```

A library whose metadata order leaves out `online` never asks it either.

## An Emby or Jellyfin server (`areyto_metadata_emby`)

It reads the server's whole list once (paged) and matches each item by its file: the server's path, mapped to a
source here. It never guesses from a name, and it only reads.

1. In the server's dashboard, under API keys, make a key for areyto.
2. Put it alone in a file only the account running areyto may read: `install -m 600 /dev/null
   /etc/areyto/emby.key`, then write the key into it. A key file others may read is refused.
3. If the server's certificate is its own (expired, or naming another host), take its SHA-256 fingerprint (with an `https` address: a fingerprint and `http` are refused together), for
   example with `openssl s_client -connect media.lan:8920 </dev/null | openssl x509 -noout -fingerprint -sha256`,
   and pin it: exactly that certificate is accepted, its name and dates not asked. Otherwise leave the trust to the
   system, or name a CA file.
4. Set its settings (`PUT /api/v1/providers/areyto_metadata_emby/settings`, or the app's form):

```json
{
  "address": "https://media.lan:8920",
  "key_file": "/etc/areyto/emby.key",
  "fingerprint": "3f:9a:…:c1",
  "paths": [
    {"there": "/vault/media/movies", "source": "films"},
    {"there": "/vault/media/tv", "source": "series"}
  ]
}
```

`paths` may be left out: a pair is found by comparing the ends of the server's paths with an item's key, when exactly
one of the server's folders ends that way, and each candidate says which pair matched it. `user` reads one person's
view (`/Users/{id}/Items`) instead of the whole library; `index_minutes` (30) is how long the list is kept;
`per_second` (8) and `at_once` (2) its pace.

## TMDB (`areyto_metadata_tmdb`)

It sends a film's or a series' name and year to TMDB, so it says `sends_content`; an item already carrying a `tmdb`
or `imdb` id (from a side file, or from Emby) is read by that id instead.

1. Make a TMDB account, then under Settings → API (themoviedb.org/settings/api) request an API key.
2. Copy the **API Read Access Token** (the long one, not the 32-character API key, which is refused because it would
   travel in every address) into a file only areyto's account may read, as above.
3. Set its settings:

```json
{"key_file": "/etc/areyto/tmdb.token", "language": "en-US", "country": "US"}
```

A hit is scored by its title and year:

| what | points |
| --- | --- |
| the title or the original title, cleaned, is the name | 70 |
| the name is the first words of the title or the original title | 35 |
| both years known, the same | +20 |
| both years known, one apart | +15 |
| both years known, further apart | −20 |
| no year known, and the only hit with the name exactly | +10 |
| another hit scores the same | at most 60 |

So an exact title in the right year (90) is linked, a remake is told apart by its year, and two hits as good as each
other wait for a person. TMDB's terms ask for "This product uses the TMDB API but is not endorsed or certified by
TMDB." wherever what it says is shown: the app shows it on the item's page.
