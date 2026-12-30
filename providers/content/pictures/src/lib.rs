//! Pictures as areyto items: photos, and the files of one shot (RAW and JPEG) as a stack.
//!
//! Three providers share this crate. [`Pictures`] is the content type: it recognises JPEG, PNG,
//! TIFF, camera raws, WebP, HEIF and AVIF, and GIF by their first bytes, groups
//! files of one shot that differ only in extension, and probes a picture's EXIF for when it was
//! taken, its size, and with what camera, lens, focal length, aperture and ISO, kept as a row of
//! its own table ([`Photo`]); its thumbnail is the picture fitted to the edge asked. [`PictureOutput`] gives a
//! picture in a format a browser draws, at the size asked. [`Exif`] is the embedded
//! metadata provider that answers the same EXIF as a record, with the place the picture was taken
//! from its GPS fields, read through the source the core lends.

#![forbid(unsafe_code)]

extern crate alloc;

mod heic;
mod heif;
mod look;
mod output;
mod raw;
pub mod shot;

use areyto_api::facets::FacetDef;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, Unit, UnitAsk,
};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo};
use areyto_api::models::{
    GroupKey, IconRef, Image, ItemRecord, ItemRef, OwnRows, Record, RecordDecl,
};
use areyto_api::place::{Geometry, PlaceValue, Point};
use areyto_api::shape::{self, Shape};
use areyto_api::time::TimeValue;
use areyto_api::{ByteStream, ContentType, Metadata, SourceAccess, error, formats, names};
use areyto_kit::{KeyReader, Reader, picture, thumbnail};

use look::Holds;
pub use output::PictureOutput;
pub use shot::Shot;

/// The content type's id.
pub const ID: &str = "pictures";

/// The embedded metadata provider's id.
pub const EXIF_ID: &str = "exif";

/// The output's id.
pub const OUTPUT_ID: &str = "pictures";

/// The item kinds of pictures.
pub mod kind {
    /// One picture.
    pub const PHOTO: &str = "photo";
    /// The files of one shot: a RAW and its JPEG, or edits beside the original.
    pub const PHOTO_STACK: &str = "photo_stack";
}

/// The facets a picture's EXIF gives.
pub mod facet {
    /// The camera, maker and model.
    pub const CAMERA: &str = "camera";
    /// The lens model.
    pub const LENS: &str = "lens";
    /// Focal length, in millimetres.
    pub const FOCAL_LENGTH: &str = "focal_length";
    /// The f-number.
    pub const APERTURE: &str = "aperture";
    /// ISO sensitivity.
    pub const ISO: &str = "iso";
}

/// The name of the content type's own table, one [`Photo`] row per picture.
pub const PHOTO_RECORD: &str = "photo";

/// A picture's row in the content type's table: its size as columns, and what it was taken with as
/// facet values of the picture, each kept once.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Photo {
    /// Pixel width.
    pub width: Option<u32>,
    /// Pixel height.
    pub height: Option<u32>,
    /// The camera: the `camera` facet.
    #[schema(annotate("x-facet", "camera"))]
    pub camera: Option<String>,
    /// The lens model: the `lens` facet.
    #[schema(annotate("x-facet", "lens"))]
    pub lens: Option<String>,
    /// Focal length, millimetres: the `focal_length` facet.
    #[schema(annotate("x-facet", "focal_length"))]
    pub focal_length: Option<f64>,
    /// The f-number: the `aperture` facet.
    #[schema(annotate("x-facet", "aperture"))]
    pub aperture: Option<f64>,
    /// ISO sensitivity: the `iso` facet.
    #[schema(annotate("x-facet", "iso"))]
    pub iso: Option<u32>,
}

impl Photo {
    /// The row of `shot`, or `None` when its EXIF gives none of these.
    pub fn of(shot: &Shot) -> Option<Photo> {
        let photo = Photo {
            width: shot.size.map(|(w, _)| w),
            height: shot.size.map(|(_, h)| h),
            camera: shot.camera.clone(),
            lens: shot.lens.clone(),
            focal_length: shot.focal_mm,
            aperture: shot.aperture,
            iso: shot.iso,
        };
        (photo != Photo::default()).then_some(photo)
    }

    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<Photo>(PHOTO_RECORD)
            .map_err(|e| error::bad_value(&format!("the photo table: {e:?}")))?;
        Ok(decl.title("Photo"))
    }
}

/// Picture formats `areyto_api::formats` does not name.
pub mod format {
    use areyto_api::formats;

