# `areyto-metadata-nfo` — API header

Header-file-style reference for the `areyto-metadata-nfo` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` and `quick-xml` 0.42. No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_metadata_nfo::Nfo)`.

## The provider (`Nfo`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_metadata_nfo`, kind Metadata
pub struct Nfo;
pub const ID: &str = "nfo";
pub const CONTENT_TYPE: &str = "video";
pub const MAX_SIZE: u64 = 1024 * 1024;
pub const MAX_ART: u64 = 32 * 1024 * 1024;
pub const ART_ONLY: u8 = 80;
pub const ART_EXTENSIONS: &[(&str, &str)];   // jpg, jpeg (image/jpeg), png, webp, in that order
pub mod kind { MOVIE = "movie", EPISODE = "episode", SERIES = "series", SEASON = "season" }
pub mod facet { ORIGINAL_TITLE, SORT_TITLE, TAGLINE, AGE_RATING, STUDIO, COUNTRY }   // "original_title", ...
```

- `describe`: id `nfo`, content types `video` (the type's id), location `sidecar`, `writes`, `artwork`,
  `reader_version` 1 (the pictures beside an item became its artwork); facets title, original_title,
  sort_title, summary, tagline, age_rating, series, genre, labels, studio, country, year, people. No table of its
  own: every field it reads is a facet value, and its ids, people, times and positions have rows of their own.
- `find(item, at)`: the NFOs that exist for the item. An item of kind `series`, or whose key is a folder:
  `<key>/tvshow.nfo` (confidence 95). Otherwise `<folder>/<stem>.nfo` (95), then `<folder>/movie.nfo` (80) unless the
  item is an `episode`. A candidate carries the NFO's `title` and `year` and `detail.root`, the root element's name.
  One that does not parse is still named, with confidence 10 and no title, so reading it reports why. When no NFO
  exists but pictures do (below), one candidate keyed by the first picture's key, confidence `ART_ONLY` (80, the
  default `auto_accept`), no title, `detail.art` the roles found.
- The pictures beside an item, one for each role, the first found of its names, each tried with the extensions of
  `ART_EXTENSIONS` in order. Beside a file `<stem>.<ext>`: `<stem>-poster`, then `poster` and `folder` (`poster`);
  `<stem>-cover`, then `cover` (`cover`); `<stem>-fanart`, `<stem>-backdrop`, then `fanart` and `backdrop`
  (`backdrop`); `<stem>-thumb` (`thumb`); `<stem>-logo`, then `logo` (`logo`). An `episode` takes no bare name (its
  folder is its season's). A `series`, or an item whose key is a folder: the bare names inside it.
- `read(item, key, at)`: a key with an extension of `ART_EXTENSIONS` answers a record of the item's pictures alone
  (`artwork`), `not_found` when there are none; an NFO's record also holds them. Another key not ending `.nfo` is
  `bad_value`; over `MAX_SIZE` is `refused`; not UTF-8 (a BOM is
  allowed) or not well-formed XML is `bad_value`. The record:
  - `fields`: `title`, `originaltitle`, `sorttitle`, `plot` (or `outline` when there is no plot) as `summary`,
    `tagline`, `mpaa` as `age_rating`, `showtitle` as `series`, each as text; `year` as an integer; every `genre`,
    `tag` (as `labels`), `studio` and `country` as lists of text.
  - `ids`: `<uniqueid type="X">` as `X` lowercased; `imdbid`, `tmdbid`, `tvdbid`, and an `id` starting `tt` (as
    `imdb`), when no `uniqueid` gave that scheme.
  - `people`: each `actor` with a `name` (role `actor`, `role` as the character), each `director` (`director`) and
    `credits` (`writer`), in document order by role.
  - `times`: `premiered` (reason `released`) for `movie` and `tvshow`, `aired` (`aired`) for `episodedetails`, as
    `areyto_kit::dates::parse` reads it, source `metadata:nfo`.
  - `positions`, for an `episodedetails` with `showtitle`, `season` and `episode`: axis `season`, index the season,
    in group `{kind: series, key: <show>, title: <show>}`; and axis `episode`, index the episode, in group
    `{kind: season, key: "<show>/<season>", title: "Season <season>", index: <season>}`.
- `write(item, record, at)`: into the first NFO `find` would name, or a new `<stem>.nfo` (`<key>/tvshow.nfo` for a
  `series`) with root `movie`, `episodedetails` or `tvshow` by the item's kind. Each field the reading maps is
  written to its element: the old elements of that name are replaced where the first stood, indented as their
  siblings. Ids replace the `uniqueid` of their type, keeping its other attributes. For each of actor, director and
  writer present in the record, all of that role are replaced; an actor already listed by name keeps its other
  children. Times of the root's reason are written at their precision (`2010`, `2010-07`, `2010-07-16`); positions
  on `season` and `episode` into an `episodedetails`, adding `showtitle` from the series group when no `series`
  field is written. Anything else is skipped with a warning notice naming it. Answers the NFO's key.
- What the record does not mention is left as it was: other elements, attributes, comments, CDATA, the XML
  declaration and whitespace. Text is written escaping only `&`, `<` and `>`.

- `artwork(item, art, at)`: the picture `art.key` names, read whole, its MIME by its extension; `bad_value` for a key
  without one of `ART_EXTENSIONS`, `refused` over `MAX_ART`, `not_found` when it is gone.

## Gotchas

- Entity and character references in text areyto rewrites come back as the characters they name; an unknown entity
  makes the NFO `bad_value`.
- A write replaces every element of a field it writes: a record with one genre leaves one `genre`.
- Times keep the UTC day: a `premiered` written from a time late in the day west of UTC may name the next day.
