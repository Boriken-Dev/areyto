//! What a picture is offered in, and what is made, for an asker and a size.

mod support;

use areyto_api::Output as _;
use areyto_api::guatiao::Map;
use areyto_api::kinds::output::{
    Lent as _, Offers, OutputAsk, OutputItem, OutputTake, Wanted, given,
};
use areyto_api::shape::{self, Shape};
use areyto_api::testing::mocks::MockLent;
use areyto_api::testing::read_all;
use areyto_api::testing::suites::{self, OutputProbe};
use areyto_content_pictures::{ID, PictureOutput, format, kind};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use support::{corners, encoded, jpeg, quarters, raw, shown, turned};

const BROWSER: &[&str] = &["image/jpeg", "image/png", "image/webp", "image/gif"];

fn item(format: &str) -> OutputItem {
    OutputItem {
        id: "photo-1".to_string(),
        content_type: ID.to_string(),
        item_kind: kind::PHOTO.to_string(),
        format: Some(format.to_string()),
        shape: Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
        ..OutputItem::default()
    }
}

fn ask(takes: &[&str], edge: Option<u32>) -> OutputAsk {
    let mut limits = Map::new();
    if let Some(edge) = edge {
        limits.set("max_edge", edge);
    }
    OutputAsk {
        takes: takes
            .iter()
            .map(|format| OutputTake {
                piece_format: None,
                format: (*format).to_string(),
                limits: Map::new(),
            })
            .collect(),
        limits,
        ..OutputAsk::default()
    }
}

fn offers(format: &str, bytes: &[u8], ask: OutputAsk) -> Offers {
    PictureOutput
        .offers(item(format), ask, MockLent::new(bytes).lend())
        .expect("offers")
}

fn made(format: &str, lent: &MockLent, key: &str) -> Vec<u8> {
    let wanted = Wanted {
        key: key.to_string(),
        unit: Some(0),
        ..Wanted::default()
    };
    let mut stream = PictureOutput
        .open(item(format), wanted, lent.lend())
        .expect("opened");
    read_all(&mut *stream).expect("read")
}

#[test]
fn passes_the_output_suite() {
    let probe = |format: &str, bytes: Vec<u8>, ask: OutputAsk| OutputProbe {
        item: item(format),
        ask,
        lent: MockLent::new(bytes),
    };
    let raw = raw(false, Some(6), &jpeg(160, 80), &jpeg(16, 8));
    suites::output(
        &PictureOutput,
        &[
            probe("image/jpeg", jpeg(200, 100), ask(BROWSER, Some(64))),
            probe("image/jpeg", jpeg(200, 100), ask(BROWSER, None)),
            probe(format::ARW, raw, ask(&["image/webp"], None)),
            probe(
                format::TIFF,
                encoded(&quarters(50, 90), ImageFormat::Tiff),
                OutputAsk::default(),
            ),
        ],
    )
    .assert_ok();
}

#[test]
fn a_picture_the_asker_draws_and_that_fits_is_given_as_it_is() {
    for edge in [None, Some(200), Some(4096)] {
        let answer = offers("image/jpeg", &jpeg(200, 100), ask(BROWSER, edge));
        assert!(answer.offers.is_empty(), "{edge:?}");
        assert!(answer.original.expect("judged").played, "{edge:?}");
    }
}

#[test]
fn a_larger_one_is_made_at_the_size_asked_and_kept() {
    let lent = MockLent::new(jpeg(400, 200));
    let answer = offers("image/jpeg", &jpeg(400, 200), ask(BROWSER, Some(100)));
    assert!(!answer.original.expect("judged").played);
    let [offer] = answer.offers.as_slice() else {
        panic!("one offer: {:?}", answer.offers);
    };
    assert_eq!(
        (offer.key.as_str(), offer.format.as_str(), offer.units),
        ("jpeg-100", "image/jpeg", Some(1))
    );
    assert_eq!(offer.given, given::UNITS);
    assert!(offer.played);
    let bytes = made("image/jpeg", &lent, &offer.key);
    let drawn = shown(&bytes);
    assert_eq!(
        (drawn.dimensions(), corners(&drawn).as_str()),
        ((100, 50), "RGBY")
    );
    assert!(lent.kept().values().any(|part| *part == bytes));
    assert_eq!(made("image/jpeg", &lent, &offer.key), bytes);
}

