//! Books and comics recognised, probed and read, from archives made here.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{Cursor, Write};

use areyto_api::guatiao::{Bytes, FromValue, Status};
use areyto_api::kinds::content_type::{Probe, Probed, UnitAsk};
use areyto_api::models::{ItemRef, Record};
use areyto_api::names;
use areyto_api::shape::Shape;
use areyto_api::testing::mocks::{MemorySource, MockStream};
use areyto_api::testing::suites;
use areyto_api::{ContentType, Metadata};
use areyto_content_books::{
    BookFile, BookInfo, Books, FILE_RECORD, Format, kind, reading_order, sniff,
};
use areyto_core::library::Library;
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// A ZIP of `(name, text)` entries; the first is stored, as an EPUB's `mimetype` must be.
fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (i, (name, text)) in entries.iter().enumerate() {
        let method = if i == 0 {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        w.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .expect("an entry");
        w.write_all(text.as_bytes()).expect("its bytes");
    }
    w.finish().expect("an archive").into_inner()
}

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

fn opf(language: &str) -> String {
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>A Book</dc:title>
    <dc:creator id="c1">An Author</dc:creator>
    <meta refines="#c1" property="role" scheme="marc:relators">aut</meta>
    <dc:creator id="c2">A Translator</dc:creator>
    <meta refines="#c2" property="role" scheme="marc:relators">trl</meta>
    <dc:language>{language}</dc:language>
    <dc:identifier id="id">urn:isbn:9780000000002</dc:identifier>
    <dc:date>2019-05-01</dc:date>
    <dc:publisher>A Press</dc:publisher>
    <dc:subject>Fiction</dc:subject>
    <dc:description>What it is about &amp; why.</dc:description>
    <meta property="belongs-to-collection" id="col">The Series</meta>
    <meta refines="#col" property="group-position">3</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="ch1" href="text/ch%201.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="ch1"/><itemref idref="ch2"/></spine>
</package>"##
    )
}

const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
<nav epub:type="toc"><ol>
  <li><a href="text/ch%201.xhtml">One</a></li>
  <li><a href="text/ch2.xhtml#start"><span>Two</span></a></li>
</ol></nav></body></html>"#;

fn epub(language: &str) -> Vec<u8> {
    let opf = opf(language);
    zip(&[
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("OEBPS/content.opf", &opf),
        ("OEBPS/nav.xhtml", NAV),
        (
            "OEBPS/text/ch 1.xhtml",
            "<html><body><p>One</p></body></html>",
        ),
        (
            "OEBPS/text/ch2.xhtml",
            "<html><body><p id=\"start\">Two</p></body></html>",
        ),
    ])
}

/// An EPUB 2: no navigation document, a table of contents in its NCX.
fn epub2() -> Vec<u8> {
    let opf = r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>Old Book</dc:title><dc:creator opf:role="aut">Someone</dc:creator>
    <meta name="calibre:series" content="Old Series"/><meta name="calibre:series_index" content="2"/>
  </metadata>
  <manifest><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="a" href="a.html" media-type="application/xhtml+xml"/></manifest>
  <spine toc="ncx"><itemref idref="a"/></spine></package>"#;
    let ncx = r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>
  <navPoint id="p1"><navLabel><text>Start</text></navLabel><content src="a.html"/></navPoint></navMap></ncx>"#;
    zip(&[
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            &CONTAINER.replace("OEBPS/content.opf", "content.opf"),
        ),
        ("content.opf", opf),
        ("toc.ncx", ncx),
        ("a.html", "<html/>"),
    ])
}

fn comic_info(manga: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>Chapter Six</Title><Series>Saga</Series><Volume>1</Volume><Number>6</Number>
  <Year>2012</Year><Month>12</Month>
  <Writer>Brian K. Vaughan</Writer><Penciller>Fiona Staples</Penciller>
  <Publisher>Image</Publisher><Genre>Science Fiction, Fantasy</Genre>
  <StoryArc>The Beginning</StoryArc><StoryArcNumber>2</StoryArcNumber>
  <Manga>{manga}</Manga>
  <Pages>
    <Page Image="0" Type="FrontCover"/>
    <Page Image="2" Bookmark="Chapter start"/>
    <Page Image="3" DoublePage="True"/>
  </Pages>
</ComicInfo>"#
    )
}

