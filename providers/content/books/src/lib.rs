//! Books and comics as areyto items.
//!
//! Two providers share this crate. [`Books`] is the content type: it tells EPUB, CBZ and CBR
//! comic archives and PDF apart by their first bytes and name, and probes an EPUB (package
//! document, spine, navigation) or a CBZ (pages, `ComicInfo.xml`) for the shape a reader needs:
//! sections or pages, layout, direction, spreads, double pages and the table of contents, with
//! the type facets each carries; its thumbnail is an EPUB's cover picture or a CBZ's first page. [`BookInfo`] is the embedded metadata provider that answers the
//! same as a record, with the book's place in its series, or the comic's in its series, volume and
//! story arc, read through the source the core lends.

#![forbid(unsafe_code)]

mod archive;
mod comic;
mod epub;
mod xml;

use std::io::{Read, Seek, SeekFrom};

use areyto_api::facets::{FacetDef, Selector, id};
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, SelectorDef, Unit, UnitAsk,
};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo};
use areyto_api::models::{
    GroupKey, IconRef, Image, ItemRecord, ItemRef, OwnRows, Person, Record, RecordDecl,
};
use areyto_api::shape::{self, Position, SequenceShape, SetRef, Shape, TocEntry, UnitFlags};
use areyto_api::time::TimeValue;
use areyto_api::{ByteStream, ContentType, Metadata, SourceAccess, error, formats, names};
use areyto_kit::{KeyReader, Reader, dates, from_io, thumbnail};

pub use archive::MAX_ENTRY;

/// The most bytes a page or a member of a publication may have to be answered.
pub const MAX_MEMBER: u64 = 64 * 1024 * 1024;

/// The longest member path asked for, in bytes.
pub const MAX_PATH: usize = 1024;

/// Media types never answered as a member: a section's script would run in the reader.
const SCRIPTS: [&str; 4] = [
    "application/javascript",
    "text/javascript",
    "application/ecmascript",
    "text/ecmascript",
];

/// Whether `path` is a member path as an archive names one: relative, `/`-separated, no step out of the
/// publication, not empty and at most [`MAX_PATH`] bytes.
pub fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|step| !step.is_empty() && step != "." && step != "..")
}

/// Unit `ask.index` of a comic: its page in reading order, as [`areyto_kit::picture::fit`] answers it.
fn comic_page<R: Read + Seek>(
    zip: &mut archive::Archive<R>,
    ask: &UnitAsk,
) -> Result<Unit, ProviderError> {
    if ask.path.is_some() {
        return Err(error::bad_value(
            "a comic's units are pages by number, not members by path",
        ));
    }
    let pages = reading_order(zip.names());
    let name = pages
        .get(ask.index as usize)
        .ok_or_else(|| error::not_found(&format!("page {} of {}", ask.index, pages.len())))?;
    let bytes = zip.bytes(name, MAX_MEMBER)?;
    areyto_kit::picture::fit(&bytes, ask.edge, &ask.takes)
}

/// Section `ask.index` of an EPUB, or the member `ask.path` its manifest lists, as it is.
fn epub_member<R: Read + Seek>(
    zip: &mut archive::Archive<R>,
    book: &epub::Epub,
    ask: &UnitAsk,
) -> Result<Unit, ProviderError> {
    let path = match &ask.path {
        Some(path) => {
            if !plain_path(path) {
                return Err(error::bad_value(
                    "a member path is relative, without '..', and at most 1024 bytes",
                ));
            }
            path.clone()
        }
        None => book.spine.get(ask.index as usize).cloned().ok_or_else(|| {
            error::not_found(&format!("section {} of {}", ask.index, book.spine.len()))
        })?,
    };
    let (_, media) = book
        .manifest
        .iter()
        .find(|(member, _)| *member == path)
        .ok_or_else(|| error::not_found("no such member in the publication's manifest"))?;
    let media = if media.is_empty() {
        "application/octet-stream"
    } else {
        media.as_str()
    };
    if SCRIPTS.iter().any(|s| formats::matches(s, media)) {
        return Err(error::refused("a script is never answered"));
    }
    let bytes = zip.bytes(&path, MAX_MEMBER)?;
    Ok(Unit {
        format: media.to_string(),
        bytes: bytes.into(),
        path: Some(path),
        width: None,
        height: None,
    })
}
pub use comic::{PAGE_EXTENSIONS, reading_order};

