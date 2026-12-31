//! Games as areyto items: cartridge images, zipped images and disc images, filed by platform.
//!
//! [`Games`] is the content type. A game's platform comes from its extension when only one platform uses it
//! (`.gbc`, `.n64`), from the entry inside a ZIP archive, or from the folder a collection files it under (`psx/`,
//! `Game Boy Color/`) for disc images and other archives. The name says the rest in the GoodTools and No-Intro
//! styles: title, regions, languages, revision, disc and dump flags. Each game's kind is its platform, it sits in
//! that platform's container, and the platform's maker, console generation and launch year are facets, so a catalog groups games by era. The probe
//! reads a cartridge's own header (inside a ZIP archive too) for its internal title and product code.

#![forbid(unsafe_code)]

mod header;
mod names;
mod platforms;

use std::io::Read;

use areyto_api::facets::{FacetDef, id};
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, List, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, FacetTerms, ItemKindInfo, Probe, Probed, Recognition,
};
use areyto_api::kinds::vocabulary::Term;
use areyto_api::models::{GroupKey, IconRef, OwnRows, RecordDecl};
use areyto_api::shape::{self, Shape};
use areyto_api::{ByteStream, ContentType, error, names as vocab};
use areyto_kit::{Reader, file_name, from_io};
use zip::ZipArchive;

pub use header::{HEAD, Header, read as read_header};
pub use names::{Name, parse};
pub use platforms::{
    ARCHIVE_EXTENSIONS, MAKERS, PLATFORMS, Platform, SHARED_EXTENSIONS, by_extension, by_folder, by_id,
    by_path,
};

/// The content type's id.
pub const ID: &str = "games";

/// The item kind that is not a platform's id. A game (an image, an archive holding one, or a disc image with its
/// tracks) is of the kind its [`Platform::id`] names.
pub mod kind {
    /// A platform, the container its games sit in.
    pub const PLATFORM: &str = "platform";
}

/// The symbol of games and their platforms.
const SYMBOL: &str = "controller";

/// The facets games fill.
pub mod facet {
    /// The platform, `<maker>/<platform>`: `nintendo/gbc`, `sony/ps1`.
    pub const PLATFORM: &str = "platform";
    /// The platform's console generation.
    pub const GENERATION: &str = "generation";
    /// The year the platform was first sold.
    pub const LAUNCHED: &str = "launched";
    /// The regions it was released for.
    pub const REGION: &str = "region";
    /// Dump and release flags: `verified`, `bad`, `hack`, `translation`, `beta`.
    pub const FLAGS: &str = "flags";
    /// Its number in a release list.
    pub const RELEASE: &str = "release";
    /// The revision or version.
    pub const REVISION: &str = "revision";
    /// The disc number, for a game on several discs.
    pub const DISC: &str = "disc";
    /// The title in the cartridge's header.
    pub const INTERNAL_TITLE: &str = "internal_title";
    /// The product code in the cartridge's header.
    pub const CODE: &str = "code";
}

/// The name of the content type's own table, one [`GameFile`] row per probed image.
pub const FILE_RECORD: &str = "file";

/// A probed image's row in the content type's table: the archive entry it was read from, and what its
/// cartridge header says. The platform, internal title and product code are facet values of the item, each
/// kept once.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct GameFile {
    /// The archive the image is in: `zip`; none for a bare image.
    pub archive: Option<String>,
    /// The archive entry read as the game.
    pub entry: Option<String>,
    /// The entry's size, in bytes.
    pub size: Option<u64>,
    /// The header's format: `ines`, `gb`, `gba`, `nds`, `n64`, `sms`, `md`.
    pub format: Option<String>,
    /// The maker's code in the header.
    pub maker: Option<String>,
    /// The iNES mapper number.
    pub mapper: Option<u16>,
    /// The header's platform, `<maker>/<platform>`: the `platform` facet.
    #[schema(annotate("x-facet", "platform"))]
    pub platform: Option<String>,
    /// The title in the header: the `internal_title` facet.
    #[schema(annotate("x-facet", "internal_title"))]
    pub internal_title: Option<String>,
    /// The product code in the header: the `code` facet.
    #[schema(annotate("x-facet", "code"))]
    pub code: Option<String>,
}

impl GameFile {
    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<GameFile>(FILE_RECORD)
            .map_err(|e| error::bad_value(&format!("the file table: {e:?}")))?;
        Ok(decl.title("Game file"))
    }
}

/// Stems that name a whole collection rather than one game.
const COLLECTIONS: &[&str] = &["romset", "rom set", "complete set", "full set"];