/// Ten pages named `p1` to `p10`, out of order, with debris a comic reader skips.
fn cbz(manga: &str) -> Vec<u8> {
    let info = comic_info(manga);
    let mut entries: Vec<(String, String)> = vec![("ComicInfo.xml".to_string(), info)];
    for n in [10, 3, 1, 2, 4, 5, 6, 7, 8, 9] {
        entries.push((format!("Saga 006/p{n}.jpg"), format!("page {n}")));
    }
    entries.push(("__MACOSX/Saga 006/._p1.jpg".to_string(), "x".to_string()));
    entries.push(("Saga 006/.DS_Store".to_string(), "x".to_string()));
    let borrowed: Vec<(&str, &str)> = entries
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    zip(&borrowed)
}

fn probe(name: &str, bytes: &[u8]) -> Probe {
    Probe {
        name: name.to_string(),
        key: name.to_string(),
        size: Some(bytes.len() as u64),
        head: Some(Bytes::from(bytes[..bytes.len().min(65_536)].to_vec())),
        ..Probe::default()
    }
}

fn record(name: &str, bytes: &[u8]) -> Record {
    let source = MemorySource::with_files([(name, bytes)]);
    BookInfo
        .read(ItemRef::for_key(name), name, &mut source.access(false))
        .expect("a record")
}

fn sequence(shape: &Shape) -> (&str, Option<u32>, &str, &str, &str) {
    let s = shape.sequence.as_ref().expect("a sequence");
    (
        s.unit.as_str(),
        s.count,
        s.layout.as_str(),
        s.direction.as_str(),
        s.spreads.as_str(),
    )
}

fn text(record: &Record, facet: &str) -> Option<String> {
    record
        .fields
        .get(facet)
        .and_then(|v| String::from_value(v).ok())
}

fn places(record: &Record) -> Vec<(String, String, String, String)> {
    record
        .positions
        .iter()
        .map(|p| {
            let g = p.set.group.as_ref().expect("a group");
            (
                g.kind.clone(),
                g.key.clone(),
                p.axis.clone(),
                p.index.clone(),
            )
        })
        .collect()
}

#[test]
fn passes_the_content_type_and_metadata_suites() {
    let probes = [
        probe("a.epub", &epub("en")),
        probe("b.cbz", &cbz("No")),
        probe("c.pdf", b"%PDF-1.7\n"),
    ];
    suites::content_type(&Books, &probes).assert_ok();
    for (name, bytes) in [("a.epub", epub("en")), ("b.cbz", cbz("No"))] {
        let source = MemorySource::with_files([(name, bytes.as_slice())]);
        suites::metadata(
            &BookInfo,
            &ItemRef::for_key(name),
            &mut source.access(false),
        )
        .assert_ok();
    }
}

#[test]
fn formats_are_told_by_their_first_bytes_and_name() {
    assert_eq!(
        sniff(&epub("en"), "anything.zip"),
        Some((Format::Epub, 95)),
        "its mimetype entry"
    );
    assert_eq!(
        sniff(&cbz("No"), "issue.cbz").map(|f| f.0),
        Some(Format::Cbz)
    );
    assert_eq!(
        sniff(&cbz("No"), "archive.zip"),
        None,
        "a ZIP is not a comic by itself"
    );
    assert_eq!(sniff(b"%PDF-1.7", "x.pdf").map(|f| f.0), Some(Format::Pdf));
    assert_eq!(
        sniff(b"Rar!\x1a\x07\x01\0", "x.cbr").map(|f| f.0),
        Some(Format::Cbr)
    );
    assert_eq!(
        Books
            .recognise(probe("a.epub", &epub("en")))
            .unwrap()
            .item_kind,
        kind::BOOK
    );
    assert_eq!(
        Books
            .recognise(probe("b.cbz", &cbz("No")))
            .unwrap()
            .item_kind,
        kind::COMIC
    );
}