/// The content type's id.
pub const ID: &str = "books";

/// The embedded metadata provider's id.
pub const INFO_ID: &str = "book_info";

/// The item kinds of books and comics.
pub mod kind {
    /// A book: an EPUB, or a PDF.
    pub const BOOK: &str = "book";
    /// One comic issue, or a manga chapter or volume.
    pub const COMIC: &str = "comic";
    /// The books of one series.
    pub const BOOK_SERIES: &str = "book_series";
    /// The issues of one comic series.
    pub const COMIC_SERIES: &str = "comic_series";
    /// One volume of a comic series.
    pub const COMIC_VOLUME: &str = "comic_volume";
    /// A story told across issues.
    pub const STORY_ARC: &str = "story_arc";
}

/// The kinds a person may cut into ranges of their units.
const CUT: [&str; 2] = [kind::BOOK, kind::COMIC];

/// The facets books and comics carry beyond areyto's common ones (`series`, `language`, `genre`).
pub mod facet {
    /// A book's author.
    pub const AUTHOR: &str = "author";
    /// The publisher.
    pub const PUBLISHER: &str = "publisher";
    /// The ISBN, digits only.
    pub const ISBN: &str = "isbn";
    /// A book's subjects, as written.
    pub const SUBJECT: &str = "subject";
    /// A comic's writer.
    pub const WRITER: &str = "writer";
    /// A comic's penciller.
    pub const PENCILLER: &str = "penciller";
    /// A comic's inker.
    pub const INKER: &str = "inker";
    /// A comic's colourist.
    pub const COLOURIST: &str = "colourist";
    /// A comic's letterer.
    pub const LETTERER: &str = "letterer";
    /// The publisher's imprint.
    pub const IMPRINT: &str = "imprint";
    /// Characters who appear.
    pub const CHARACTERS: &str = "characters";
    /// Teams who appear.
    pub const TEAMS: &str = "teams";
    /// Places where it happens.
    pub const LOCATIONS: &str = "locations";
    /// The age rating, as written.
    pub const AGE_RATING: &str = "age_rating";
    /// The story arc.
    pub const STORY_ARC: &str = "story_arc";
    /// Whether it is manga.
    pub const MANGA: &str = "manga";
}

/// The name of the content type's own table, one [`BookFile`] row per probed file.
pub const FILE_RECORD: &str = "file";

/// A probed file's row in the content type's table: the format it was read as, and its type facets, each
/// a facet value of the item kept once. Its kind and its count of sections or pages are the item's kind
/// and shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct BookFile {
    /// The format it was read as, a MIME type: an archive holding an EPUB's container is an EPUB, whatever
    /// its name.
    pub format: String,
    /// An EPUB's authors: the `author` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "author"))]
    pub author: Vec<String>,
    /// The series: the `series` facet.
    #[schema(annotate("x-facet", "series"))]
    pub series: Option<String>,
    /// The language: the `language` facet.
    #[schema(annotate("x-facet", "language"))]
    pub language: Option<String>,
    /// The publisher: the `publisher` facet.
    #[schema(annotate("x-facet", "publisher"))]
    pub publisher: Option<String>,
    /// An EPUB's ISBN, digits only: the `isbn` facet.
    #[schema(annotate("x-facet", "isbn"))]
    pub isbn: Option<String>,
    /// An EPUB's subjects: the `subject` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "subject"))]
    pub subject: Vec<String>,
    /// A comic's writers: the `writer` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "writer"))]
    pub writer: Vec<String>,
    /// A comic's pencillers: the `penciller` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "penciller"))]
    pub penciller: Vec<String>,
    /// A comic's inkers: the `inker` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "inker"))]
    pub inker: Vec<String>,
    /// A comic's colourists: the `colourist` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "colourist"))]
    pub colourist: Vec<String>,
    /// A comic's letterers: the `letterer` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "letterer"))]
    pub letterer: Vec<String>,
    /// A comic's imprint: the `imprint` facet.
    #[schema(annotate("x-facet", "imprint"))]
    pub imprint: Option<String>,
    /// A comic's genres: the `genre` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "genre"))]
    pub genre: Vec<String>,
    /// A comic's characters: the `characters` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "characters"))]
    pub characters: Vec<String>,
    /// A comic's teams: the `teams` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "teams"))]
    pub teams: Vec<String>,
    /// A comic's locations: the `locations` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "locations"))]
    pub locations: Vec<String>,
    /// A comic's age rating: the `age_rating` facet.
    #[schema(annotate("x-facet", "age_rating"))]
    pub age_rating: Option<String>,
    /// A comic's story arc: the `story_arc` facet.
    #[schema(annotate("x-facet", "story_arc"))]
    pub story_arc: Option<String>,
    /// Whether a comic is manga, when it says it is: the `manga` facet.
    #[schema(annotate("x-facet", "manga"))]
    pub manga: Option<bool>,
}