    /// TIFF.
    pub const TIFF: &str = "image/tiff";
    /// WebP.
    pub const WEBP: &str = "image/webp";
    /// HEIF, as phones write it.
    pub const HEIC: &str = "image/heic";
    /// AVIF.
    pub const AVIF: &str = "image/avif";
    /// GIF.
    pub const GIF: &str = "image/gif";

    /// Sony's raw.
    pub const ARW: &str = "image/x-sony-arw";
    /// Nikon's raw.
    pub const NEF: &str = "image/x-nikon-nef";
    /// Canon's raw, built on TIFF.
    pub const CR2: &str = "image/x-canon-cr2";
    /// Canon's later raw, in the boxes of an MP4.
    pub const CR3: &str = "image/x-canon-cr3";
    /// Adobe's raw, which cameras and phones write too.
    pub const DNG: &str = "image/x-adobe-dng";
    /// Fujifilm's raw.
    pub const RAF: &str = "image/x-fuji-raf";
    /// Olympus's raw.
    pub const ORF: &str = "image/x-olympus-orf";
    /// Panasonic's raw.
    pub const RW2: &str = "image/x-panasonic-rw2";
    /// Pentax's raw.
    pub const PEF: &str = "image/x-pentax-pef";
    /// Samsung's raw.
    pub const SRW: &str = "image/x-samsung-srw";
    /// A camera's raw whose maker is not one of these.
    pub const RAW: &str = "image/x-dcraw";

    /// Every raw.
    pub const RAWS: [&str; 11] = [ARW, NEF, CR2, CR3, DNG, RAF, ORF, RW2, PEF, SRW, RAW];

    /// Every picture this recognises.
    pub const ALL: [&str; 18] = [
        formats::JPEG,
        formats::PNG,
        TIFF,
        WEBP,
        HEIC,
        AVIF,
        GIF,
        ARW,
        NEF,
        CR2,
        CR3,
        DNG,
        RAF,
        ORF,
        RW2,
        PEF,
        SRW,
        RAW,
    ];

    /// What a person calls a file of `format`.
    pub fn title(format: &str) -> &'static str {
        match format {
            formats::JPEG => "JPEG",
            formats::PNG => "PNG",
            TIFF => "TIFF",
            WEBP => "WebP",
            HEIC => "HEIC",
            AVIF => "AVIF",
            GIF => "GIF",
            ARW => "Sony raw (ARW)",
            NEF => "Nikon raw (NEF)",
            CR2 => "Canon raw (CR2)",
            CR3 => "Canon raw (CR3)",
            DNG => "raw (DNG)",
            RAF => "Fujifilm raw (RAF)",
            ORF => "Olympus raw (ORF)",
            RW2 => "Panasonic raw (RW2)",
            PEF => "Pentax raw (PEF)",
            SRW => "Samsung raw (SRW)",
            RAW => "camera raw",
            _ => "picture",
        }
    }
}

/// The most bytes a picture may have to be answered as a unit.
pub const MAX_PICTURE: u64 = 256 * 1024 * 1024;

/// Extensions of pictures, RAW formats included: what a stack groups by.
pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "tif", "tiff", "webp", "heic", "heif", "avif", "gif", "dng", "cr2",
    "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw",
];

/// The format of a picture by its first bytes, `head`; a raw that is built on TIFF is told from one by its
/// directories, when they lie in `head`.
pub fn sniff(head: &[u8]) -> Option<&'static str> {
    let at = |offset: usize, magic: &[u8]| head.get(offset..offset + magic.len()) == Some(magic);
    if at(0, &[0xff, 0xd8, 0xff]) {
        Some(formats::JPEG)
    } else if at(0, b"\x89PNG\r\n\x1a\n") {
        Some(formats::PNG)
    } else if at(0, b"II*\0") || at(0, b"MM\0*") {
        Some(raw::told(head).unwrap_or(format::TIFF))
    } else if let Some(raw) = raw::told(head) {
        Some(raw)
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some(format::WEBP)
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        Some(format::GIF)
    } else if at(4, b"ftyp") {
        match head.get(8..12)? {
            b"avif" | b"avis" => Some(format::AVIF),
            b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1" => Some(format::HEIC),
            b"crx " => Some(format::CR3),
            _ => None,
        }
    } else {
        None
    }
}

fn split_name(name: &str) -> Option<(&str, String)> {
    let (stem, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    (!stem.is_empty() && EXTENSIONS.contains(&ext.as_str())).then_some((stem, ext))
}

/// [`sniff`], and the raw the file's `name` says where its bytes say no more than that it is a TIFF.
fn told(head: &[u8], name: &str) -> Option<&'static str> {
    let format = sniff(head)?;
    if format != format::TIFF && format != format::RAW {
        return Some(format);
    }
    let named = split_name(name).and_then(|(_, extension)| raw::by_extension(&extension));
    Some(named.unwrap_or(format))
}