#[test]
fn an_epub_is_a_reflowable_sequence_of_sections_with_a_table_of_contents() {
    let probed = Books.probe(&mut MockStream::new(epub("en"))).unwrap();
    let shape = probed.shape.clone().expect("a shape");
    assert_eq!(
        (shape.temporality.as_str(), shape.structure.as_str()),
        ("static", "sequence")
    );
    assert_eq!(
        sequence(&shape),
        ("section", Some(2), "reflowable", "ltr", "none")
    );
    let toc: Vec<_> = shape
        .toc
        .iter()
        .map(|t| (t.label.as_str(), t.unit_index))
        .collect();
    assert_eq!(toc, [("One", 0), ("Two", 1)]);
    assert!(
        probed.facets.is_empty() && probed.facts.is_empty(),
        "the type facets are the file row's"
    );
    let file = file_row(&probed);
    assert_eq!(
        file.author,
        ["An Author"],
        "the translator is not an author"
    );
    assert_eq!(file.isbn.as_deref(), Some("9780000000002"));
    assert_eq!(
        (file.format.as_str(), file.subject.as_slice()),
        ("application/epub+zip", ["Fiction".to_string()].as_slice())
    );
    assert_eq!(probed.times[0].reason, names::time_reason::PUBLISHED);

    let record = record("a.epub", &epub("en"));
    assert_eq!(text(&record, "title").as_deref(), Some("A Book"));
    assert_eq!(
        text(&record, "summary").as_deref(),
        Some("What it is about & why.")
    );
    assert_eq!(
        places(&record),
        [(
            "book_series".into(),
            "The Series".into(),
            "volume".into(),
            "3".into()
        )]
    );
    let roles: Vec<_> = record
        .people
        .iter()
        .map(|p| (p.name.as_str(), p.role.as_str()))
        .collect();
    assert_eq!(
        roles,
        [("An Author", "author"), ("A Translator", "translator")]
    );
}

#[test]
fn an_arabic_epub_reads_right_to_left_and_an_epub2_uses_its_ncx() {
    let shape = Books
        .probe(&mut MockStream::new(epub("ar")))
        .unwrap()
        .shape
        .expect("a shape");
    assert_eq!(sequence(&shape).3, "rtl");
    let old = Books
        .probe(&mut MockStream::new(epub2()))
        .unwrap()
        .shape
        .expect("a shape");
    let toc: Vec<_> = old
        .toc
        .iter()
        .map(|t| (t.label.as_str(), t.unit_index))
        .collect();
    assert_eq!(toc, [("Start", 0)]);
    let record = record("old.epub", &epub2());
    assert_eq!(
        places(&record),
        [(
            "book_series".into(),
            "Old Series".into(),
            "volume".into(),
            "2".into()
        )]
    );
    assert_eq!(record.people[0].role, "author");
}

#[test]
fn a_cbz_is_a_comic_in_its_series_and_volume_with_double_pages_flagged() {
    let probed = Books.probe(&mut MockStream::new(cbz("No"))).unwrap();
    let shape = probed.shape.expect("a shape");
    assert_eq!(
        sequence(&shape),
        ("page", Some(10), "fixed", "ltr", "pairs_after_cover")
    );
    let units: Vec<_> = shape
        .sequence
        .as_ref()
        .unwrap()
        .units
        .iter()
        .map(|u| (u.index, u.double, u.cover))
        .collect();
    assert_eq!(units, [(0, false, true), (3, true, false)]);
    let toc: Vec<_> = shape
        .toc
        .iter()
        .map(|t| (t.label.as_str(), t.unit_index))
        .collect();
    assert_eq!(toc, [("Chapter start", 2)]);

    let record = record("Saga 006.cbz", &cbz("No"));
    assert_eq!(
        places(&record),
        [
            (
                "comic_series".into(),
                "Saga".into(),
                "volume".into(),
                "1".into()
            ),
            (
                "comic_volume".into(),
                "Saga/1".into(),
                "issue".into(),
                "6".into()
            ),
            (
                "story_arc".into(),
                "The Beginning".into(),
                "arc".into(),
                "2".into()
            ),
        ]
    );
    let genres = record
        .fields
        .get("genre")
        .and_then(|v| Vec::<String>::from_value(v).ok());
    assert_eq!(
        genres,
        Some(vec!["Science Fiction".to_string(), "Fantasy".to_string()])
    );
    let published = &record.times[0];
    assert_eq!(
        (published.precision.as_str(), published.start.seconds()),
        ("month", 15_675 * 86_400)
    );
}

