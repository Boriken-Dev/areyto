//! What a picture's file says of it, its turn and its colours, is kept when it is made smaller.
#![cfg(feature = "pictures")]

use std::io::Cursor;

use areyto_kit::picture::{Picture, fit, header};
use image::codecs::jpeg::JpegEncoder;
use image::{ImageDecoder as _, ImageEncoder as _, ImageReader, Rgb, RgbImage};

/// 80 by 40, red on the left and blue on the right, to be turned by `turn`, in the colours of `profile`.
fn jpeg(turn: Option<u8>, profile: Option<Vec<u8>>) -> Vec<u8> {
    let picture = RgbImage::from_fn(80, 40, |x, _| {
        Rgb(if x < 40 { [220, 20, 20] } else { [20, 20, 220] })
    });
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 95);
    if let Some(turn) = turn {
        let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        exif.extend([turn, 0, 0, 0, 0, 0, 0, 0]);
        encoder.set_exif_metadata(exif).expect("EXIF");
    }
    if let Some(profile) = profile {
        encoder.set_icc_profile(profile).expect("a profile");
    }
    encoder
        .write_image(&picture, 80, 40, image::ExtendedColorType::Rgb8)
        .expect("a picture");
    out
}

fn profile(space: &[u8; 4]) -> Vec<u8> {
    let mut profile = vec![7; 200];
    profile[16..20].copy_from_slice(space);
    profile
}

fn profile_of(bytes: &[u8]) -> Option<Vec<u8>> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("read")
        .into_decoder()
        .expect("a picture")
        .icc_profile()
        .expect("read")
}

#[test]
fn a_fitted_picture_is_upright() {
    let sideways = jpeg(Some(6), None);
    let said = header(Cursor::new(&sideways)).expect("a header");
    assert_eq!((said.width, said.height), (40, 80));
    let unit = fit(&sideways, Some(40), &["image/png".to_string()]).expect("fitted");
    assert_eq!((unit.width, unit.height), (Some(20), Some(40)));
    let drawn = image::load_from_memory(unit.bytes.as_ref())
        .expect("a picture")
        .to_rgb8();
    assert_eq!(drawn.dimensions(), (20, 40));
    assert!(
        drawn.get_pixel(10, 5).0[0] > 150,
        "the left came to the top"
    );
    assert!(drawn.get_pixel(10, 35).0[2] > 150);
}

#[test]
fn a_turn_given_is_in_place_of_the_files_own() {
    let sideways = jpeg(Some(6), None);
    let size = |turn| Picture::read_turned(&sideways, turn).expect("read").size();
    assert_eq!(size(None), (40, 80));
    assert_eq!(size(Some(1)), (80, 40));
    assert_eq!(size(Some(8)), (40, 80));
}

#[test]
fn an_rgb_profile_goes_along_and_no_other_does() {
    for format in ["image/jpeg", "image/png", "image/webp"] {
        let kept = |space| {
            let unit = fit(
                &jpeg(None, Some(profile(space))),
                Some(40),
                &[format.to_string()],
            );
            profile_of(unit.expect("fitted").bytes.as_ref())
        };
        assert_eq!(kept(b"RGB "), Some(profile(b"RGB ")), "{format}");
        assert_eq!(kept(b"CMYK"), None, "{format}");
    }
}
