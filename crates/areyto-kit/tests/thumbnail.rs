//! Pictures fitted to an edge, from pictures made here.
#![cfg(feature = "thumbnail")]

use std::io::Cursor;

use areyto_api::testing::mocks::MockStream;
use areyto_kit::thumbnail::{fit, fit_stream, read_capped};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut out), format)
        .expect("a picture written");
    out
}

fn opaque(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 90])
    }))
}

fn decoded(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory(bytes).expect("a picture that decodes")
}

#[test]
fn a_larger_picture_is_made_no_larger_than_the_edge_keeping_its_proportions() {
    let png = encoded(&opaque(400, 200), ImageFormat::Png);
    let image = fit(&png, 100).expect("fitted");
    assert_eq!(image.mime, "image/jpeg");
    let back = decoded(image.bytes.as_ref());
    assert_eq!((back.width(), back.height()), (100, 50));
}

#[test]
fn a_jpeg_that_fits_is_answered_as_it_is_and_nothing_is_enlarged() {
    let jpeg = encoded(&opaque(40, 30), ImageFormat::Jpeg);
    let image = fit(&jpeg, 512).expect("fitted");
    assert_eq!(image.mime, "image/jpeg");
    assert_eq!(image.bytes.as_ref(), jpeg.as_slice());

    let png = encoded(&opaque(40, 30), ImageFormat::Png);
    let back = decoded(fit(&png, 512).expect("fitted").bytes.as_ref());
    assert_eq!((back.width(), back.height()), (40, 30));
}

#[test]
fn a_picture_with_transparency_stays_png() {
    let picture = DynamicImage::ImageRgba8(RgbaImage::from_fn(64, 64, |x, _| {
        Rgba([200, 10, 10, if x < 32 { 0 } else { 255 }])
    }));
    let image = fit(&encoded(&picture, ImageFormat::Png), 32).expect("fitted");
    assert_eq!(image.mime, "image/png");
    let back = decoded(image.bytes.as_ref());
    assert_eq!(back.width().max(back.height()), 32);
    assert!(back.color().has_alpha());

    let solid = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 255])));
    let image = fit(&encoded(&solid, ImageFormat::Png), 32).expect("fitted");
    assert_eq!(
        image.mime, "image/jpeg",
        "an alpha channel all opaque is not transparency"
    );
}

#[test]
fn webp_gif_and_bmp_decode() {
    for format in [ImageFormat::WebP, ImageFormat::Gif, ImageFormat::Bmp] {
        let bytes = encoded(
            &DynamicImage::ImageRgba8(opaque(300, 90).to_rgba8()),
            format,
        );
        let back = decoded(fit(&bytes, 150).expect("fitted").bytes.as_ref());
        assert_eq!(back.width(), 150, "{format:?}");
    }
}

#[test]
fn what_is_not_a_picture_and_an_edge_of_zero_are_refused() {
    let not = fit(b"plain text, not a picture", 64).expect_err("not a picture");
    assert_eq!(
        not.status,
        areyto_api::guatiao::Status::GUATIAO_ERR_BAD_VALUE
    );
    let png = encoded(&opaque(4, 4), ImageFormat::Png);
    assert!(fit(&png, 0).is_err());
}

#[test]
fn a_stream_is_read_whole_and_a_longer_one_refused() {
    let png = encoded(&opaque(64, 32), ImageFormat::Png);
    let mut stream = MockStream::new(png.clone());
    let back = decoded(fit_stream(&mut stream, 16).expect("fitted").bytes.as_ref());
    assert_eq!((back.width(), back.height()), (16, 8));

    let refused = read_capped(png.as_slice(), 10).expect_err("too long");
    assert_eq!(
        refused.status,
        areyto_api::guatiao::Status::GUATIAO_ERR_REFUSED
    );
    assert_eq!(
        read_capped(png.as_slice(), png.len() as u64).expect("read"),
        png
    );
}