#[test]
fn pages_are_in_reading_order() {
    let names = [
        "b/p10.jpg",
        "b/P2.png",
        "b/p1.jpg",
        "b/.hidden.jpg",
        "__MACOSX/b/._p1.jpg",
        "b/notes.txt",
        "b/p02.jpg",
    ];
    let order = reading_order(names.map(String::from));
    assert_eq!(order, ["b/p1.jpg", "b/P2.png", "b/p02.jpg", "b/p10.jpg"]);
    let source = MemorySource::with_files([("x.cbz", cbz("No").as_slice())]);
    let found = BookInfo
        .find(ItemRef::for_key("x.cbz"), &mut source.access(false))
        .unwrap();
    assert_eq!(
        (found[0].title.as_str(), found[0].year),
        ("Chapter Six", Some(2012))
    );
    let probed = Books.probe(&mut MockStream::new(cbz("No"))).unwrap();
    assert_eq!(
        probed.shape.and_then(|s| s.sequence).and_then(|s| s.count),
        Some(10),
        "debris is not a page"
    );
}

#[test]
fn manga_read_right_to_left_is_in_chapters() {
    let shape = Books
        .probe(&mut MockStream::new(cbz("YesAndRightToLeft")))
        .unwrap()
        .shape
        .expect("a shape");
    assert_eq!(sequence(&shape).3, "rtl");
    let record = record("m.cbz", &cbz("YesAndRightToLeft"));
    assert_eq!(places(&record)[1].2, "chapter");
    assert_eq!(
        record
            .fields
            .get("manga")
            .and_then(|v| bool::from_value(v).ok()),
        Some(true)
    );
}

#[test]
fn what_is_not_a_book_or_too_big_is_said_so() {
    let status = |bytes: Vec<u8>| Books.probe(&mut MockStream::new(bytes)).unwrap_err().status;
    assert_eq!(
        status(b"plain text".to_vec()),
        Status::GUATIAO_ERR_BAD_VALUE
    );
    let huge = format!(
        "<ComicInfo><Title>{}</Title></ComicInfo>",
        " ".repeat(5 * 1024 * 1024)
    );
    assert_eq!(
        status(zip(&[("ComicInfo.xml", &huge), ("p1.jpg", "x")])),
        Status::GUATIAO_ERR_REFUSED
    );
    let pdf = Books
        .probe(&mut MockStream::new(b"%PDF-1.7\n".to_vec()))
        .unwrap();
    assert_eq!(
        sequence(&pdf.shape.expect("a shape")),
        ("page", None, "fixed", "ltr", "none")
    );
}

#[test]
fn a_rar_comic_is_probed_without_its_name() {
    // The probe's stream carries no name, so a RAR is told by its marker block alone: RAR 1.5 to 4
    // (`Rar!\x1a\x07\x00`, then the main header's CRC, type 0x73, flags and size) and RAR 5.
    let rar4 = b"Rar!\x1a\x07\x00\xcf\x90\x73\x00\x00\x0d\x00\x00\x00\x00\x00\x00\x00".to_vec();
    let rar5 = b"Rar!\x1a\x07\x01\x00\x33\x92\xb5\xe5\x0a\x01\x05\x06\x00\x05\x01\x01\x80\x80\x00"
        .to_vec();
    for bytes in [rar4, rar5] {
        let probed = Books.probe(&mut MockStream::new(bytes)).expect("a CBR");
        assert_eq!(
            file_row(&probed),
            BookFile {
                format: "application/vnd.comicbook-rar".to_string(),
                ..BookFile::default()
            }
        );
        assert_eq!(
            sequence(&probed.shape.expect("a shape")),
            ("page", None, "fixed", "ltr", "pairs_after_cover")
        );
    }
}

