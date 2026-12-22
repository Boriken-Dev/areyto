# `areyto-metadata-tmdb` — API header

Header-file-style reference for the `areyto-metadata-tmdb` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (feature `web`), `serde` and `serde_json`.
No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_metadata_tmdb::Tmdb)`.

## The provider (`Tmdb`)

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_metadata_tmdb`, kind Metadata, config = TmdbConfig
pub struct Tmdb { /* shared: the API's client, the pictures' client, settings */ }
pub const ID: &str = "tmdb";
pub const CONTENT_TYPE: &str = "video";
pub const NOTICE: &str = "This product uses the TMDB API but is not endorsed or certified by TMDB.";
pub const MAX_ANSWER: u64 = 32 * 1024 * 1024;
pub const CAST: usize = 20;
pub mod kind { MOVIE = "movie", SERIES = "series", SEASON = "season", EPISODE = "episode" }
pub mod facet { ORIGINAL_TITLE, TAGLINE, AGE_RATING, STUDIO, RATING }

impl TryFrom<TmdbConfig> for Tmdb;   // refused ("off") without key_file; reads it as the Emby provider does
impl Tmdb {
    pub fn new(config: TmdbConfig, key: &str) -> Result<Tmdb, ProviderError>;
    // refused: empty key, the 32-hex short API key (it would travel in addresses), bad address or trust
}
```

- `describe`: id `tmdb`, content type `video`, location `online`, `writes` false, `artwork` true, `sends_content`
  true (a name and a year go to TMDB), `reader_version` 1, `pace` from the settings, `notices` `[NOTICE]` (level
  `info`, subject `tmdb`).
- Requests: `GET` with `Authorization: Bearer <token>` to `address`; pictures from `images` with no key. `429`/`503`
  is `busy_for(Retry-After or 60)`.
- `find(item, at)` by `item.item_kind`:
  - `movie` / `series`: `ids.tmdb` → `GET /3/{movie|tv}/{id}` (100); else `ids.imdb` (`tt…`) → `/3/find/{id}
    ?external_source=imdb_id`, one result (100); else, with a title, `/3/search/{movie|tv}?query=…` with
    `primary_release_year` / `first_air_date_year` when the year is known, again without it when no hit scores 80,
    every hit scored by `score::confidences`. Candidates: key `movie/<id>` or `tv/<id>`, title, year, poster as
    `artwork`, `detail.original_title` and `detail.summary`.
  - `season`: the series ancestor's `ids.tmdb` and its own `indexes.season` → `tv/<s>/season/<n>` (100), no request.
  - `episode`: the series' id, its season (own index or its season ancestor's) and `indexes.episode` →
    `tv/<s>/season/<n>/episode/<e>` (100), no request.
  - Otherwise, or without what it needs: none.
- `read(item, key, at)`: a key of the four shapes only (`bad_value` otherwise) → `/3/{key}?language=…` with
  `append_to_response` (`credits,external_ids,release_dates` for a film, `credits,external_ids,content_ratings` for a
  series, `credits` for an episode). Fields `title`, `original_title` (when it differs), `summary`, `tagline`, `year`,
  `rating` (one decimal, when above 0), `genre` and `studio` (networks, else companies) lists, `age_rating` (the
  `country`'s certification); ids `tmdb` (films and series only), `imdb`, `tvdb`; people: cast and guest stars by
  order (at most `CAST`) as `actor` with the character, then `Director` as `director`, `Screenplay`/`Writer`/`Teleplay`
  as `writer`; the date as a time (`aired` for series and episodes, else `released`); artwork poster (still for an
  episode) and backdrop.
- Artwork keys `<role><path>` (`poster/abc.jpg`): `artwork` fetches `{images}/t/p/w<N><path>` at the smallest width
  of its role not under `art.edge` (poster 92–780, backdrop 300–1280, still 92–300), else `original`. A key of
  another role or a path other than `/<letters, digits, _ or ->.<jpg|png|svg>` is `bad_value`, and nothing is asked.

## Settings (`TmdbConfig`)

```rust
pub struct TmdbConfig {
    pub key_file: String,    // the API Read Access Token, mode 0600; empty: off
    pub address: String,     // default "https://api.themoviedb.org"
    pub images: String,      // default "https://image.tmdb.org"
    pub ca_file: String,
    pub fingerprint: String, // for a proxy of one's own; not with ca_file
    pub language: String,    // default "en-US"
    pub country: String,     // default "US"
    pub per_second: u32,     // default 8
    pub at_once: u32,        // default 2
}
```

## `score`

```rust
pub struct Hit { pub title: String, pub original: Option<String>, pub year: Option<i32> }
pub const EXACT: i32 = 70; pub const PREFIX: i32 = 35; pub const YEAR: i32 = 20;
pub const ONLY: i32 = 10;  pub const TIED: i32 = 60;
pub fn clean(title: &str) -> String;   // runs of non-alphanumerics → one space, trimmed, lowercase
pub fn confidences(name: &str, year: Option<i32>, hits: &[Hit]) -> Vec<u8>;   // in the hits' order
```

A title or original title equal to the name after `clean`: 70; the name its first words: 35; otherwise 0 and nothing
more. Both years known: +20 within one, −20 further. No year known and the only exact hit: +10. Equal scores are
capped at 60. Clamped to 0..=100.

## `dto`

TMDB's answers as its reference documents them, unknown fields ignored: `Search`, `Found`, `FindAnswer`, `Named`,
`Cast`, `Crew`, `Credits`, `ExternalIds`, `ReleaseDates`, `CountryReleases`, `Release`, `ContentRatings`,
`ContentRating`, `Details`.