fn photo_shape() -> Shape {
    Shape::new(shape::temporality::STATIC, shape::structure::SINGLE)
}

fn type_source() -> String {
    names::source::of(names::source::TYPE, ID)
}

fn exif_source() -> String {
    names::source::of(names::source::METADATA, EXIF_ID)
}

fn facet_defs() -> Vec<FacetDef> {
    let def = |id: &str, title: &str, value: &str, unit: Option<&str>| FacetDef {
        id: id.to_string(),
        title: title.to_string(),
        value: value.to_string(),
        unit: unit.map(String::from),
        ..FacetDef::default()
    };
    vec![
        def(facet::CAMERA, "Camera", names::value::TERM, None),
        def(facet::LENS, "Lens", names::value::TERM, None),
        def(
            facet::FOCAL_LENGTH,
            "Focal length",
            names::value::NUMBER,
            Some("mm"),
        ),
        def(facet::APERTURE, "Aperture", names::value::NUMBER, Some("f")),
        def(facet::ISO, "ISO", names::value::NUMBER, None),
    ]
}

/// A shot's facets, as (facet, value) pairs.
fn shot_facets(shot: &Shot) -> Vec<(&'static str, Value)> {
    let mut found = Vec::new();
    if let Some(camera) = &shot.camera {
        found.push((facet::CAMERA, Value::from(camera.as_str())));
    }
    if let Some(lens) = &shot.lens {
        found.push((facet::LENS, Value::from(lens.as_str())));
    }
    // Floats are written as their shortest text, which only a non-finite value fails.
    if let Some(mm) = shot.focal_mm.and_then(|mm| mm.to_value().ok()) {
        found.push((facet::FOCAL_LENGTH, mm));
    }
    if let Some(f) = shot.aperture.and_then(|f| f.to_value().ok()) {
        found.push((facet::APERTURE, f));
    }
    if let Some(iso) = shot.iso {
        found.push((facet::ISO, Value::from(u64::from(iso))));
    }
    found
}

fn taken_time(shot: &Shot, source: String) -> Option<TimeValue> {
    let (start, tz) = shot.taken.clone()?;
    Some(TimeValue {
        start,
        end: None,
        reason: names::time_reason::TAKEN.to_string(),
        precision: names::precision::SECOND.to_string(),
        tz,
        source,
    })
}

/// Pictures, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_content_pictures", name = "Pictures")]
pub struct Pictures;