/// An EPUB of `sections` documents whose table of contents opens each `(label, href)`.
fn epub_with_contents(sections: usize, contents: &[(&str, &str)]) -> Vec<u8> {
    let manifest: String = (0..sections)
        .map(|i| {
            format!(r#"<item id="s{i}" href="s{i}.xhtml" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    let spine: String = (0..sections)
        .map(|i| format!(r#"<itemref idref="s{i}"/>"#))
        .collect();
    let opf = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Chapters</dc:title></metadata>
  <manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>{manifest}</manifest>
  <spine>{spine}</spine></package>"#
    );
    let links: String = contents
        .iter()
        .map(|(label, href)| format!(r#"<li><a href="{href}">{label}</a></li>"#))
        .collect();
    let nav = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
<nav epub:type="toc"><ol>{links}</ol></nav></body></html>"#
    );
    let bodies: Vec<(String, String)> = (0..sections)
        .map(|i| {
            (
                format!("OEBPS/s{i}.xhtml"),
                format!("<html><body><p>{i}</p></body></html>"),
            )
        })
        .collect();
    let mut entries: Vec<(&str, &str)> = vec![
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("OEBPS/content.opf", &opf),
        ("OEBPS/nav.xhtml", &nav),
    ];
    entries.extend(bodies.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    zip(&entries)
}

/// The chapters a probe puts on the shape (title, units); a probe reports no parts for them.
fn chapter_parts(bytes: &[u8]) -> Vec<(String, String)> {
    let probed = Books
        .probe(&mut MockStream::new(bytes.to_vec()))
        .expect("a probe");
    assert!(probed.parts.is_empty(), "a chapter is not an entry");
    probed
        .shape
        .expect("a shape")
        .chapters()
        .into_iter()
        .map(|c| (c.title, c.selector.value))
        .collect()
}

#[test]
fn an_epub_s_contents_are_its_table_of_contents_covering_its_spine() {
    let three = epub_with_contents(
        3,
        &[
            ("One", "s0.xhtml"),
            ("Two", "s1.xhtml"),
            ("Three", "s2.xhtml"),
        ],
    );
    let chapter = |title: &str, units: &str| (title.to_string(), units.to_string());
    assert_eq!(
        chapter_parts(&three),
        [
            chapter("One", "0-0"),
            chapter("Two", "1-1"),
            chapter("Three", "2-2")
        ]
    );
    // A chapter runs to the next one; a heading inside a chapter's document is that chapter's.
    let five = epub_with_contents(
        5,
        &[
            ("Opening", "s0.xhtml"),
            ("Middle", "s1.xhtml"),
            ("End", "s3.xhtml"),
            ("End, part two", "s3.xhtml#two"),
        ],
    );
    assert_eq!(
        chapter_parts(&five),
        [
            chapter("Opening", "0-0"),
            chapter("Middle", "1-2"),
            chapter("End", "3-4"),
            chapter("End, part two", "3-4")
        ]
    );
}

#[test]
fn a_book_is_cut_into_units_only() {
    use areyto_api::facets::Selector;
    let check = |kind: &str, s: Selector| Books.check_selector(kind.to_string(), s);
    assert_eq!(
        check(kind::BOOK, Selector::units(1, 2)).ok(),
        Some(Selector::units(1, 2))
    );
    assert_eq!(
        check(kind::COMIC, Selector::units(0, 0)).ok(),
        Some(Selector::units(0, 0))
    );
    for (kind, selector) in [
        (kind::BOOK, Selector::time(0, None)),
        ("chapter", Selector::units(0, 1)),
        (kind::BOOK_SERIES, Selector::units(0, 1)),
    ] {
        let refused = check(kind, selector).expect_err("refused");
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE);
    }
}

/// The probe's one row of the file table.
fn file_row(probed: &Probed) -> BookFile {
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, FILE_RECORD);
    let rows = probed.own[0].read::<BookFile>().expect("a file row");
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn the_content_type_declares_the_file_table() {
    let info = Books.describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [FILE_RECORD]);
    let decl = &info.records[0];
    assert!(decl.key.is_empty(), "one row a file");
    assert_eq!(decl.version, 1);
    let schema = decl.schema.to_string();
    for facet in info
        .facets
        .iter()
        .map(|f| f.id.as_str())
        .chain(["series", "language", "genre"])
    {
        assert!(
            schema.contains(&format!("\"{facet}\"")),
            "{facet} in {schema}"
        );
    }
}

#[test]
fn a_comic_s_row_holds_its_people_and_lists_and_a_pdf_s_its_format() {
    let file = file_row(
        &Books
            .probe(&mut MockStream::new(cbz("YesAndRightToLeft")))
            .unwrap(),
    );
    assert_eq!(
        file,
        BookFile {
            format: "application/vnd.comicbook+zip".to_string(),
            series: Some("Saga".to_string()),
            publisher: Some("Image".to_string()),
            writer: vec!["Brian K. Vaughan".to_string()],
            penciller: vec!["Fiona Staples".to_string()],
            genre: vec!["Science Fiction".to_string(), "Fantasy".to_string()],
            story_arc: Some("The Beginning".to_string()),
            manga: Some(true),
            ..BookFile::default()
        }
    );
    let pdf = file_row(
        &Books
            .probe(&mut MockStream::new(b"%PDF-1.7\n".to_vec()))
            .unwrap(),
    );
    assert_eq!(
        pdf,
        BookFile {
            format: "application/pdf".to_string(),
            ..BookFile::default()
        }
    );
}

#[test]
fn a_scanned_comic_s_row_reads_back_from_its_table_each_value_kept_once() {
    let bytes = cbz("No");
    let source = MemorySource::with_files([("Saga 006.cbz", bytes.as_slice())]);
    let mut providers = Providers::default();
    providers
        .add_source("disk", Arc::new(source))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Books), 0)
        .expect("the type");
    let mut store = DbStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    areyto_core::scan::scan(&mut store, &providers, &Library::new("books", &["disk"]))
        .expect("a scan");
    let item = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("Saga 006.cbz"))
        .expect("the comic");
    let table = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .find(|t| t.name == "areyto:type:books/file")
        .expect("the file table");
    assert_eq!((table.layer.as_str(), table.key.len()), ("type:books", 0));
    let record = store
        .record(&item, "type:books")
        .expect("a read")
        .expect("the type's record");
    assert!(
        record.fields.is_empty(),
        "nothing of the probe's is a field of the layer"
    );
    let rows = record
        .own
        .iter()
        .find(|o| o.record == FILE_RECORD)
        .expect("the file rows")
        .read::<BookFile>()
        .expect("file rows");
    assert_eq!(
        rows,
        [file_row(
            &Books.probe(&mut MockStream::new(bytes.clone())).unwrap()
        )]
    );
    let mut values: Vec<(String, String)> = store
        .values(&item)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "type:books")
        .map(|v| (v.facet, v.value.to_string().replace('"', "")))
        .collect();
    values.sort();
    assert_eq!(
        values,
        [
            ("genre", "Fantasy"),
            ("genre", "Science Fiction"),
            ("penciller", "Fiona Staples"),
            ("publisher", "Image"),
            ("series", "Saga"),
            ("story_arc", "The Beginning"),
            ("writer", "Brian K. Vaughan"),
        ]
        .map(|(f, v)| (f.to_string(), v.to_string())),
        "each facet value once; the format a column, the page count the shape's"
    );
}