impl BookFile {
    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<BookFile>(FILE_RECORD)
            .map_err(|e| error::bad_value(&format!("the file table: {e:?}")))?;
        Ok(decl.title("Book file"))
    }

    /// The row of `book`, read as `format`: each of its facet values in its field.
    fn of(book: &Book, format: &str) -> BookFile {
        let mut row = BookFile {
            format: format.to_string(),
            ..BookFile::default()
        };
        for (facet, value) in facets_of(book) {
            if facet == facet::MANGA {
                row.manga = bool::from_value(&value).ok();
                continue;
            }
            let Ok(text) = String::from_value(&value) else {
                continue;
            };
            let (one, many) = match facet {
                facet::AUTHOR => (None, Some(&mut row.author)),
                facet::SUBJECT => (None, Some(&mut row.subject)),
                facet::WRITER => (None, Some(&mut row.writer)),
                facet::PENCILLER => (None, Some(&mut row.penciller)),
                facet::INKER => (None, Some(&mut row.inker)),
                facet::COLOURIST => (None, Some(&mut row.colourist)),
                facet::LETTERER => (None, Some(&mut row.letterer)),
                facet::CHARACTERS => (None, Some(&mut row.characters)),
                facet::TEAMS => (None, Some(&mut row.teams)),
                facet::LOCATIONS => (None, Some(&mut row.locations)),
                id::GENRE => (None, Some(&mut row.genre)),
                id::SERIES => (Some(&mut row.series), None),
                id::LANGUAGE => (Some(&mut row.language), None),
                facet::PUBLISHER => (Some(&mut row.publisher), None),
                facet::ISBN => (Some(&mut row.isbn), None),
                facet::IMPRINT => (Some(&mut row.imprint), None),
                facet::AGE_RATING => (Some(&mut row.age_rating), None),
                facet::STORY_ARC => (Some(&mut row.story_arc), None),
                _ => (None, None),
            };
            if let Some(one) = one {
                *one = Some(text);
            } else if let Some(many) = many {
                many.push(text);
            }
        }
        row
    }
}

/// What a file holds, by its first bytes and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// An EPUB.
    Epub,
    /// A ZIP comic archive.
    Cbz,
    /// A RAR comic archive: recognised, not opened.
    Cbr,
    /// A PDF: recognised; its pages are not counted yet.
    Pdf,
}

impl Format {
    /// The item kind a file of this format is.
    pub fn kind(self) -> &'static str {
        match self {
            Format::Epub | Format::Pdf => kind::BOOK,
            Format::Cbz | Format::Cbr => kind::COMIC,
        }
    }

    /// Its MIME type.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Epub => formats::EPUB,
            Format::Cbz => formats::CBZ,
            Format::Cbr => formats::CBR,
            Format::Pdf => formats::PDF,
        }
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The format of a file from its first bytes and its name, and how sure that is.
pub fn sniff(head: &[u8], name: &str) -> Option<(Format, u8)> {
    let ext = extension(name);
    if head.starts_with(b"PK\x03\x04") {
        // An EPUB's first entry is `mimetype`, stored, naming its type; its bytes follow the
        // local header's name and extra field, whose lengths are at offsets 26 and 28.
        let length = |at: usize| {
            head.get(at..at + 2)
                .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        };
        if let (Some(8), Some(extra)) = (length(26), length(28)) {
            let content = 30 + 8 + extra;
            if head.get(30..38) == Some(b"mimetype")
                && head.get(content..content + 20) == Some(b"application/epub+zip")
            {
                return Some((Format::Epub, 95));
            }
        }
        return match ext.as_str() {
            "epub" => Some((Format::Epub, 80)),
            "cbz" => Some((Format::Cbz, 90)),
            _ => None,
        };
    }
    if head.starts_with(b"%PDF-") {
        return Some((Format::Pdf, 60));
    }
    if head.starts_with(b"Rar!\x1a\x07") && ext == "cbr" {
        return Some((Format::Cbr, 90));
    }
    None
}

