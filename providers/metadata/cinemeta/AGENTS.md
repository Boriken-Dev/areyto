# `areyto-metadata-cinemeta` — API header

Header-file-style reference for the `areyto-metadata-cinemeta` crate: every public item with its signature, contract
and gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (feature `web`), `serde` and `serde_json`.
No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_metadata_cinemeta::Cinemeta)`.

## The provider (`Cinemeta`)

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_metadata_cinemeta`, kind Metadata, config = CinemetaConfig
pub struct Cinemeta { /* shared: clients, settings, the last series read */ }
pub const ID: &str = "cinemeta";
pub const CONTENT_TYPE: &str = "video";
pub const NOTICE: &str;                          // where what it says comes from
pub const MAX_ANSWER: u64 = 32 * 1024 * 1024;
pub const KEPT: usize = 8;                       // series kept between their episodes' lookups
pub const KEPT_FOR: Duration = 1 h;
pub mod kind { MOVIE = "movie", SERIES = "series", SEASON = "season", EPISODE = "episode" }
pub mod facet { RATING = "rating" }

impl TryFrom<CinemetaConfig> for Cinemeta;       // refused when `enabled` is false or an address is not usable
```

- **On as loaded**: with no settings it asks the public service. A test that scans films must leave it out or point
  it at a server of its own.
- `describe`: id `cinemeta`, content type `video`, location `online`, `writes` false, `artwork` true,
  `sends_content` true (names of films and series), `reader_version` 3, `pace` from the settings, `notices` `[NOTICE]`.
- `find(item, at)` by `item.item_kind`:
  - `movie` / `series`: `ids.imdb` (`tt…`) → `/meta/{kind}/{id}.json` (100); unknown there, or without one, the title
    → `/catalog/{kind}/top/search={title}.json`, scored by `areyto_kit::score::confidences`, `first_of_equals` and
    `known_otherwise`, hits scoring 0 or with no
    IMDb id left out.
  - `episode`: its series ancestor's `ids.imdb`, its season (its own index or its season's) and `indexes.episode` →
    `series/<id>/<season>/<episode>` (100) when the series has it. The series is asked once and kept.
  - A season, or an item without what it needs: none, nothing asked.
- `read(item, key, at)`: `movie/<id>`, `series/<id>` or `series/<id>/<season>/<episode>` only (`bad_value`
  otherwise; `not_found` for a title or an episode it lacks). Fields `title`, `summary`, `year`, `rating`, `genre`; ids
  `imdb`, `tmdb` (never on an episode); people `actor`, `director`, `writer`; the date as a time (`released`, `aired`).
- Artwork keys `poster/<id>`, `backdrop/<id>`, `logo/<id>`, `still/<id>/<season>/<episode>`: posters at 450, 750 or
  2250 on the longer edge, backdrops 480 or 1920, stills 300 or 780, the smallest not under `art.edge`. Any other key is
  `bad_value`, and nothing is asked.

## Settings (`CinemetaConfig`)

```rust
pub struct CinemetaConfig {
    pub enabled: bool,        // default true
    pub address: String,      // default "https://v3-cinemeta.strem.io"
    pub images: String,       // default "https://images.metahub.space"
    pub stills: String,       // default "https://episodes.metahub.space"
    pub follow: Vec<String>,  // where it may redirect: default cinemeta-live.strem.io and image.tmdb.org
    pub per_second: u32,      // default 4
    pub at_once: u32,         // default 2
}
```

## `dto`

Cinemeta's answers, unknown fields ignored and `null` read as absent: `Search`, `Answer`, `Meta`, `Episode`.