/// A picture of `width` by `height` pixels in `format`, each pixel's red its column.
fn picture(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(width, height, |x, _| image::Rgb([x as u8, 0, 0]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(pixels)
        .write_to(&mut out, format)
        .expect("a picture");
    out.into_inner()
}

/// A ZIP of `(name, bytes)` entries; the first is stored, as an EPUB's `mimetype` must be.
fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (i, (name, bytes)) in entries.iter().enumerate() {
        let method = if i == 0 {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        w.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .expect("an entry");
        w.write_all(bytes).expect("its bytes");
    }
    w.finish().expect("an archive").into_inner()
}

/// A PNG of `width` by `height`, one colour.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([200, 40, 40]),
    ))
    .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
    .expect("a picture");
    out
}

/// An EPUB whose package names its cover by `cover`: an item's `properties`, or a `meta` naming the item.
fn epub_with_cover(by_meta: bool, picture: &[u8]) -> Vec<u8> {
    let (meta, properties) = if by_meta {
        (r#"<meta name="cover" content="art"/>"#, "")
    } else {
        ("", r#" properties="cover-image""#)
    };
    let opf = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Covered</dc:title>{meta}</metadata>
  <manifest><item id="art" href="images/front.png" media-type="image/png"{properties}/>
    <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="a"/></spine></package>"#
    );
    zip_bytes(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/a.xhtml", b"<html/>"),
        ("OEBPS/images/front.png", picture),
    ])
}

/// The thumbnail's size, decoded.
fn thumbnail_size(bytes: &[u8], edge: u32) -> (u32, u32) {
    let image = Books
        .thumbnail(&mut MockStream::new(bytes.to_vec()), edge)
        .expect("a thumbnail");
    let back = image::load_from_memory(image.bytes.as_ref()).expect("decoded");
    (back.width(), back.height())
}

#[test]
fn an_epub_s_thumbnail_is_its_cover_picture() {
    assert!(Books.describe().unwrap().thumbnails);
    let picture = png(300, 450);
    assert_eq!(
        thumbnail_size(&epub_with_cover(false, &picture), 150),
        (100, 150)
    );
    assert_eq!(
        thumbnail_size(&epub_with_cover(true, &picture), 600),
        (300, 450)
    );
    let none = Books
        .thumbnail(&mut MockStream::new(epub("en")), 150)
        .expect_err("no cover");
    assert_eq!(none.status, Status::GUATIAO_ERR_NOT_FOUND);
}

