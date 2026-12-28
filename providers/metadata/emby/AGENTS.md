# `areyto-metadata-emby` — API header

Header-file-style reference for the `areyto-metadata-emby` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (feature `web`), `serde` and `serde_json`.
No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_metadata_emby::Emby)`.

## The provider (`Emby`)

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_metadata_emby`, kind Metadata, config = EmbyConfig
pub struct Emby { /* shared: client, settings, the list as last read, pairs found */ }
pub const ID: &str = "emby";
pub const CONTENT_TYPES: &[&str] = &["video", "audio"];
pub const TYPES: &str = "Movie,Series,Season,Episode,MusicAlbum,Audio,MusicVideo,Video";   // IncludeItemTypes
pub const FIELDS: &str;            // the `Fields` asked: Path, ProviderIds, Overview, Genres, Studios, People, ...
pub const MAX_ANSWER: u64 = 64 * 1024 * 1024;
pub mod facet { ORIGINAL_TITLE, TAGLINE, AGE_RATING, STUDIO, RATING }   // "original_title", ...

impl TryFrom<EmbyConfig> for Emby;  // reads `key_file`: refused when address or key file is empty, unreadable,
                                    // readable by group or others (Unix), or empty
impl Emby {
    pub fn new(config: EmbyConfig, key: &str) -> Result<Emby, ProviderError>;   // refused: bad address or trust
    pub fn discovered(&self) -> Vec<PathPair>;   // the pairs found by comparing paths so far
}
pub fn record(dto: &dto::Item) -> Record;
pub fn catalog(scheme: &str) -> String;     // `Tmdb` → `tmdb`, `MusicBrainzAlbum` → `musicbrainz_album`, `AniDB` → `anidb`
```

- `describe`: id `emby`, content types `video` and `audio`, location `remote`, `writes` false, `artwork` true,
  `sends_content` false, `reader_version` 1, `pace` from the settings.
- Requests: `GET` only, no redirect followed, headers `X-Emby-Token` (Emby) and `Authorization: MediaBrowser
  Client="areyto", Token="…"` (Jellyfin). The key is never in an address; errors name the path without its query.
  `429` or `503` is `error::busy_for(Retry-After or 60)`; `404` is `not_found`; anything else `internal`.
- The list: `GET {address}/Items` (or `/Users/{user}/Items`) with `Recursive`, `IncludeItemTypes`, `Fields`,
  `StartIndex`, `Limit` (`page`), until `TotalRecordCount`; kept `index_minutes`, read again after.
- `find(item, at)`: `at` is never used.
  - An item with `source` and `key`: the server's items whose path is the key under a pair. Configured pairs first,
    then pairs found earlier, then (with `discover`) the one server path ending with `/<key>`: its root becomes a
    pair `{there, source, here: ""}`. Several paths ending alike: nothing. One item: confidence 100; several on one
    path: 50 each (a person decides). `detail.path`, `detail.matched` (the pair used), `detail.type`; `year`; the
    first picture as `artwork`.
  - A `series`, `season` or `album` with `members`: each member matched as above; the container they name
    (`SeriesId`, `SeasonId`, `AlbumId` else `ParentId`), most named first: 100 when every matched member names it,
    else `60 × share`.
  - Anything else: none. A name is never searched.
- `read(item, key, at)`: the list's item with that id, else `GET …/Items?Ids=<key>` for one added since (an id of
  letters, digits and `-` only). The record: fields `title`, `original_title` (when it differs), `summary`, `year`,
  `series`, `tagline`, `age_rating`, `rating` (one decimal), `genre` and `studio` (lists); ids by `catalog`, plus
  `emby`; people (`Actor`/`GuestStar` as `actor` with the character, `Director`, `Writer`, others by `catalog`);
  the premiere as a day (`aired` for an episode, else `released`); artwork.
- Artwork keys `<id>/<Type>/<index>/<tag>` for `Primary` (`still` for an episode or video, `cover` for an album or
  song, else `poster`), `Backdrop` (the first), `Logo`, `Thumb`. `artwork(item, art, at)` fetches
  `/Items/{id}/Images/{Type}/{index}?tag=…&quality=90`, with `maxWidth` and `maxHeight` when `art.edge` is set; a key
  it could not have written is `bad_value` and nothing is asked.

## Settings (`EmbyConfig`, `PathPair`)

```rust
pub struct EmbyConfig {
    pub address: String,       // "https://media.lan:8920", "/emby" after it when the server wants it; empty: off
    pub key_file: String,      // a file holding the API key, mode 0600; empty: off
    pub ca_file: String,       // PEM authorities in place of the system's
    pub fingerprint: String,   // SHA-256 of the one certificate to accept (64 hex, ':' allowed); not with ca_file
    pub user: String,          // read `/Users/<user>/Items`; empty: `/Items`
    pub paths: Vec<PathPair>,
    pub discover: bool,        // default true
    pub index_minutes: u32,    // default 30
    pub page: u32,             // default 500
    pub per_second: u32,       // default 8
    pub at_once: u32,          // default 2
}
pub struct PathPair { pub there: String, pub source: String, pub here: String /* default "" */ }
```

In the schema `address`, `ca_file` and `fingerprint` are `x-destination` (they decide who receives the key) and
`key_file` is `x-secret-name`.

## `dto`

`dto::Item` (`BaseItemDto`'s fields read, PascalCase: `Id`, `Name`, `OriginalTitle`, `Path`, `Type`, `ProviderIds`,
`ImageTags`, `BackdropImageTags`, `SeriesId`, `SeriesName`, `SeasonId`, `AlbumId`, `ParentId`, `IndexNumber`,
`ParentIndexNumber`, `ProductionYear`, `PremiereDate`, `Overview`, `Genres`, `Studios`, `People`, `CommunityRating`,
`OfficialRating`, `Taglines`), `dto::Named`, `dto::PersonDto`. Unknown fields are ignored.