impl ContentType for Pictures {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let photo = ItemKindInfo {
            id: kind::PHOTO.to_string(),
            title: "Photo".to_string(),
            icon: Some(IconRef::symbol(kind::PHOTO)),
            card: Some(names::card::SQUARE.to_string()),
            shape: photo_shape(),
            parent: Some(kind::PHOTO_STACK.to_string()),
            ..ItemKindInfo::default()
        };
        let stack = ItemKindInfo {
            id: kind::PHOTO_STACK.to_string(),
            title: "Photo stack".to_string(),
            icon: Some(IconRef::symbol(kind::PHOTO_STACK)),
            card: Some(names::card::SQUARE.to_string()),
            shape: Shape::new(shape::temporality::STATIC, shape::structure::CONTAINER),
            ..ItemKindInfo::default()
        };
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Pictures".to_string(),
            icon: Some(IconRef::symbol(kind::PHOTO)),
            item_kinds: vec![photo, stack],
            facets: facet_defs(),
            formats: format::ALL.map(String::from).to_vec(),
            name_hints: EXTENSIONS.iter().map(|e| format!("*.{e}")).collect(),
            records: vec![Photo::declaration()?],
            unit_formats: format::ALL
                .into_iter()
                .filter(|format| !matches!(*format, format::HEIC | format::AVIF | format::CR3))
                .map(String::from)
                .collect(),
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            reader_version: Some(2),
            thumbnails: true,
            // Of a HEIC its outputs make one, with a converter of the node's.
            thumbnail_formats: format::ALL
                .into_iter()
                .filter(|format| !matches!(*format, format::AVIF | format::CR3))
                .map(String::from)
                .collect(),
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let head = probe.head.as_ref();
        let Some(format) = head.and_then(|head| told(head.as_ref(), &probe.name)) else {
            return Ok(Recognition::not_mine());
        };
        let mut recognition = Recognition {
            item_kind: kind::PHOTO.to_string(),
            confidence: 90,
            shape: Some(photo_shape()),
            format: Some(format.to_string()),
            ..Recognition::default()
        };
        // Another picture beside it with the same name: the files of one shot.
        if let Some((stem, ext)) = split_name(&probe.name) {
            let mates = probe
                .siblings
                .iter()
                .filter_map(|s| split_name(s))
                .any(|(other, other_ext)| other == stem && other_ext != ext);
            if mates {
                let folder = probe.key.rsplit_once('/').map_or("", |(folder, _)| folder);
                recognition.group = Some(GroupKey {
                    kind: kind::PHOTO_STACK.to_string(),
                    key: if folder.is_empty() {
                        stem.to_string()
                    } else {
                        format!("{folder}/{stem}")
                    },
                    title: stem.to_string(),
                    index: None,
                    within: None,
                });
            }
        }
        Ok(recognition)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let shot = shot::read(Reader::new(stream))?.unwrap_or_default();
        let own = match Photo::of(&shot) {
            Some(photo) => vec![
                OwnRows::of(PHOTO_RECORD, &[photo])
                    .map_err(|e| error::bad_value(&format!("a photo row: {e:?}")))?,
            ],
            None => Vec::new(),
        };
        Ok(Probed {
            shape: Some(photo_shape()),
            times: taken_time(&shot, type_source()).into_iter().collect(),
            own,
            ..Probed::default()
        })
    }

    /// The picture itself, made no larger than `edge`; of a raw, the JPEG its camera put inside. What is not drawn
    /// here answers `unsupported`, saying why.
    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError> {
        let mut from = Reader::new(stream);
        let look = look::look(&mut from, None)?;
        match look.holds {
            Holds::Own(_) => thumbnail::fit(&look::whole(&mut from)?, edge),
            _ => thumbnail::written(look::picture(&mut from, &look)?, edge),
        }
    }

    fn unit(
        &self,
        item_kind: String,
        stream: &mut dyn ByteStream,
        ask: UnitAsk,
    ) -> Result<Unit, ProviderError> {
        let _ = item_kind;
        if ask.index != 0 || ask.path.is_some() {
            return Err(error::not_found("a picture is one unit, unit 0"));
        }
        picture::check_edge(ask.edge)?;
        let mut from = Reader::new(stream);
        let look = look::look(&mut from, None)?;
        if let Holds::Own(_) = look.holds {
            return picture::fit(&look::whole(&mut from)?, ask.edge, &ask.takes);
        }
        if ask.edge.is_none()
            && picture::taken(&ask.takes, formats::JPEG)
            && let Some(bytes) = look::finished(&mut from, &look)?
        {
            return picture::fit(&bytes, None, &ask.takes);
        }
        look::picture(&mut from, &look)?.unit(ask.edge, &ask.takes)
    }
}

/// A picture's EXIF, as embedded metadata: when and where it was taken, and with what.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "areyto_metadata_exif", name = "EXIF")]
pub struct Exif;

fn own_key(item: &ItemRef) -> Result<&str, ProviderError> {
    item.key
        .as_deref()
        .ok_or_else(|| error::bad_value("the item has no key in its source"))
}

impl Metadata for Exif {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            records: Vec::new(),
            reader_version: None,
            id: EXIF_ID.to_string(),
            title: "EXIF".to_string(),
            content_types: vec![ID.to_string()],
            location: names::location::EMBEDDED.to_string(),
            facets: facet_defs().into_iter().map(|d| d.id).collect(),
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
        let key = own_key(&item)?;
        match shot::read(KeyReader::new(at, key))? {
            Some(shot) if !shot.is_empty() => Ok(vec![Candidate {
                key: key.to_string(),
                title: String::new(),
                year: None,
                // The picture's own bytes: there is nothing to match.
                confidence: 100,
                detail: Map::new(),
                ..Candidate::default()
            }]),
            _ => Ok(Vec::new()),
        }
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        if item.key.as_deref().is_some_and(|own| own != key) {
            return Err(error::bad_value("EXIF is read from the picture itself"));
        }
        let shot = shot::read(KeyReader::new(at, key))?.unwrap_or_default();
        let mut record = Record::default();
        for (facet, value) in shot_facets(&shot) {
            record.fields.set(facet, value);
        }
        record.times.extend(taken_time(&shot, exif_source()));
        if let Some((lat, lon, alt)) = shot.point {
            record.places.push(PlaceValue {
                geometry: Geometry {
                    point: Some(Point { lat, lon, alt }),
                    ..Geometry::point(lat, lon)
                },
                reason: names::place_reason::TAKEN_AT.to_string(),
                accuracy_m: shot.accuracy_m,
                via: EXIF_ID.to_string(),
                ..PlaceValue::default()
            });
        }
        Ok(record)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