#[test]
fn a_cbz_s_thumbnail_is_its_first_page() {
    let (first, second, tenth) = (png(80, 120), png(120, 80), png(50, 50));
    let cbz = zip_bytes(&[
        ("ComicInfo.xml", comic_info("No").as_bytes()),
        ("Issue/p10.png", &tenth),
        ("Issue/p2.png", &second),
        ("Issue/p1.png", &first),
    ]);
    assert_eq!(thumbnail_size(&cbz, 60), (40, 60));
    let empty = zip_bytes(&[("ComicInfo.xml", comic_info("No").as_bytes())]);
    let none = Books
        .thumbnail(&mut MockStream::new(empty), 60)
        .expect_err("no pages");
    assert_eq!(none.status, Status::GUATIAO_ERR_NOT_FOUND);
}

#[test]
fn a_pdf_and_a_rar_have_no_thumbnail() {
    for bytes in [&b"%PDF-1.7 ..."[..], b"Rar!\x1a\x07\x01\x00"] {
        let refused = Books
            .thumbnail(&mut MockStream::new(bytes.to_vec()), 60)
            .expect_err("not drawn");
        assert_eq!(refused.status, Status::GUATIAO_ERR_UNSUPPORTED);
    }
}

/// Three pages stored out of order, each as wide as its number times ten: `p10` a BMP, the others PNGs.
fn picture_comic() -> Vec<u8> {
    let p2 = picture(20, 40, image::ImageFormat::Png);
    let p10 = picture(100, 40, image::ImageFormat::Bmp);
    let p1 = picture(10, 40, image::ImageFormat::Png);
    zip_bytes(&[("p2.png", &p2), ("p10.bmp", &p10), ("p1.png", &p1)])
}

fn ask(index: u32, edge: Option<u32>, takes: &[&str]) -> UnitAsk {
    UnitAsk {
        index,
        edge,
        takes: takes.iter().map(|t| t.to_string()).collect(),
        ..UnitAsk::default()
    }
}

fn size_of(bytes: &[u8]) -> (u32, u32) {
    let picture = image::load_from_memory(bytes).expect("a picture");
    (picture.width(), picture.height())
}

#[test]
fn a_comic_s_unit_is_its_page_in_reading_order_as_it_is_or_fitted() {
    let bytes = picture_comic();
    let drawn = ["image/jpeg", "image/png", "image/webp"];
    let unit = |n: u32, edge: Option<u32>, takes: &[&str]| {
        Books.unit(
            kind::COMIC.to_string(),
            &mut MockStream::new(bytes.clone()),
            ask(n, edge, takes),
        )
    };
    let first = unit(0, None, &drawn).expect("page 0");
    assert_eq!(first.format, "image/png");
    assert_eq!(
        first.bytes.as_ref(),
        &picture(10, 40, image::ImageFormat::Png)[..],
        "a page the browser draws is answered as it is"
    );
    assert_eq!((first.width, first.height), (Some(10), Some(40)));
    let second = unit(1, None, &drawn).expect("page 1");
    assert_eq!(size_of(second.bytes.as_ref()), (20, 40), "p2 comes second");
    // A BMP is not drawn by every browser: written in the first format asked that is written.
    let third = unit(2, None, &["image/webp", "image/png"]).expect("page 2");
    assert_eq!(third.format, "image/webp");
    assert_eq!(size_of(third.bytes.as_ref()), (100, 40), "p10 comes last");
    let fitted = unit(2, Some(50), &drawn).expect("page 2 fitted");
    assert_eq!(fitted.format, "image/jpeg");
    assert_eq!(size_of(fitted.bytes.as_ref()), (50, 20));
    assert_eq!((fitted.width, fitted.height), (Some(50), Some(20)));
    let small = unit(0, Some(4000), &["image/png"]).expect("never made larger");
    assert_eq!(size_of(small.bytes.as_ref()), (10, 40));
    let past = unit(3, None, &drawn).expect_err("three pages");
    assert_eq!(past.status, Status::GUATIAO_ERR_NOT_FOUND, "{past}");
    let none = unit(0, Some(10), &["image/avif"]).expect_err("nothing it writes");
    assert_eq!(none.status, Status::GUATIAO_ERR_REFUSED, "{none}");
}