#[test]
fn a_large_one_is_kept_in_parts_and_not_found_without_all_of_them() {
    // Noise, which no format makes small.
    let mut seed = 1u32;
    let noise = image::RgbImage::from_fn(1400, 1100, |_, _| {
        image::Rgb([0; 3].map(|_: u8| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        }))
    });
    let png = encoded(&DynamicImage::ImageRgb8(noise), ImageFormat::Png);
    assert!(png.len() > 4 * 1024 * 1024);
    let lent = MockLent::new(png);
    let first = made("image/png", &lent, "png-1400");
    let kept = lent.kept();
    assert_eq!(kept.len(), 3, "two parts and the length");
    assert!(kept.values().all(|part| part.len() <= 4 * 1024 * 1024));

    // The item's own bytes are gone: what is given is what was kept.
    let mut again = MockLent::default();
    for (name, part) in &kept {
        again.remember(name, part).expect("kept");
    }
    assert!(made("image/png", &again, "png-1400") == first);
    let (last, _) = kept.last_key_value().expect("parts");
    let mut missing = MockLent::default();
    for (name, part) in kept.iter().filter(|(name, _)| *name != last) {
        missing.remember(name, part).expect("kept");
    }
    let wanted = Wanted {
        key: "png-1400".to_string(),
        unit: Some(0),
        ..Wanted::default()
    };
    assert!(
        PictureOutput
            .open(item("image/png"), wanted, missing.lend())
            .is_err()
    );
}

#[test]
fn a_raw_an_old_catalog_calls_a_tiff_is_judged_by_its_bytes() {
    let bytes = raw(true, Some(8), &turned(&jpeg(160, 80), 8), &jpeg(16, 8));
    let answer = offers("image/tiff", &bytes, ask(BROWSER, Some(2048)));
    let original = answer.original.expect("judged");
    assert_eq!(original.format.as_deref(), Some(format::ARW));
    assert!(!original.played);
    assert_eq!(answer.offers[0].key, "jpeg-160");
    let drawn = shown(&made("image/tiff", &MockLent::new(bytes), "jpeg-160"));
    // A quarter turn the other way brings the top right to the top left.
    assert_eq!(
        (drawn.dimensions(), corners(&drawn).as_str()),
        ((80, 160), "GYRB")
    );
}

#[test]
fn transparency_is_kept_where_a_format_taken_has_it() {
    let picture = DynamicImage::ImageRgba8(RgbaImage::from_pixel(90, 30, Rgba([9, 9, 9, 100])));
    let png = encoded(&picture, ImageFormat::Png);
    for (takes, format) in [
        (&["image/jpeg", "image/png"][..], "image/png"),
        (&["image/jpeg", "image/webp"][..], "image/webp"),
        (&["image/jpeg"][..], "image/jpeg"),
    ] {
        let answer = offers("image/png", &png, ask(takes, Some(30)));
        assert_eq!(answer.offers[0].format, format, "{takes:?}");
    }
}

#[test]
fn width_and_height_bound_it_as_the_longer_side_does() {
    let mut limits = Map::new();
    limits.set("max_width", 100u32);
    limits.set("max_height", 20u32);
    let asked = OutputAsk {
        limits,
        ..ask(BROWSER, None)
    };
    let answer = offers("image/jpeg", &jpeg(400, 200), asked);
    let measures = &answer.offers[0].measures;
    assert_eq!(answer.offers[0].key, "jpeg-40");
    assert_eq!(measures.get("max_height"), Some(&20u32.into()));
}

#[test]
fn what_cannot_be_drawn_says_why_and_is_offered_nothing() {
    let empty = raw(false, None, b"none", b"none");
    for (name, format, bytes) in [
        ("Sony raw", format::ARW, empty),
        (
            "Canon raw",
            format::CR3,
            b"\0\0\0\x18ftypcrx \0\0\0\0".to_vec(),
        ),
    ] {
        let answer = offers(format, &bytes, ask(BROWSER, Some(256)));
        assert!(answer.offers.is_empty(), "{name}");
        assert!(!answer.original.expect("judged").played, "{name}");
        assert!(
            answer.why.iter().any(|why| why.contains(name)),
            "{name}: {:?}",
            answer.why
        );
    }
}

#[test]
fn a_key_it_did_not_give_is_no_picture() {
    let lent = MockLent::new(jpeg(200, 100));
    for (key, unit) in [
        ("jpeg-0", Some(0)),
        ("jpeg-201", Some(0)),
        ("jpeg-0100", Some(0)),
        ("bmp-100", Some(0)),
        ("jpeg-100", Some(1)),
        ("jpeg-100", None),
    ] {
        let wanted = Wanted {
            key: key.to_string(),
            unit,
            ..Wanted::default()
        };
        assert!(
            PictureOutput
                .open(item("image/jpeg"), wanted, lent.lend())
                .is_err(),
            "{key} {unit:?}"
        );
    }
    assert!(lent.kept().is_empty());
}
