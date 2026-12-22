//! An EPUB: its package document's metadata, its spine as the reading order, and its table of
//! contents from the navigation document (EPUB 3) or the NCX (EPUB 2).

use std::io::{Read, Seek};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;

use crate::archive::{Archive, resolve};
use crate::xml::{self, Node};

/// What an EPUB says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Epub {
    pub title: Option<String>,
    /// People and their roles: `author` unless the package says otherwise.
    pub creators: Vec<(String, String)>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub isbn: Option<String>,
    pub date: Option<String>,
    pub subjects: Vec<String>,
    pub description: Option<String>,
    /// The series and the book's place in it.
    pub series: Option<(String, Option<String>)>,
    /// Sections in reading order, as archive paths.
    pub spine: Vec<String>,
    /// Every member the package document lists, as an archive path and its media type.
    pub manifest: Vec<(String, String)>,
    /// `rtl` when the spine or the language says so.
    pub rtl: bool,
    /// Fixed layout (`rendition:layout` `pre-paginated`).
    pub fixed: bool,
    /// Table of contents: label and the spine index it opens.
    pub toc: Vec<(String, u32)>,
    /// The cover picture, as an archive path: the manifest item marked `cover-image`, else the one the `cover` meta
    /// names; only when the archive holds it.
    pub cover: Option<String>,
}

fn parse(text: &str, what: &str) -> Result<Node, ProviderError> {
    xml::parse(text).map_err(|e| error::bad_value(&format!("{what} is not well-formed: {e}")))
}

/// Languages written right to left, by their primary subtag.
const RTL: &[&str] = &["ar", "he", "fa", "ur", "yi", "ps", "sd", "ug", "dv", "ku"];

fn isbn_of(id: &Node) -> Option<String> {
    let text = id.value()?;
    let scheme = id.attr("scheme").unwrap_or("").to_ascii_lowercase();
    let lower = text.to_ascii_lowercase();
    let digits: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .collect();
    let looks = matches!(digits.len(), 10 | 13);
    (looks
        && (scheme == "isbn"
            || lower.starts_with("urn:isbn:")
            || lower.starts_with("isbn")
            || text.starts_with("97")))
    .then(|| digits.to_ascii_uppercase())
}