/// What was read from a book or comic.
#[derive(Debug, Clone)]
enum Book {
    Epub(epub::Epub),
    Comic(comic::Comic),
    Opaque(Format),
}

/// Reads what `reader` holds, telling EPUB from comic by the archive's contents.
fn load<R: Read + Seek>(mut reader: R, name: &str) -> Result<Book, ProviderError> {
    let mut head = [0; 64];
    let mut got = 0;
    while got < head.len() {
        let n = reader.read(&mut head[got..]).map_err(|e| from_io(&e))?;
        if n == 0 {
            break;
        }
        got += n;
    }
    reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    // The probe passes no name, and `sniff` wants a `.cbz` or `.cbr` name for a ZIP or a RAR: a file
    // the type already recognised is told by its first bytes alone.
    let (format, _) = sniff(&head[..got], name)
        .or_else(|| head.starts_with(b"PK\x03\x04").then_some((Format::Cbz, 0)))
        .or_else(|| {
            head.starts_with(b"Rar!\x1a\x07")
                .then_some((Format::Cbr, 0))
        })
        .ok_or_else(|| error::bad_value("not an EPUB, a comic archive or a PDF"))?;
    match format {
        Format::Epub | Format::Cbz => {
            let mut zip = archive::Archive::open(reader)?;
            if zip.find("META-INF/container.xml").is_some() {
                Ok(Book::Epub(epub::read(&mut zip)?))
            } else {
                Ok(Book::Comic(comic::read(&mut zip)?))
            }
        }
        other => Ok(Book::Opaque(other)),
    }
}

fn sequence(
    unit: &str,
    count: Option<u32>,
    layout: &str,
    rtl: bool,
    spreads: &str,
) -> SequenceShape {
    SequenceShape {
        unit: unit.to_string(),
        count,
        layout: layout.to_string(),
        direction: if rtl {
            shape::direction::RTL
        } else {
            shape::direction::LTR
        }
        .to_string(),
        spreads: spreads.to_string(),
        units: Vec::new(),
        start: 0,
    }
}

fn count(n: usize) -> Option<u32> {
    u32::try_from(n).ok().filter(|n| *n > 0)
}

fn shape_of(book: &Book) -> Shape {
    let base = Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE);
    match book {
        Book::Epub(e) => Shape {
            sequence: Some(sequence(
                shape::unit::SECTION,
                count(e.spine.len()),
                if e.fixed {
                    shape::layout::FIXED
                } else {
                    shape::layout::REFLOWABLE
                },
                e.rtl,
                shape::spreads::NONE,
            )),
            toc: e
                .toc
                .iter()
                .map(|(label, unit_index)| TocEntry {
                    label: label.clone(),
                    unit_index: *unit_index,
                    selector: None,
                })
                .collect(),
            ..base
        },
        Book::Comic(c) => {
            let mut seq = sequence(
                shape::unit::PAGE,
                count(c.pages.len()),
                shape::layout::FIXED,
                c.rtl,
                shape::spreads::PAIRS_AFTER_COVER,
            );
            seq.units = comic::flags(c)
                .filter(|f| f.double || f.cover)
                .map(|f| UnitFlags {
                    index: f.index,
                    double: f.double,
                    cover: f.cover,
                    ..UnitFlags::default()
                })
                .collect();
            Shape {
                sequence: Some(seq),
                toc: comic::flags(c)
                    .filter_map(|f| {
                        f.bookmark.clone().map(|label| TocEntry {
                            label,
                            unit_index: f.index,
                            selector: None,
                        })
                    })
                    .collect(),
                ..base
            }
        }
        Book::Opaque(Format::Pdf) => Shape {
            sequence: Some(sequence(
                shape::unit::PAGE,
                None,
                shape::layout::FIXED,
                false,
                shape::spreads::NONE,
            )),
            ..base
        },
        Book::Opaque(_) => Shape {
            sequence: Some(sequence(
                shape::unit::PAGE,
                None,
                shape::layout::FIXED,
                false,
                shape::spreads::PAIRS_AFTER_COVER,
            )),
            ..base
        },
    }
}