/// An EPUB whose section links a style and a picture, and whose manifest also lists a script.
fn linked_epub() -> Vec<u8> {
    let opf = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Linked</dc:title></metadata>
  <manifest>
    <item id="s1" href="Text/one.xhtml" media-type="application/xhtml+xml"/>
    <item id="s2" href="Text/two%20b.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="Styles/book.css" media-type="text/css"/>
    <item id="js" href="Scripts/run.js" media-type="application/javascript"/>
  </manifest>
  <spine><itemref idref="s2"/><itemref idref="s1"/></spine>
</package>"#;
    zip(&[
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("OEBPS/content.opf", opf),
        (
            "OEBPS/Text/one.xhtml",
            r#"<html><head><link rel="stylesheet" href="../Styles/book.css"/><script src="../Scripts/run.js"></script></head><body>One</body></html>"#,
        ),
        ("OEBPS/Text/two b.xhtml", "<html><body>Two</body></html>"),
        ("OEBPS/Styles/book.css", "body { margin: 1em }"),
        ("OEBPS/Scripts/run.js", "alert(1)"),
        ("OEBPS/secret.txt", "not listed"),
    ])
}

#[test]
fn an_epub_s_units_are_its_sections_and_members_its_manifest_s_alone() {
    let bytes = linked_epub();
    let unit = |ask: UnitAsk| {
        Books.unit(
            kind::BOOK.to_string(),
            &mut MockStream::new(bytes.clone()),
            ask,
        )
    };
    let member = |path: &str| {
        unit(UnitAsk {
            path: Some(path.to_string()),
            ..UnitAsk::default()
        })
    };
    let first = unit(ask(0, None, &[])).expect("section 0");
    assert_eq!(first.path.as_deref(), Some("OEBPS/Text/two b.xhtml"));
    assert_eq!(first.format, "application/xhtml+xml");
    assert_eq!(first.bytes.as_ref(), b"<html><body>Two</body></html>");
    let second = unit(ask(1, None, &[])).expect("section 1");
    assert_eq!(second.path.as_deref(), Some("OEBPS/Text/one.xhtml"));
    let style = member("OEBPS/Styles/book.css").expect("a listed style");
    assert_eq!(style.format, "text/css");
    assert_eq!(style.bytes.as_ref(), b"body { margin: 1em }");
    let script = member("OEBPS/Scripts/run.js").expect_err("a script");
    assert_eq!(script.status, Status::GUATIAO_ERR_REFUSED, "{script}");
    for (path, status) in [
        ("OEBPS/secret.txt", Status::GUATIAO_ERR_NOT_FOUND),
        ("META-INF/container.xml", Status::GUATIAO_ERR_NOT_FOUND),
        (
            "OEBPS/Text/../Styles/book.css",
            Status::GUATIAO_ERR_BAD_VALUE,
        ),
        ("/OEBPS/Styles/book.css", Status::GUATIAO_ERR_BAD_VALUE),
        ("OEBPS\\Styles\\book.css", Status::GUATIAO_ERR_BAD_VALUE),
        ("OEBPS//Styles/book.css", Status::GUATIAO_ERR_BAD_VALUE),
    ] {
        let refused = member(path).expect_err(path);
        assert_eq!(refused.status, status, "{path}: {refused}");
    }
    let long = format!("OEBPS/{}", "a".repeat(2000));
    assert_eq!(
        member(&long).expect_err("too long").status,
        Status::GUATIAO_ERR_BAD_VALUE
    );
    let past = unit(ask(2, None, &[])).expect_err("two sections");
    assert_eq!(past.status, Status::GUATIAO_ERR_NOT_FOUND);
}

#[test]
fn a_pdf_s_or_a_rar_s_units_are_unsupported_saying_so() {
    for (bytes, says) in [
        (b"%PDF-1.7\n".to_vec(), "PDF"),
        (b"Rar!\x1a\x07\x01\x00".to_vec(), "RAR"),
    ] {
        let refused = Books
            .unit(
                kind::BOOK.to_string(),
                &mut MockStream::new(bytes),
                ask(0, None, &[]),
            )
            .expect_err("not drawn");
        assert_eq!(refused.status, Status::GUATIAO_ERR_UNSUPPORTED);
        assert!(refused.to_string().contains(says), "{refused}");
    }
}