/// The largest archive entry a probe opens a header in.
const MAX_ENTRY: u64 = 1 << 30;

fn split(name: &str) -> (&str, String) {
    let file = file_name(name);
    match file.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext.to_ascii_lowercase()),
        _ => (file, String::new()),
    }
}

/// Where the first local header of the ZIP archive `head` starts, when it is one. An archive written as the
/// one segment of a split set opens with the data descriptor signature as a marker (APPNOTE 8.5.4).
fn zip_start(head: &[u8]) -> Option<usize> {
    if head.starts_with(b"PK\x03\x04") {
        Some(0)
    } else if head.starts_with(b"PK\x07\x08PK\x03\x04") {
        Some(4)
    } else {
        None
    }
}

/// The names of the entries a ZIP archive's first bytes hold, from their local headers.
pub fn zip_entries(head: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let Some(mut at) = zip_start(head) else {
        return names;
    };
    while names.len() < 64 {
        let Some(sig) = head.get(at..at + 4) else {
            break;
        };
        if sig != b"PK\x03\x04" {
            break;
        }
        let u16_at = |o: usize| {
            head.get(o..o + 2)
                .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        };
        let u32_at = |o: usize| {
            head.get(o..o + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let (Some(flags), Some(size), Some(name_len), Some(extra)) = (
            u16_at(at + 6),
            u32_at(at + 18),
            u16_at(at + 26),
            u16_at(at + 28),
        ) else {
            break;
        };
        let Some(name) = head.get(at + 30..at + 30 + name_len) else {
            break;
        };
        names.push(String::from_utf8_lossy(name).into_owned());
        // With a data descriptor the size is not in the local header, so the next entry cannot be found.
        if flags & 0x8 != 0 {
            break;
        }
        at += 30 + name_len + extra + size;
    }
    names
}

/// The platform an archive's entries say, by the first entry with a platform's own extension.
fn platform_inside(head: Option<&[u8]>) -> Option<&'static Platform> {
    zip_entries(head?)
        .iter()
        .find_map(|n| by_extension(&split(n).1))
}

/// Siblings that belong to a disc image: a cue sheet's tracks, a CloneCD image's data.
fn disc_parts(stem: &str, ext: &str, siblings: &[String]) -> Vec<String> {
    let wanted: &[&str] = match ext {
        "cue" => &["bin", "img", "wav"],
        "ccd" => &["img", "sub"],
        "mds" => &["mdf"],
        _ => return Vec::new(),
    };
    let stem = stem.to_lowercase();
    siblings
        .iter()
        .filter(|s| {
            let (other, e) = split(s);
            wanted.contains(&e.as_str()) && other.to_lowercase().starts_with(&stem)
        })
        .cloned()
        .collect()
}

/// Whether a `.bin` or `.img` belongs to a cue sheet or CloneCD image beside it.
fn claimed_by_sheet(stem: &str, siblings: &[String]) -> bool {
    let stem = stem.to_lowercase();
    siblings.iter().any(|s| {
        let (other, e) = split(s);
        matches!(e.as_str(), "cue" | "ccd" | "mds") && stem.starts_with(&other.to_lowercase())
    })
}

/// Later discs of a game on several, for its first disc to claim.
fn later_discs(stem: &str, ext: &str, name: &Name, siblings: &[String]) -> Vec<String> {
    if name.disc != Some(1) {
        return Vec::new();
    }
    siblings
        .iter()
        .filter(|s| {
            let (other, e) = split(s);
            let them = parse(other);
            e == ext
                && them.title == name.title
                && them.disc.is_some_and(|d| d > 1)
                && other != stem
        })
        .cloned()
        .collect()
}

fn terms(values: &[String]) -> List {
    let mut list = List::new();
    for v in values {
        list.push(Value::from(v.as_str()));
    }
    list
}

fn hints(name: &Name, stem: &str, platform: &Platform) -> Map {
    let mut hints = Map::new();
    let title = if name.title.is_empty() {
        stem
    } else {
        name.title.as_str()
    };
    hints.set(id::TITLE, title);
    hints.set(facet::PLATFORM, platform.term().as_str());
    hints.set(facet::GENERATION, i64::from(platform.generation));
    hints.set(facet::LAUNCHED, i64::from(platform.year));
    if !name.regions.is_empty() {
        hints.set(facet::REGION, terms(&name.regions));
    }
    if !name.languages.is_empty() {
        hints.set(id::LANGUAGE, terms(&name.languages));
    }
    if !name.flags.is_empty() {
        hints.set(facet::FLAGS, terms(&name.flags));
    }
    if let Some(release) = name.release {
        hints.set(facet::RELEASE, i64::from(release));
    }
    if let Some(revision) = &name.revision {
        hints.set(facet::REVISION, revision.as_str());
    }
    if let Some(disc) = name.disc {
        hints.set(facet::DISC, i64::from(disc));
    }
    hints
}

/// The names of the `platform` facet's terms: each maker, and each platform under its maker.
fn platform_terms() -> FacetTerms {
    let makers = MAKERS.iter().map(|(id, name)| Term {
        id: id.to_string(),
        label: name.to_string(),
        ..Term::default()
    });
    let platforms = PLATFORMS.iter().map(|p| Term {
        id: p.term(),
        label: p.title.to_string(),
        parent: Some(p.maker.to_string()),
        ..Term::default()
    });
    FacetTerms {
        facet: facet::PLATFORM.to_string(),
        terms: makers.chain(platforms).collect(),
    }
}

fn facet_defs() -> Vec<FacetDef> {
    use vocab::use_for::{FILTER, GROUP, SORT};
    let def = |id: &str, title: &str, value: &str, multi: bool, uses: &[&str]| FacetDef {
        id: id.to_string(),
        title: title.to_string(),
        value: value.to_string(),
        multi,
        hierarchical: id == facet::PLATFORM,
        applies_to: PLATFORMS.iter().map(|p| p.id.to_string()).collect(),
        use_for: uses.iter().map(|u| u.to_string()).collect(),
        ..FacetDef::default()
    };
    let (term, number, text) = (vocab::value::TERM, vocab::value::NUMBER, vocab::value::TEXT);
    vec![
        def(facet::PLATFORM, "Platform", term, false, &[FILTER, GROUP]),
        def(
            facet::GENERATION,
            "Generation",
            number,
            false,
            &[FILTER, GROUP, SORT],
        ),
        def(
            facet::LAUNCHED,
            "Platform launched",
            number,
            false,
            &[FILTER, GROUP, SORT],
        ),
        def(facet::REGION, "Region", term, true, &[FILTER, GROUP]),
        def(facet::FLAGS, "Flags", term, true, &[FILTER]),
        def(facet::RELEASE, "Release number", number, false, &[SORT]),
        def(facet::REVISION, "Revision", text, false, &[]),
        def(facet::DISC, "Disc", number, false, &[SORT]),
        def(facet::INTERNAL_TITLE, "Internal title", text, false, &[]),
        def(facet::CODE, "Product code", text, false, &[FILTER]),
    ]
}

/// The first [`HEAD`] bytes of the archive entry most likely to be the game: one with a platform's own
/// extension, else the largest.
fn entry_head<R: Read + std::io::Seek>(reader: R) -> Result<(String, u64, Vec<u8>), ProviderError> {
    let mut zip = ZipArchive::new(reader)
        .map_err(|e| error::bad_value(&format!("not a readable ZIP archive: {e}")))?;
    let mut best: Option<(bool, u64, usize)> = None;
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let known = entry
            .name()
            .is_ok_and(|n| by_extension(&split(&n).1).is_some());
        let candidate = (known, entry.size(), i);
        if best.is_none_or(|b| (candidate.0, candidate.1) > (b.0, b.1)) {
            best = Some(candidate);
        }
    }
    let (_, size, index) = best.ok_or_else(|| error::bad_value("an archive with no files"))?;
    if size > MAX_ENTRY {
        return Err(error::refused("an archive entry larger than 1 GiB"));
    }
    let entry = zip
        .by_index(index)
        .map_err(|e| error::bad_value(&format!("an unreadable archive entry: {e}")))?;
    let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
    let mut head = Vec::with_capacity(HEAD);
    entry
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .map_err(|e| from_io(&e))?;
    Ok((name, size, head))
}

