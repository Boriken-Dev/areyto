# areyto-content-books

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_books/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Books and comics as areyto items: EPUBs as reflowable sequences of sections with their table of contents, comic
archives as fixed pages read in pairs after the cover, and each placed in its series, volume and story arc.
Documentation: <https://boriken-dev.github.io/areyto/>.

## Features

- **Told apart by their first bytes and name**: EPUB (its stored `mimetype` entry), CBZ, CBR and PDF.
- **EPUB**: the package document's title, authors and other creators with their roles, language, publisher, ISBN,
  date, subjects and description; the series from an EPUB 3 collection or Calibre's `calibre:series`; the spine as
  sections in reading order, right to left from the spine or a right-to-left language, fixed when pre-paginated;
  the table of contents from the navigation document, or the NCX of an EPUB 2, each entry kept in the shape's table
  of contents, opening a section; a chapter is navigation, not an entry of the catalog.
- **CBZ**: pages in reading order (`p2` before `p10`, debris skipped) and `ComicInfo.xml`: series, volume, number,
  story arc, creators by role, publisher, imprint, genres, characters, teams, locations, age rating, date, manga
  and its direction, and pages flagged as covers, double spreads or bookmarks.
- **Positions**: a book at its volume of a `book_series`; a comic at its volume of a `comic_series` and its issue
  (a manga's chapter) of a `comic_volume`, and at its place in a `story_arc`.
- **Units for a reader**: a CBZ's pages in reading order, as they are or fitted to an edge, and an EPUB's sections
  and the members its manifest lists, by plain archive paths only and never a script.
- **Bounded**: entries read as text are refused over 4 MiB, a page or member over 64 MiB; CBR and PDF are
  recognised and given a shape, not opened.
- **Covers**: an EPUB's thumbnail is its cover picture (`cover-image`, or the `cover` meta), a CBZ's its first page.

## Installation

areyto loads the `plugin/` library beside this crate; it exports both providers. To use them in Rust:

```toml
[dependencies]
areyto-content-books = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features.

## Quick start

```rust
use areyto_content_books::{Format, reading_order, sniff};

assert_eq!(sniff(b"%PDF-1.7", "a.pdf").map(|(format, _)| format), Some(Format::Pdf));
let pages = reading_order(["p10.jpg", "p2.jpg", "notes.txt"].map(String::from));
assert_eq!(pages, ["p2.jpg", "p10.jpg"]);
```

## API overview

| item | what |
| --- | --- |
| `Books` | the content type `books` (a Guatiao provider): kinds `book`, `comic`, and their series, volumes and arcs |
| `BookInfo` | the embedded metadata provider `book_info`: title, summary, facets, people, date, positions |
| `sniff`, `Format` | the format of a file's first bytes and name, and how sure that is |
| `reading_order` | a comic archive's pages among its names, in reading order |
| `kind`, `facet`, `MAX_ENTRY`, `PAGE_EXTENSIONS` | the item kinds, facets and limits it knows |
| `BookFile`, `FILE_RECORD` | the type's own table: a row per file, the format it was read as and its facets |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-content-books
```

The tests build their EPUBs and comic archives as they run.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
