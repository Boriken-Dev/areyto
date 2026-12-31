# `areyto-tiles-xyz` — API header

Header-file-style reference for the `areyto-tiles-xyz` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `areyto-kit` (its `web` client). No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_tiles_xyz::Xyz)`.

## Items

```rust
pub const ID: &str = "xyz";
pub const OSM_ADDRESS: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
pub const OSM_TITLE: &str = "OpenStreetMap";
pub const OSM_ATTRIBUTION: &str = "© OpenStreetMap contributors";
pub const OSM_COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";
pub const OSM_MAX_ZOOM: u8 = 19;
pub const USER_AGENT: &str;            // "areyto/<version> (map tiles; +https://github.com/Boriken-Dev/areyto)"
pub const AT_ONCE: usize = 2;          // requests to the service at once
pub const FRESH_UNSAID_S: u64 = 604_800;   // a week: a tile the service says nothing of
pub const MAX_TILE: u64 = 1_048_576;   // the largest tile taken
pub const PAUSE_FIRST: Duration = 60 s;    pub const PAUSE_MOST: Duration = 24 h;
pub const UNREACHED: Duration = 30 s;      // the pause after no answer at all
pub const KEPT_MB: u64 = 256;

#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]   // Default: every field's default below
pub struct XyzConfig {
    pub enabled: bool,        // true; false: not built (`error::off`), nothing asked
    pub address: String,      // OSM_ADDRESS; {z}, {x}, {y}; https://, or http:// to this machine
    pub title: String,        // OSM_TITLE
    pub attribution: String,  // OSM_ATTRIBUTION
    pub copyright: String,    // OSM_COPYRIGHT; empty for none
    pub min_zoom: u8,         // 0
    pub max_zoom: u8,         // OSM_MAX_ZOOM; at most 30
    pub kept_in: String,      // empty: <cache>/areyto/tiles/<service>
    pub kept_mb: u64,         // KEPT_MB; 0 keeps none
}

#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_tiles_xyz`, kind Tiles, config XyzConfig
pub struct Xyz;                     // clones share the kept tiles, the requests in flight and the pause
impl TryFrom<XyzConfig> for Xyz { type Error = ProviderError; }   // Xyz::open(config, PAUSE_FIRST)
impl Xyz {
    pub fn open(config: XyzConfig, pause_first: Duration) -> Result<Xyz, ProviderError>;
    pub fn paused_for(&self) -> Option<Duration>;   // how much longer nothing is asked, after a refusal
    pub fn pauses(&self) -> u64;                    // refusals that started a pause, one a pause
}
```

- `open`: `error::off` when `enabled` is false; `bad_value` for an address without `{z}`, `{x}` and `{y}`, with any
  other `{...}` (no `{s}` subdomains), with a host in braces, that is not `https://` (or `http://` to `localhost`, a
  loopback address), or zooms out of order or past 30. Nothing is read, made or asked: the kept folder is read at the
  first tile and made at the first one kept. The cache folder is `$CACHE_DIRECTORY` (a
  systemd unit's), else `$XDG_CACHE_HOME`, else `%LOCALAPPDATA%`, else `$HOME/.cache`, else on Unix `/var/cache`; under
  it `areyto/tiles/<host and path before the first placeholder, made a plain name>`. A folder that cannot be written
  keeps nothing, and the log says so once.

## `Xyz` as `Tiles`

- `describe`: id `xyz`; `title`, `attribution`, `copyright` as set, trimmed; `format` by the address's extension
  (`.jpg`/`.jpeg` `image/jpeg`, `.webp` `image/webp`, else `image/png`); the zooms as set; `offline` false.
- `fresh_tile(z, x, y)`: coordinates outside the zooms or past the edge of `z`: `bad_value`, before any request. A
  kept tile still in its time: answered from disk, `fresh_s` what is left of it. Otherwise one request (shared by every
  caller asking the same tile meanwhile, at most `AT_ONCE` at a time), `GET` of the template filled in, carrying
  `User-Agent: USER_AGENT` and, for a kept tile, `If-None-Match` (its `ETag`) and `If-Modified-Since` (its
  `Last-Modified`), nothing else of the caller:
  - `2xx` with a PNG, JPEG or WebP body (told by its bytes; a `Content-Type` other than `image/*` refused) of at most
    `MAX_TILE`: kept for `Cache-Control: max-age` seconds, else until `Expires`, else `FRESH_UNSAID_S` (`no-cache`: 0);
    not kept under `no-store`; `mime` from its bytes. `304` for a kept tile: its time starts again as the answer says.
  - `404`: `not_found`. `403`/`429`: a pause (below); the kept tile past its time if there is one, else
    `busy_for(the pause left)`.
  - No answer, another status, no picture or too large: the kept tile past its time (`fresh_s` `Some(0)`) if there is
    one, else `internal` (the server answers 502). Nothing of such an answer is kept.
- `tile`: `fresh_tile`'s image.
- **Pauses.** A refusal while not paused pauses every request for the next pause (`pause_first`, then twice the last,
  up to `PAUSE_MOST`) or the `Retry-After` seconds when longer, and writes one line to standard error naming the host,
  the status and the wait. No answer at all pauses too, always for `UNREACHED` (or `pause_first` when shorter), with no
  line and not counted by `pauses`. A tile waiting its turn when a pause begins is not asked. A tile answered (`2xx`, `304`) makes the next pause the first again.
- **Kept tiles.** `<kept_in>/<z>/<x>/<y>.tile`, the tile and what the service said of it in Guatiao's wire encoding,
  written to a `.part` file and renamed. After each write the folder is brought under `kept_mb` MiB by removing the
  tiles unused longest; a tile's last use is its file's modification time, set at each use, so the order outlives a
  restart. A file that does not decode is removed. Nothing is ever fetched to fill it.

## Gotchas

- Changing `address` keeps the old service's tiles in their folder (another name) until removed by hand; with
  `kept_in` set, use one folder a service.
- The credit is the settings': pointing `address` at another service without its `attribution` shows the wrong one.
- Kept tiles are shared by every process on one cache folder only by the files: two processes may each fetch a tile
  once.