fn push(out: &mut Vec<(&'static str, Value)>, facet: &'static str, value: Option<&str>) {
    if let Some(v) = value {
        out.push((facet, Value::from(v)));
    }
}

/// The book's facets, in order, one value each.
fn facets_of(book: &Book) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    match book {
        Book::Epub(e) => {
            for (name, _) in e.creators.iter().filter(|(_, role)| role == "author") {
                push(&mut out, facet::AUTHOR, Some(name));
            }
            push(
                &mut out,
                id::SERIES,
                e.series.as_ref().map(|(s, _)| s.as_str()),
            );
            push(&mut out, id::LANGUAGE, e.language.as_deref());
            push(&mut out, facet::PUBLISHER, e.publisher.as_deref());
            push(&mut out, facet::ISBN, e.isbn.as_deref());
            for subject in &e.subjects {
                push(&mut out, facet::SUBJECT, Some(subject));
            }
        }
        Book::Comic(c) => {
            for (name, role) in &c.people {
                let facet = match role.as_str() {
                    "writer" => facet::WRITER,
                    "penciller" => facet::PENCILLER,
                    "inker" => facet::INKER,
                    "colourist" => facet::COLOURIST,
                    "letterer" => facet::LETTERER,
                    _ => continue,
                };
                push(&mut out, facet, Some(name));
            }
            push(&mut out, id::SERIES, c.series.as_deref());
            push(&mut out, id::LANGUAGE, c.language.as_deref());
            push(&mut out, facet::PUBLISHER, c.publisher.as_deref());
            push(&mut out, facet::IMPRINT, c.imprint.as_deref());
            for (facet, values) in [
                (id::GENRE, &c.genres),
                (facet::CHARACTERS, &c.characters),
                (facet::TEAMS, &c.teams),
                (facet::LOCATIONS, &c.locations),
            ] {
                for v in values {
                    push(&mut out, facet, Some(v));
                }
            }
            push(&mut out, facet::AGE_RATING, c.age_rating.as_deref());
            push(
                &mut out,
                facet::STORY_ARC,
                c.story_arc.as_ref().map(|(a, _)| a.as_str()),
            );
            if c.manga {
                out.push((facet::MANGA, Value::from(true)));
            }
        }
        Book::Opaque(_) => {}
    }
    out
}

fn published(book: &Book, source: &str) -> Option<TimeValue> {
    let span = match book {
        Book::Epub(e) => dates::parse(e.date.as_deref()?)?,
        Book::Comic(c) => dates::date(c.year?, c.month, c.month.and(c.day))?,
        Book::Opaque(_) => return None,
    };
    Some(TimeValue {
        start: span.start,
        end: Some(span.end),
        reason: names::time_reason::PUBLISHED.to_string(),
        precision: span.precision.to_string(),
        tz: None,
        source: source.to_string(),
    })
}

fn in_group(
    kind: &str,
    key: String,
    title: String,
    index: Option<String>,
    axis: &str,
    at: String,
) -> Position {
    Position {
        set: SetRef {
            group: Some(GroupKey {
                kind: kind.to_string(),
                key,
                title,
                index,
                within: None,
            }),
            ..SetRef::default()
        },
        axis: axis.to_string(),
        index: at,
        ..Position::default()
    }
}

/// Where the book sits: in its series, or the comic in its series, volume and story arc.
fn positions_of(book: &Book) -> Vec<Position> {
    let mut out = Vec::new();
    match book {
        Book::Epub(e) => {
            if let Some((series, Some(index))) = &e.series {
                out.push(in_group(
                    kind::BOOK_SERIES,
                    series.clone(),
                    series.clone(),
                    None,
                    names::axis::VOLUME,
                    index.clone(),
                ));
            }
        }
        Book::Comic(c) => {
            let axis = if c.manga {
                names::axis::CHAPTER
            } else {
                names::axis::ISSUE
            };
            if let Some(series) = &c.series {
                match (&c.volume, &c.number) {
                    (Some(volume), number) => {
                        out.push(in_group(
                            kind::COMIC_SERIES,
                            series.clone(),
                            series.clone(),
                            None,
                            names::axis::VOLUME,
                            volume.clone(),
                        ));
                        if let Some(number) = number {
                            out.push(in_group(
                                kind::COMIC_VOLUME,
                                format!("{series}/{volume}"),
                                format!("{series}, volume {volume}"),
                                Some(volume.clone()),
                                axis,
                                number.clone(),
                            ));
                        }
                    }
                    (None, Some(number)) => {
                        out.push(in_group(
                            kind::COMIC_SERIES,
                            series.clone(),
                            series.clone(),
                            None,
                            axis,
                            number.clone(),
                        ));
                    }
                    (None, None) => {}
                }
            }
            if let Some((arc, Some(number))) = &c.story_arc {
                out.push(in_group(
                    kind::STORY_ARC,
                    arc.clone(),
                    arc.clone(),
                    None,
                    names::axis::ARC,
                    number.clone(),
                ));
            }
        }
        Book::Opaque(_) => {}
    }
    out
}

