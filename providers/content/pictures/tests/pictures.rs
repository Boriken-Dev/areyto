//! Pictures recognised, probed and read for their EXIF, from pictures made here.

use std::io::Cursor;

use areyto_api::guatiao::Bytes;
use areyto_api::kinds::content_type::Probe;
use areyto_api::models::ItemRef;
use areyto_api::names;
use areyto_api::testing::mocks::{MemorySource, MockStream};
use areyto_api::testing::suites;
use areyto_api::{ContentType, Metadata};
use areyto_content_pictures::{Exif, PHOTO_RECORD, Photo, Pictures, kind, sniff};
use exif::experimental::Writer;
use exif::{Field, In, Rational, Tag, Value};

/// Where the test picture was taken: 18.4655 N, 66.1057 W.
const LAT: f64 = 18.4655;
const LON: f64 = -66.1057;

fn ascii(tag: Tag, text: &str) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![text.as_bytes().to_vec()]),
    }
}

fn rationals(tag: Tag, values: &[(u32, u32)]) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Rational(values.iter().map(|&v| Rational::from(v)).collect()),
    }
}

/// A JPEG holding only an EXIF segment: taken 2024-03-05 14:30:15 at UTC-4, at 18°27'55.8" N,
/// 66°6'20.52" W and 12 m, by a Canon EOS R6 with a 50 mm lens at f/1.8 and ISO 400.
fn jpeg() -> Vec<u8> {
    let fields = [
        ascii(Tag::Make, "Canon"),
        ascii(Tag::Model, "Canon EOS R6"),
        ascii(Tag::LensModel, "RF50mm F1.8 STM"),
        ascii(Tag::DateTimeOriginal, "2024:03:05 14:30:15"),
        ascii(Tag::OffsetTimeOriginal, "-04:00"),
        rationals(Tag::FocalLength, &[(50, 1)]),
        rationals(Tag::FNumber, &[(18, 10)]),
        Field {
            tag: Tag::PhotographicSensitivity,
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![400]),
        },
        ascii(Tag::GPSLatitudeRef, "N"),
        rationals(Tag::GPSLatitude, &[(18, 1), (27, 1), (5580, 100)]),
        ascii(Tag::GPSLongitudeRef, "W"),
        rationals(Tag::GPSLongitude, &[(66, 1), (6, 1), (2052, 100)]),
        rationals(Tag::GPSAltitude, &[(12, 1)]),
        rationals(Tag::GPSHPositioningError, &[(5, 1)]),
    ];
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut tiff = Cursor::new(Vec::new());
    writer.write(&mut tiff, false).expect("EXIF");
    let tiff = tiff.into_inner();
    let length = u16::try_from(2 + 6 + tiff.len()).expect("a small segment");
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend_from_slice(&length.to_be_bytes());
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    jpeg
}

/// A PNG signature and an empty IEND: a picture with no EXIF.
fn png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&[0, 0, 0, 0]);
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0xae, 0x42, 0x60, 0x82]);
    png
}

fn probe(name: &str, head: &[u8], siblings: &[&str]) -> Probe {
    Probe {
        name: name.to_string(),
        key: format!("Trip/{name}"),
        size: Some(head.len() as u64),
        head: Some(Bytes::from(head.to_vec())),
        siblings: siblings.iter().map(|s| (*s).to_string()).collect(),
        ..Probe::default()
    }
}

/// Metres between two points, on a sphere of the Earth's mean radius.
fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, lo1, la2, lo2) = (
        a.0.to_radians(),
        a.1.to_radians(),
        b.0.to_radians(),
        b.1.to_radians(),
    );
    let h = ((la2 - la1) / 2.0).sin().powi(2)
        + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    2.0 * 6_371_008.8 * h.sqrt().asin()
}

#[test]
fn passes_the_content_type_and_metadata_suites() {
    let probes = [probe("a.jpg", &jpeg(), &[]), probe("b.png", &png(), &[])];
    suites::content_type(&Pictures, &probes).assert_ok();
    let source = MemorySource::with_files([("a.jpg", jpeg().as_slice())]);
    suites::metadata(&Exif, &ItemRef::for_key("a.jpg"), &mut source.access(false)).assert_ok();
}

#[test]
fn formats_are_told_by_their_first_bytes() {
    assert_eq!(sniff(&jpeg()), Some("image/jpeg"));
    assert_eq!(sniff(&png()), Some("image/png"));
    assert_eq!(sniff(b"GIF89a.."), Some("image/gif"));
    assert_eq!(sniff(b"II*\0...."), Some("image/tiff"));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    assert_eq!(sniff(b"\0\0\0\x18ftypheic"), Some("image/heic"));
    assert_eq!(
        sniff(b"\0\0\0\x18ftypisom"),
        None,
        "an MP4 is not a picture"
    );
    assert_eq!(sniff(b"%PDF-1.7"), None);
    let not_mine = Pictures
        .recognise(probe("notes.txt", b"hello", &[]))
        .unwrap();
    assert_eq!(not_mine.confidence, 0);
}

