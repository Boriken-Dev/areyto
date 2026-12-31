# `areyto-content-books` — API header

Header-file-style reference for the `areyto-content-books` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` (its `thumbnail`), `quick-xml` 0.42 and `zip` 9.10 (deflate
through zlib-rs only). No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads; it exports both providers:
`areyto_api::guatiao::providers!(areyto_content_books::Books, areyto_content_books::BookInfo)`.

## Constants and helpers

```rust
pub const ID: &str = "books";
pub const INFO_ID: &str = "book_info";
pub const MAX_ENTRY: u64 = 4 * 1024 * 1024;
pub const MAX_MEMBER: u64 = 64 * 1024 * 1024;   // the most bytes a page or member answered as a unit
pub const MAX_PATH: usize = 1024;                  // the longest member path asked for
pub fn plain_path(path: &str) -> bool;              // relative, `/`-separated, no `..`, `.` or empty step, \, NUL
pub const PAGE_EXTENSIONS: &[&str];   // jpg jpeg png webp gif avif jxl bmp
pub mod kind { BOOK = "book", COMIC = "comic", BOOK_SERIES = "book_series", COMIC_SERIES = "comic_series",
               COMIC_VOLUME = "comic_volume", STORY_ARC = "story_arc" }
pub mod facet { AUTHOR, PUBLISHER, ISBN, SUBJECT, WRITER, PENCILLER, INKER, COLOURIST, LETTERER, IMPRINT,
                CHARACTERS, TEAMS, LOCATIONS, AGE_RATING, STORY_ARC, MANGA }   // each its lowercase name
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format { Epub, Cbz, Cbr, Pdf }
impl Format { pub fn kind(self) -> &'static str;   // Epub, Pdf: book; Cbz, Cbr: comic
              pub fn mime(self) -> &'static str; }  // its MIME type
pub fn sniff(head: &[u8], name: &str) -> Option<(Format, u8)>;
pub fn reading_order(names: impl IntoIterator<Item = String>) -> Vec<String>;
pub const FILE_RECORD: &str = "file";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct BookFile {
    pub format: String,                               // the MIME type it was read as
    // Every other field is the facet of its name (x-facet); the lists default to empty.
    pub author: Vec<String>, pub series: Option<String>, pub language: Option<String>,
    pub publisher: Option<String>, pub isbn: Option<String>, pub subject: Vec<String>,
    pub writer: Vec<String>, pub penciller: Vec<String>, pub inker: Vec<String>, pub colourist: Vec<String>,
    pub letterer: Vec<String>, pub imprint: Option<String>, pub genre: Vec<String>, pub characters: Vec<String>,
    pub teams: Vec<String>, pub locations: Vec<String>, pub age_rating: Option<String>,
    pub story_arc: Option<String>, pub manga: Option<bool>,
}
impl BookFile { pub fn declaration() -> Result<RecordDecl, ProviderError>; }   // table `file`, one row a file, version 1
```

- `sniff`: a ZIP whose first entry is `mimetype` holding `application/epub+zip` is `Epub` (95); another ZIP is
  `Epub` (80) or `Cbz` (90) by a `.epub` or `.cbz` name, else `None`; `%PDF-` is `Pdf` (60); `Rar!\x1a\x07` named
  `.cbr` is `Cbr` (90).
- `reading_order`: names with a `PAGE_EXTENSIONS` extension (case ignored), not in `__MACOSX/` and not starting
  `.`, sorted with runs of digits compared by value (equal values: fewer leading zeros first), letters case-blind.

## The content type (`Books`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_books`, kind ContentType
pub struct Books;
```

- `describe`: kinds `book` (a reflowable sequence of sections; parent `book_series`), `comic` (fixed pages,
  `pairs_after_cover`; parent `comic_volume`), and containers `book_series`, `comic_series`, `comic_volume` (parent
  `comic_series`) and `story_arc`; card `portrait`; the sixteen
  facets; formats EPUB, CBZ, CBR, PDF. `book` and `comic` declare a `units` selector (examples `0-0`, `2-5`).
  `records`: the `file` table (`BookFile::declaration`): `format` a column, every other field that facet's value of
  the item. `reader_version` 3: a CBR is read by its marker block; chapters are navigation, not stored parts.
- `recognise`: `sniff` on the head and name; its kind and confidence, or `not_mine`.
- `thumbnail(stream, edge)`: the cover through `areyto_kit::thumbnail::fit`. An EPUB's (a ZIP holding
  `META-INF/container.xml`) is the manifest item whose `properties` hold `cover-image`, else the item a `<meta
  name="cover" content="ID">` names, when the archive holds it; a comic archive's is its first page in
  `reading_order`. Read whole, at most 64 MiB. `unsupported` for a file that is not a ZIP (PDF, CBR); `not_found` for
  an EPUB naming no cover and an archive without pages. `describe` says `thumbnails`.
- `check_selector`: a `units` selector of a `book` or `comic`, normalised; anything else `bad_value`. `select` is the
  default (`unsupported`): a reader opens the whole at the part's first unit.
- `unit` (`unit_formats` EPUB and CBZ): a comic's page `index` in `reading_order`, as its own bytes when no `edge`
  is asked and `takes` holds its type, else fitted (`areyto_kit::picture::fit`); an EPUB's spine section `index`, or
  the manifest member `path` when one is asked, as its own media type with `path` its archive name. A path is
  `plain_path` or `bad_value`; a member the manifest lacks is `not_found`; a script's type is `refused`; a member past
  `MAX_MEMBER` is `refused`. A PDF or a CBR is `unsupported`, saying so.
- `probe`: a ZIP holding `META-INF/container.xml` is read as an EPUB, any other ZIP as a comic, whatever it is
  named, and a RAR (`Rar!\x1a\x07`) as a CBR. The shape is `static`, `sequence`:
  - EPUB: unit `section`, count the spine items the archive holds (paths resolved, `%XX` decoded), layout
    `reflowable` (`fixed` when `rendition:layout` is `pre-paginated`), direction `rtl` when the spine's `page-progression-direction` says so or, when it says
    nothing, the language is Arabic, Hebrew, Persian, Urdu, Yiddish, Pashto, Sindhi, Uyghur, Dhivehi or Kurdish;
    spreads `none`; `toc` from the navigation document's `nav` of type `toc` (each link that opens a spine item),
    else from the NCX's `navPoint`s.
  - Comic: unit `page`, count the pages `reading_order` finds, `fixed`, `rtl` when `Manga` is
    `YesAndRightToLeft`, spreads `pairs_after_cover`; `units` flags pages typed `FrontCover` or `BackCover` as
    covers and `DoublePage="True"` as double; `toc` from page `Bookmark`s.
  - PDF: unit `page`, no count, `fixed`, `ltr`, spreads `none`. CBR: as a comic with no count.
  - One `file` row in `own`: `format` (EPUB for an archive read as one, CBZ for another archive, PDF, CBR) and the
    facets below, each in its field. No facts and no facets of its own: the kind and the count of sections or pages
    are the item's kind and shape. A time `published`, source `type:books`, from `dc:date` or `Year`/`Month`/`Day`
    at its precision.
  - An EPUB reports no parts: its contents are the shape's `toc`, each entry's `unit_index` the section it opens;
    `Shape::chapters` runs each to the one before the next later section, the last to the end of the spine.
  - Errors: not an EPUB, comic or PDF, or a malformed archive or document, is `bad_value`; an entry over
    `MAX_ENTRY` is `refused`.
- Facets: EPUB `author` (creators whose role is author, the default), `series`, `language`, `publisher`, `isbn`
  (the digits of an identifier marked or written as an ISBN), `subject`; comic `writer`, `penciller`, `inker`,
  `colourist`, `letterer`, `series`, `language`, `publisher`, `imprint`, `genre`, `characters`, `teams`,
  `locations` (each comma-separated list split), `age_rating` (not `Unknown`), `story_arc`, `manga` (`true` for
  `Yes` and `YesAndRightToLeft`).

## The embedded metadata (`BookInfo`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_metadata_book_info`, kind Metadata
pub struct BookInfo;
```

- `describe`: id `book_info`, content types `books`, location `embedded`, does not write. No table of its own:
  every field it reads is a facet value, and its people, time and positions have rows of their own.
- `find(item, at)`: reads the item's own key through `areyto_kit::KeyReader`. An EPUB, or a comic whose
  `ComicInfo.xml` names a title, series or person, is one candidate keyed by the item, titled (a comic without a
  title: `<series> #<number>`), with its year, confidence 100. Otherwise none.
- `read(item, key, at)`: a `key` other than the item's own is `bad_value`. The record: `title`, `summary`
  (`dc:description` or `Summary`), the facets as fields (a list for a facet that takes several values, and for
  `genre`); `people` with their roles (MARC codes `aut`, `ill`, `trl`, `edt` named; ComicInfo `Colorist` as
  `colourist`, `CoverArtist` as `cover_artist`); the `published` time, source `metadata:book_info`; positions:
  - EPUB with a series and an index: `{book_series <series>, axis volume, index}`.
  - Comic with `Series` and `Volume`: `{comic_series <series>, axis volume, <volume>}`, and with `Number`
    `{comic_volume "<series>/<volume>" titled "<series>, volume <volume>", axis issue (chapter for manga),
    <number>}`; without `Volume`, `{comic_series, axis issue or chapter, <number>}`. With `StoryArc` and
    `StoryArcNumber`: `{story_arc <arc>, axis arc, <number>}`. `Volume` `-1` means none.

## Gotchas

- `probe` has no file name, so a CBZ holding `META-INF/container.xml` is read as an EPUB.
- Page flags index `reading_order`'s pages; an archive whose `ComicInfo.xml` counted pages another way is flagged
  as written.
- A sidecar `ComicInfo.xml` beside a folder of images, PDF page counts and outlines, and CBR contents are not read
  yet.