fn facet_defs() -> Vec<FacetDef> {
    let def = |id: &str, title: &str, value: &str, multi: bool| FacetDef {
        id: id.to_string(),
        title: title.to_string(),
        value: value.to_string(),
        multi,
        ..FacetDef::default()
    };
    vec![
        def(facet::AUTHOR, "Author", names::value::TEXT, true),
        def(facet::PUBLISHER, "Publisher", names::value::TERM, false),
        def(facet::ISBN, "ISBN", names::value::TEXT, false),
        def(facet::SUBJECT, "Subject", names::value::TERM, true),
        def(facet::WRITER, "Writer", names::value::TEXT, true),
        def(facet::PENCILLER, "Penciller", names::value::TEXT, true),
        def(facet::INKER, "Inker", names::value::TEXT, true),
        def(facet::COLOURIST, "Colourist", names::value::TEXT, true),
        def(facet::LETTERER, "Letterer", names::value::TEXT, true),
        def(facet::IMPRINT, "Imprint", names::value::TERM, false),
        def(facet::CHARACTERS, "Characters", names::value::TEXT, true),
        def(facet::TEAMS, "Teams", names::value::TEXT, true),
        def(facet::LOCATIONS, "Locations", names::value::TEXT, true),
        def(facet::AGE_RATING, "Age rating", names::value::TERM, false),
        def(facet::STORY_ARC, "Story arc", names::value::TEXT, false),
        def(facet::MANGA, "Manga", names::value::BOOL, false),
    ]
}

fn kind_info(
    id: &str,
    title: &str,
    card: &str,
    shape: Shape,
    parent: Option<&str>,
) -> ItemKindInfo {
    ItemKindInfo {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(IconRef::symbol(id)),
        card: Some(card.to_string()),
        shape,
        parent: parent.map(String::from),
        selectors: if CUT.contains(&id) {
            vec![SelectorDef {
                kind: names::selector::UNITS.to_string(),
                title: "Sections or pages".to_string(),
                syntax: "FIRST-LAST, unit indexes from 0, both included".to_string(),
                examples: vec!["0-0".to_string(), "2-5".to_string()],
            }]
        } else {
            Vec::new()
        },
        ..ItemKindInfo::default()
    }
}

/// Books and comics, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_content_books", name = "Books and comics")]
pub struct Books;