/// Reads an EPUB from its archive.
pub fn read<R: Read + Seek>(archive: &mut Archive<R>) -> Result<Epub, ProviderError> {
    let container = archive
        .find("META-INF/container.xml")
        .ok_or_else(|| error::bad_value("an EPUB without META-INF/container.xml"))?;
    let container = parse(&archive.text(&container)?, "container.xml")?;
    let opf_path = container
        .find("rootfile")
        .and_then(|r| r.attr("full-path"))
        .ok_or_else(|| error::bad_value("container.xml names no package document"))?
        .to_string();
    let package = parse(&archive.text(&opf_path)?, "the package document")?;
    let mut epub = Epub::default();

    let metadata = package.child("metadata").cloned().unwrap_or_default();
    epub.title = metadata.child_value("title");
    epub.language = metadata.child_value("language");
    epub.publisher = metadata.child_value("publisher");
    epub.date = metadata.child_value("date");
    epub.description = metadata.child_value("description");
    epub.subjects = metadata.all("subject").filter_map(Node::value).collect();
    epub.isbn = metadata.all("identifier").find_map(isbn_of);
    let metas: Vec<&Node> = metadata.all("meta").collect();
    let refined = |id: Option<&str>, property: &str| -> Option<String> {
        let id = id?;
        metas
            .iter()
            .find(|m| {
                m.attr("refines") == Some(&format!("#{id}")) && m.attr("property") == Some(property)
            })
            .and_then(|m| m.value())
    };
    for creator in metadata.all("creator") {
        let Some(name) = creator.value() else {
            continue;
        };
        let role = creator
            .attr("role")
            .map(String::from)
            .or_else(|| refined(creator.attr("id"), "role"))
            .map_or("author".to_string(), |r| match r.as_str() {
                "aut" => "author".to_string(),
                "ill" => "illustrator".to_string(),
                "trl" => "translator".to_string(),
                "edt" => "editor".to_string(),
                other => other.to_string(),
            });
        epub.creators.push((name, role));
    }
    let named = |name: &str| {
        metas
            .iter()
            .find(|m| m.attr("name") == Some(name))
            .and_then(|m| m.attr("content"))
    };
    epub.series = match metas
        .iter()
        .find(|m| m.attr("property") == Some("belongs-to-collection"))
    {
        Some(collection) => collection
            .value()
            .map(|name| (name, refined(collection.attr("id"), "group-position"))),
        None => named("calibre:series").map(|s| {
            (
                s.to_string(),
                named("calibre:series_index").map(String::from),
            )
        }),
    };
    epub.fixed = metas.iter().any(|m| {
        m.attr("property") == Some("rendition:layout")
            && m.value().as_deref() == Some("pre-paginated")
    });

    let manifest: Vec<&Node> = package
        .child("manifest")
        .map(|m| m.all("item").collect())
        .unwrap_or_default();
    let href_of = |id: &str| -> Option<String> {
        manifest
            .iter()
            .find(|i| i.attr("id") == Some(id))
            .and_then(|i| i.attr("href"))
            .map(|h| resolve(&opf_path, h))
    };
    epub.manifest = manifest
        .iter()
        .filter_map(|i| {
            let path = resolve(&opf_path, i.attr("href")?);
            Some((path, i.attr("media-type").unwrap_or_default().to_string()))
        })
        .collect();
    let spine = package.child("spine").cloned().unwrap_or_default();
    // A section the manifest names but the archive lacks cannot be read.
    let held = archive.names();
    epub.spine = spine
        .all("itemref")
        .filter_map(|r| r.attr("idref"))
        .filter_map(href_of)
        .filter(|path| held.contains(path))
        .collect();
    let primary = epub
        .language
        .as_deref()
        .unwrap_or("")
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    epub.cover = manifest
        .iter()
        .find(|i| {
            i.attr("properties")
                .is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image"))
        })
        .and_then(|i| i.attr("href"))
        .map(|h| resolve(&opf_path, h))
        .or_else(|| named("cover").and_then(href_of))
        .filter(|path| held.contains(path));
    epub.rtl = match spine.attr("page-progression-direction") {
        Some("rtl") => true,
        Some("ltr") => false,
        _ => RTL.contains(&primary.as_str()),
    };

    let index_of = |path: &str| {
        epub.spine
            .iter()
            .position(|s| s == path)
            .and_then(|i| u32::try_from(i).ok())
    };
    let nav = manifest
        .iter()
        .find(|i| {
            i.attr("properties")
                .is_some_and(|p| p.split_whitespace().any(|p| p == "nav"))
        })
        .and_then(|i| i.attr("href"))
        .map(|h| resolve(&opf_path, h));
    let mut toc = Vec::new();
    if let Some(nav_path) = nav {
        let doc = parse(&archive.text(&nav_path)?, "the navigation document")?;
        let toc_nav = doc.walk().into_iter().find(|n| {
            n.name == "nav"
                && n.attr("type")
                    .is_some_and(|t| t.split_whitespace().any(|t| t == "toc"))
        });
        if let Some(toc_nav) = toc_nav {
            for link in toc_nav.walk().into_iter().filter(|n| n.name == "a") {
                let label = link.all_text();
                if let (Some(href), false) = (link.attr("href"), label.is_empty())
                    && let Some(index) = index_of(&resolve(&nav_path, href))
                {
                    toc.push((label, index));
                }
            }
        }
    } else if let Some(ncx_path) = spine.attr("toc").and_then(href_of) {
        let doc = parse(&archive.text(&ncx_path)?, "the NCX")?;
        for point in doc.walk().into_iter().filter(|n| n.name == "navPoint") {
            let label = point
                .child("navLabel")
                .map(Node::all_text)
                .unwrap_or_default();
            let src = point.child("content").and_then(|c| c.attr("src"));
            if let (Some(src), false) = (src, label.is_empty())
                && let Some(index) = index_of(&resolve(&ncx_path, src))
            {
                toc.push((label, index));
            }
        }
    }
    epub.toc = toc;
    Ok(epub)
}