/// Games, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_content_games", name = "Games")]
pub struct Games;

impl ContentType for Games {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let kind_info =
            |id: &str, title: &str, card: &str, structure: &str, parent: Option<&str>| {
                ItemKindInfo {
                    id: id.to_string(),
                    title: title.to_string(),
                    icon: Some(IconRef::symbol(SYMBOL)),
                    card: Some(card.to_string()),
                    parent: parent.map(String::from),
                    shape: Shape::new(shape::temporality::STATIC, structure),
                    list_columns: [facet::PLATFORM, facet::REGION, facet::GENERATION]
                        .map(String::from)
                        .to_vec(),
                    ..ItemKindInfo::default()
                }
            };
        let mut hints: Vec<String> = PLATFORMS
            .iter()
            .flat_map(|p| p.extensions.iter())
            .chain(SHARED_EXTENSIONS)
            .chain(ARCHIVE_EXTENSIONS)
            .map(|e| format!("*.{e}"))
            .collect();
        hints.dedup();
        let mut item_kinds: Vec<ItemKindInfo> = PLATFORMS
            .iter()
            .map(|p| {
                kind_info(
                    p.id,
                    p.title,
                    p.card,
                    shape::structure::SINGLE,
                    Some(kind::PLATFORM),
                )
            })
            .collect();
        item_kinds.push(kind_info(
            kind::PLATFORM,
            "Platform",
            vocab::card::SQUARE,
            shape::structure::CONTAINER,
            None,
        ));
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Games".to_string(),
            icon: Some(IconRef::symbol(SYMBOL)),
            item_kinds,
            facets: facet_defs(),
            terms: vec![platform_terms()],
            formats: Vec::new(),
            name_hints: hints,
            records: vec![GameFile::declaration()?],
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            reader_version: Some(5),
            ..ContentTypeInfo::default()
        })
    }

    fn icon(&self, _item: &Map) -> Result<IconRef, ProviderError> {
        Ok(IconRef::symbol(SYMBOL))
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let (stem, ext) = split(&probe.name);
        let path = if probe.key.is_empty() {
            probe.name.as_str()
        } else {
            probe.key.as_str()
        };
        let lower = stem.to_lowercase();
        if ext.is_empty() || COLLECTIONS.iter().any(|c| lower.contains(c)) {
            return Ok(Recognition::not_mine());
        }
        let found = if let Some(p) = by_extension(&ext) {
            Some((p, 80))
        } else if ext == "zip" {
            platform_inside(probe.head.as_ref().map(|h| h.as_ref()))
                .map(|p| (p, 75))
                .or_else(|| by_path(path).map(|p| (p, 60)))
        } else if ARCHIVE_EXTENSIONS.contains(&ext.as_str()) {
            by_path(path).map(|p| (p, 60))
        } else if SHARED_EXTENSIONS.contains(&ext.as_str()) {
            if matches!(ext.as_str(), "bin" | "img") && claimed_by_sheet(stem, &probe.siblings) {
                None
            } else {
                let told = || read_header(probe.head.as_ref()?.as_ref());
                by_path(path)
                    .or_else(|| by_id(told()?.platform))
                    .map(|p| (p, 65))
            }
        } else {
            None
        };
        let Some((platform, confidence)) = found else {
            return Ok(Recognition::not_mine());
        };
        let name = parse(stem);
        // A later disc belongs to the first, which claims it as a part.
        let confidence = if name.disc.is_some_and(|d| d > 1) {
            50
        } else {
            confidence
        };
        let mut parts = disc_parts(stem, &ext, &probe.siblings);
        parts.extend(later_discs(stem, &ext, &name, &probe.siblings));
        Ok(Recognition {
            item_kind: platform.id.to_string(),
            confidence,
            group: Some(GroupKey {
                kind: kind::PLATFORM.to_string(),
                key: platform.id.to_string(),
                title: platform.title.to_string(),
                index: None,
                within: None,
            }),
            parts,
            hints: hints(&name, stem, platform),
            ..Recognition::default()
        })
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let mut reader = Reader::new(stream);
        let mut head = Vec::with_capacity(HEAD);
        (&mut reader)
            .take(HEAD as u64)
            .read_to_end(&mut head)
            .map_err(|e| from_io(&e))?;
        let mut file = GameFile::default();
        let head = if zip_start(&head).is_some() {
            std::io::Seek::rewind(&mut reader).map_err(|e| from_io(&e))?;
            let (entry, size, inner) = entry_head(reader)?;
            file.archive = Some("zip".to_string());
            file.entry = Some(entry);
            file.size = Some(size);
            inner
        } else {
            head
        };
        // Many images carry no header a console checks (most Japanese Game Gear carts, homebrew, BIOS dumps):
        // the probe then says only what the archive did.
        if let Some(found) = read_header(&head) {
            file.format = Some(found.format.to_string());
            file.platform = by_id(found.platform).map(|p| p.term());
            file.internal_title = found.title;
            file.code = found.code;
            file.maker = found.maker;
            file.mapper = found.mapper;
        }
        let own = if file == GameFile::default() {
            Vec::new()
        } else {
            vec![
                OwnRows::of(FILE_RECORD, &[file])
                    .map_err(|e| error::bad_value(&format!("a file row: {e:?}")))?,
            ]
        };
        Ok(Probed {
            own,
            ..Probed::default()
        })
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