impl ContentType for Books {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let container = || Shape::new(shape::temporality::STATIC, shape::structure::CONTAINER);
        // What a kind is when nothing more is known: an EPUB's sections, a comic's pages.
        let book = shape_of(&Book::Epub(epub::Epub::default()));
        let comic = shape_of(&Book::Comic(comic::Comic::default()));
        let portrait = names::card::PORTRAIT;
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Books and comics".to_string(),
            icon: Some(IconRef::symbol(kind::BOOK)),
            item_kinds: vec![
                kind_info(
                    kind::BOOK,
                    "Book",
                    portrait,
                    book.clone(),
                    Some(kind::BOOK_SERIES),
                ),
                kind_info(
                    kind::COMIC,
                    "Comic",
                    portrait,
                    comic,
                    Some(kind::COMIC_VOLUME),
                ),
                kind_info(
                    kind::BOOK_SERIES,
                    "Book series",
                    portrait,
                    container(),
                    None,
                ),
                kind_info(
                    kind::COMIC_SERIES,
                    "Comic series",
                    portrait,
                    container(),
                    None,
                ),
                kind_info(
                    kind::COMIC_VOLUME,
                    "Comic volume",
                    portrait,
                    container(),
                    Some(kind::COMIC_SERIES),
                ),
                kind_info(kind::STORY_ARC, "Story arc", portrait, container(), None),
            ],
            facets: facet_defs(),
            formats: [formats::EPUB, formats::CBZ, formats::CBR, formats::PDF]
                .map(String::from)
                .to_vec(),
            name_hints: ["*.epub", "*.cbz", "*.cbr", "*.pdf"]
                .map(String::from)
                .to_vec(),
            records: vec![BookFile::declaration()?],
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            unit_formats: [formats::EPUB, formats::CBZ].map(String::from).to_vec(),
            reader_version: Some(3),
            thumbnails: true,
            // A cover is drawn from a ZIP alone: an RAR comic and a PDF have none to offer.
            thumbnail_formats: [formats::EPUB, formats::CBZ].map(String::from).to_vec(),
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let Some((format, confidence)) = probe
            .head
            .as_ref()
            .and_then(|h| sniff(h.as_ref(), &probe.name))
        else {
            return Ok(Recognition::not_mine());
        };
        Ok(Recognition {
            item_kind: format.kind().to_string(),
            confidence,
            format: Some(format.mime().to_string()),
            ..Recognition::default()
        })
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        // The stream carries no name: an archive is told EPUB or comic by what it holds.
        let book = load(Reader::new(stream), "")?;
        let source = names::source::of(names::source::TYPE, ID);
        let format = match &book {
            Book::Epub(_) => formats::EPUB,
            Book::Comic(_) => formats::CBZ,
            Book::Opaque(Format::Pdf) => formats::PDF,
            Book::Opaque(_) => formats::CBR,
        };
        let own = OwnRows::of(FILE_RECORD, &[BookFile::of(&book, format)])
            .map_err(|e| error::bad_value(&format!("a file row: {e:?}")))?;
        Ok(Probed {
            own: vec![own],
            facts: Map::new(),
            parts: Vec::new(),
            shape: Some(shape_of(&book)),
            times: published(&book, &source).into_iter().collect(),
            facets: Vec::new(),
            notices: Vec::new(),
        })
    }

    fn unit(
        &self,
        item_kind: String,
        stream: &mut dyn ByteStream,
        ask: UnitAsk,
    ) -> Result<Unit, ProviderError> {
        let _ = item_kind;
        let mut reader = Reader::new(stream);
        let mut head = [0; 8];
        let got = reader.read(&mut head).map_err(|e| from_io(&e))?;
        reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
        if head[..got].starts_with(b"%PDF-") {
            return Err(error::unsupported("a PDF's pages are not drawn yet"));
        }
        if head[..got].starts_with(b"Rar!") {
            return Err(error::unsupported("a RAR comic archive is not opened yet"));
        }
        let mut zip = archive::Archive::open(reader)?;
        if zip.find("META-INF/container.xml").is_some() {
            let book = epub::read(&mut zip)?;
            epub_member(&mut zip, &book, &ask)
        } else {
            comic_page(&mut zip, &ask)
        }
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        if !CUT.contains(&item_kind.as_str()) || selector.kind != names::selector::UNITS {
            return Err(error::bad_value(&format!(
                "a {item_kind} is not cut by '{}'",
                selector.kind
            )));
        }
        areyto_api::selector::normalise(&selector)
    }

    /// The cover fitted to `edge`: an EPUB's cover picture, a CBZ's first page. A PDF and a CBR are `unsupported`; an
    /// EPUB naming no cover and a CBZ without pages, `not_found`.
    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
        thumbnail::fit(&cover(Reader::new(stream))?, edge)
    }
}

/// The bytes of the picture on a book's or comic's cover, read from its archive.
fn cover<R: Read + Seek>(mut reader: R) -> Result<Vec<u8>, ProviderError> {
    let mut head = Vec::new();
    (&mut reader)
        .take(4)
        .read_to_end(&mut head)
        .map_err(|e| from_io(&e))?;
    if head != b"PK\x03\x04" {
        return Err(error::unsupported(
            "only an EPUB's or a comic archive's cover is drawn",
        ));
    }
    reader.seek(SeekFrom::Start(0)).map_err(|e| from_io(&e))?;
    let mut zip = archive::Archive::open(reader)?;
    let name = if zip.find("META-INF/container.xml").is_some() {
        epub::read(&mut zip)?
            .cover
            .ok_or_else(|| error::not_found("an EPUB that names no cover"))?
    } else {
        comic::reading_order(zip.names())
            .into_iter()
            .next()
            .ok_or_else(|| error::not_found("a comic archive without pages"))?
    };
    zip.bytes(&name, thumbnail::MAX_BYTES)
}

