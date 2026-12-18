//! A comic archive: its pages in reading order and what its `ComicInfo.xml` says.

use std::io::{Read, Seek};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;

use crate::archive::{Archive, natural};
use crate::xml;

/// Extensions of the pages a comic archive holds.
pub const PAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "jxl", "bmp"];

/// One page that is not ordinary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageInfo {
    pub index: u32,
    pub double: bool,
    pub cover: bool,
    pub bookmark: Option<String>,
}

/// What a comic says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comic {
    /// Page images in reading order.
    pub pages: Vec<String>,
    pub title: Option<String>,
    pub series: Option<String>,
    pub volume: Option<String>,
    pub number: Option<String>,
    pub count: Option<u32>,
    pub summary: Option<String>,
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    /// People by role: `writer`, `penciller`, `inker`, `colourist`, `letterer`, `cover_artist`, `editor`.
    pub people: Vec<(String, String)>,
    pub publisher: Option<String>,
    pub imprint: Option<String>,
    pub genres: Vec<String>,
    pub characters: Vec<String>,
    pub teams: Vec<String>,
    pub locations: Vec<String>,
    pub story_arc: Option<(String, Option<String>)>,
    pub age_rating: Option<String>,
    pub language: Option<String>,
    /// `Manga` is `Yes` or `YesAndRightToLeft`.
    pub manga: bool,
    /// Read right to left: `Manga` is `YesAndRightToLeft`.
    pub rtl: bool,
    pub flagged: Vec<PageInfo>,
}

fn list(text: Option<String>) -> Vec<String> {
    text.map(|t| {
        t.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    })
    .unwrap_or_default()
}

/// The ComicInfo roles and the role names areyto gives them.
const ROLES: &[(&str, &str)] = &[
    ("Writer", "writer"),
    ("Penciller", "penciller"),
    ("Inker", "inker"),
    ("Colorist", "colourist"),
    ("Letterer", "letterer"),
    ("CoverArtist", "cover_artist"),
    ("Editor", "editor"),
];

/// Fills `comic` from a `ComicInfo.xml` document.
pub fn info(comic: &mut Comic, text: &str) -> Result<(), ProviderError> {
    let root = xml::parse(text)
        .map_err(|e| error::bad_value(&format!("ComicInfo.xml is not well-formed: {e}")))?;
    if root.name != "ComicInfo" {
        return Err(error::bad_value("ComicInfo.xml has another root element"));
    }
    let v = |name: &str| root.child_value(name);
    comic.title = v("Title");
    comic.series = v("Series");
    comic.volume = v("Volume").filter(|v| v != "-1");
    comic.number = v("Number");
    comic.count = v("Count").and_then(|c| c.parse().ok()).filter(|c| *c > 0);
    comic.summary = v("Summary");
    comic.year = v("Year").and_then(|y| y.parse().ok()).filter(|y| *y > 0);
    comic.month = v("Month")
        .and_then(|m| m.parse().ok())
        .filter(|m| (1..=12).contains(m));
    comic.day = v("Day")
        .and_then(|d| d.parse().ok())
        .filter(|d| (1..=31).contains(d));
    for (element, role) in ROLES {
        for name in list(v(element)) {
            comic.people.push((name, (*role).to_string()));
        }
    }
    comic.publisher = v("Publisher");
    comic.imprint = v("Imprint");
    comic.genres = list(v("Genre"));
    comic.characters = list(v("Characters"));
    comic.teams = list(v("Teams"));
    comic.locations = list(v("Locations"));
    comic.story_arc = v("StoryArc").map(|arc| (arc, v("StoryArcNumber")));
    comic.age_rating = v("AgeRating").filter(|a| a != "Unknown");
    comic.language = v("LanguageISO");
    let manga = v("Manga").unwrap_or_default();
    comic.manga = manga == "Yes" || manga == "YesAndRightToLeft";
    comic.rtl = manga == "YesAndRightToLeft";
    if let Some(pages) = root.child("Pages") {
        for page in pages.all("Page") {
            let Some(index) = page.attr("Image").and_then(|i| i.parse().ok()) else {
                continue;
            };
            let flag = |name: &str| {
                page.attr(name)
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            };
            let kind = page.attr("Type").unwrap_or("");
            let info = PageInfo {
                index,
                double: flag("DoublePage"),
                cover: kind == "FrontCover" || kind == "BackCover",
                bookmark: page
                    .attr("Bookmark")
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .map(String::from),
            };
            if info.double || info.cover || info.bookmark.is_some() {
                comic.flagged.push(info);
            }
        }
    }
    Ok(())
}

fn is_page(name: &str) -> bool {
    let last = name.rsplit('/').next().unwrap_or(name);
    !name.starts_with("__MACOSX/")
        && !last.starts_with('.')
        && last
            .rsplit_once('.')
            .is_some_and(|(_, ext)| PAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The pages among an archive's names, in reading order: images only, without hidden files or a
/// `__MACOSX` folder, numbers compared by value (`p2` before `p10`), case ignored.
pub fn reading_order(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut pages: Vec<String> = names.into_iter().filter(|n| is_page(n)).collect();
    pages.sort_by(|a, b| natural(a, b));
    pages
}

/// Reads a comic archive: its pages, and its `ComicInfo.xml` when it has one at the top.
pub fn read<R: Read + Seek>(archive: &mut Archive<R>) -> Result<Comic, ProviderError> {
    let mut comic = Comic {
        pages: reading_order(archive.names()),
        ..Comic::default()
    };
    if let Some(name) = archive.find("ComicInfo.xml") {
        info(&mut comic, &archive.text(&name)?)?;
    }
    Ok(comic)
}

/// The page flags of `comic` that fall within its pages.
pub fn flags(comic: &Comic) -> impl Iterator<Item = &PageInfo> {
    let pages = comic.pages.len();
    comic
        .flagged
        .iter()
        .filter(move |f| (f.index as usize) < pages || pages == 0)
}