#[test]
fn a_jpeg_is_a_single_static_photo_taken_when_its_exif_says() {
    let recognised = Pictures
        .recognise(probe("IMG_0001.jpg", &jpeg(), &["IMG_0002.jpg"]))
        .unwrap();
    assert_eq!(recognised.item_kind, kind::PHOTO);
    assert!(
        recognised.group.is_none(),
        "a different shot beside it is not a stack"
    );
    let shape = recognised.shape.expect("a shape");
    assert_eq!(
        (shape.temporality.as_str(), shape.structure.as_str()),
        ("static", "single")
    );

    let probed = Pictures.probe(&mut MockStream::new(jpeg())).unwrap();
    let taken = &probed.times[0];
    assert_eq!(taken.reason, names::time_reason::TAKEN);
    // 2024-03-05 14:30:15 at UTC-4 is 18:30:15 UTC.
    assert_eq!(taken.start.seconds(), 1_709_663_415);
    assert_eq!(taken.tz.as_deref(), Some("-04:00"));
    assert!(
        probed.facets.is_empty(),
        "what it was taken with is the photo row's"
    );
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, PHOTO_RECORD);
    assert_eq!(
        probed.own[0].read::<Photo>().expect("a photo row"),
        [Photo {
            width: None,
            height: None,
            camera: Some("Canon EOS R6".to_string()),
            lens: Some("RF50mm F1.8 STM".to_string()),
            focal_length: Some(50.0),
            aperture: Some(1.8),
            iso: Some(400),
        }]
    );
}

#[test]
fn the_content_type_declares_the_photo_table() {
    let info = Pictures.describe().unwrap();
    assert_eq!(info.records.len(), 1);
    let decl = &info.records[0];
    assert_eq!(
        (decl.name.as_str(), decl.version, decl.key.len()),
        (PHOTO_RECORD, 1, 0),
        "one row a picture"
    );
    let schema = decl.schema.to_string();
    for facet in ["camera", "lens", "focal_length", "aperture", "iso"] {
        assert!(schema.contains(facet), "{facet} in {schema}");
    }
}

#[test]
fn the_exif_places_the_photo_where_it_was_taken() {
    let source = MemorySource::with_files([("Trip/IMG_0001.jpg", jpeg().as_slice())]);
    let mut at = source.access(false);
    let item = ItemRef::for_key("Trip/IMG_0001.jpg");
    let found = Exif.find(item.clone(), &mut at).unwrap();
    assert_eq!(
        (found.len(), found[0].key.as_str()),
        (1, "Trip/IMG_0001.jpg")
    );
    let record = Exif.read(item, "Trip/IMG_0001.jpg", &mut at).unwrap();
    let place = &record.places[0];
    assert_eq!(place.reason, names::place_reason::TAKEN_AT);
    assert_eq!((place.via.as_str(), place.accuracy_m), ("exif", Some(5.0)));
    let point = place.geometry.point.as_ref().expect("a point");
    let off = metres((point.lat, point.lon), (LAT, LON));
    assert!(off < 1.0, "{off} m from where it was taken");
    assert_eq!(point.alt, Some(12.0));
    assert_eq!(record.times[0].start.seconds(), 1_709_663_415);
}

#[test]
fn a_picture_without_exif_is_still_a_photo() {
    let probed = Pictures.probe(&mut MockStream::new(png())).unwrap();
    assert!(probed.times.is_empty() && probed.own.is_empty());
    assert_eq!(
        probed.shape.map(|s| s.structure),
        Some("single".to_string())
    );
    let source = MemorySource::with_files([("b.png", png().as_slice())]);
    assert!(
        Exif.find(ItemRef::for_key("b.png"), &mut source.access(false))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_raw_and_its_jpeg_are_one_stack() {
    let recognised = Pictures
        .recognise(probe(
            "IMG_0001.CR2",
            b"II*\0\x10\0\0\0CR",
            &["IMG_0001.JPG", "IMG_0002.CR2"],
        ))
        .unwrap();
    let group = recognised.group.expect("a stack");
    assert_eq!(
        (
            group.kind.as_str(),
            group.key.as_str(),
            group.title.as_str()
        ),
        (kind::PHOTO_STACK, "Trip/IMG_0001", "IMG_0001")
    );
    let alone = Pictures
        .recognise(probe(
            "IMG_0003.jpg",
            &jpeg(),
            &["IMG_0003.jpg", "IMG_0003.txt", "IMG_0004.jpg"],
        ))
        .unwrap();
    assert!(
        alone.group.is_none(),
        "its own name, or a file that is not a picture, makes no stack"
    );
}

#[test]
fn what_is_not_a_picture_is_said_so() {
    let e = Pictures
        .probe(&mut MockStream::new(b"plain text, not a picture".to_vec()))
        .unwrap_err();
    assert_eq!(e.status, areyto_api::error::bad_value("x").status);
}

/// A picture of `width` by `height` in `format`.
fn picture(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 40])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut Cursor::new(&mut out), format)
        .expect("a picture");
    out
}

#[test]
fn the_type_makes_thumbnails_no_larger_than_the_edge() {
    assert!(Pictures.describe().expect("described").thumbnails);
    for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
        let mut stream = MockStream::new(picture(300, 120, format));
        let thumb = Pictures.thumbnail(&mut stream, 100).expect("a thumbnail");
        assert_eq!(thumb.mime, "image/jpeg");
        let back = image::load_from_memory(thumb.bytes.as_ref()).expect("decoded");
        assert_eq!((back.width(), back.height()), (100, 40), "{format:?}");
    }
    let mut small = MockStream::new(picture(20, 30, image::ImageFormat::Png));
    let thumb = Pictures.thumbnail(&mut small, 100).expect("a thumbnail");
    let back = image::load_from_memory(thumb.bytes.as_ref()).expect("decoded");
    assert_eq!((back.width(), back.height()), (20, 30), "not enlarged");
}

#[test]
fn a_picture_that_does_not_decode_has_no_thumbnail() {
    let mut stream = MockStream::new(jpeg());
    let refused = Pictures
        .thumbnail(&mut stream, 64)
        .expect_err("no image data");
    assert_eq!(
        refused.status,
        areyto_api::guatiao::Status::GUATIAO_ERR_BAD_VALUE
    );
    let mut tiff = MockStream::new(b"II*\0 not decoded here".to_vec());
    assert!(Pictures.thumbnail(&mut tiff, 64).is_err());
}