/// A book's or comic's own metadata: its EPUB package document or its `ComicInfo.xml`.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "areyto_metadata_book_info", name = "Book and comic metadata")]
pub struct BookInfo;

fn own_key(item: &ItemRef) -> Result<&str, ProviderError> {
    item.key
        .as_deref()
        .ok_or_else(|| error::bad_value("the item has no key in its source"))
}

fn title_of(book: &Book) -> Option<String> {
    match book {
        Book::Epub(e) => e.title.clone(),
        Book::Comic(c) => c.title.clone().or_else(|| {
            let series = c.series.as_ref()?;
            Some(match &c.number {
                Some(n) => format!("{series} #{n}"),
                None => series.clone(),
            })
        }),
        Book::Opaque(_) => None,
    }
}

impl Metadata for BookInfo {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            records: Vec::new(),
            reader_version: None,
            id: INFO_ID.to_string(),
            title: "Book and comic metadata".to_string(),
            content_types: vec![ID.to_string()],
            location: names::location::EMBEDDED.to_string(),
            facets: [id::TITLE, id::SUMMARY, id::SERIES, id::LANGUAGE, id::GENRE]
                .into_iter()
                .map(String::from)
                .chain(facet_defs().into_iter().map(|d| d.id))
                .collect(),
            writes: false,
            artwork: false,
            sends_content: false,
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let key = own_key(&item)?.to_string();
        let book = load(KeyReader::new(at, &key), &key)?;
        let says = match &book {
            Book::Epub(_) => true,
            Book::Comic(c) => c.title.is_some() || c.series.is_some() || !c.people.is_empty(),
            Book::Opaque(_) => false,
        };
        if !says {
            return Ok(Vec::new());
        }
        let year = published(&book, "")
            .map(|t| dates::day(t.start))
            .and_then(|d| d.get(..4)?.parse().ok());
        Ok(vec![Candidate {
            key,
            title: title_of(&book).unwrap_or_default(),
            year,
            // The file's own metadata: there is nothing to match.
            confidence: 100,
            detail: Map::new(),
            ..Candidate::default()
        }])
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        if item.key.as_deref().is_some_and(|own| own != key) {
            return Err(error::bad_value(
                "a book's metadata is read from the book itself",
            ));
        }
        let book = load(KeyReader::new(at, key), key)?;
        let source = names::source::of(names::source::METADATA, INFO_ID);
        let mut record = Record::default();
        if let Some(title) = title_of(&book) {
            record.fields.set(id::TITLE, title);
        }
        let summary = match &book {
            Book::Epub(e) => e.description.clone(),
            Book::Comic(c) => c.summary.clone(),
            Book::Opaque(_) => None,
        };
        if let Some(summary) = summary {
            record.fields.set(id::SUMMARY, summary);
        }
        // A facet with several values is a list; one with one value is that value.
        let mut grouped: Vec<(&str, Vec<Value>)> = Vec::new();
        for (facet, value) in facets_of(&book) {
            match grouped.iter_mut().find(|(f, _)| *f == facet) {
                Some((_, values)) => values.push(value),
                None => grouped.push((facet, vec![value])),
            }
        }
        let multi: Vec<String> = facet_defs()
            .into_iter()
            .filter(|d| d.multi)
            .map(|d| d.id)
            .collect();
        for (facet, mut values) in grouped {
            if values.len() == 1 && !multi.iter().any(|m| m == facet) && facet != id::GENRE {
                record.fields.set(facet, values.remove(0));
            } else {
                let mut list = List::new();
                for v in values {
                    list.push(v);
                }
                record.fields.set(facet, list);
            }
        }
        let people: Vec<(String, String)> = match &book {
            Book::Epub(e) => e.creators.clone(),
            Book::Comic(c) => c.people.clone(),
            Book::Opaque(_) => Vec::new(),
        };
        record.people = people
            .into_iter()
            .map(|(name, role)| Person {
                name,
                role,
                ..Person::default()
            })
            .collect();
        record.times.extend(published(&book, &source));
        record.positions = positions_of(&book);
        Ok(record)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
