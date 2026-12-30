//! A picture asked at a size by its item's own address: the file itself where it fits, else one made of it.

mod support;

use std::io::Cursor;

use serde_json::json;
use support::{Answer, Lab};

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(width, height, |x, _| image::Rgb([x as u8, 9, 9]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(pixels)
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .expect("a picture");
    out.into_inner()
}

/// A camera's raw that points to `inner`.
fn raw(inner: &[u8]) -> Vec<u8> {
    let mut bytes = b"FUJIFILMCCD-RAW ".to_vec();
    bytes.resize(84, 0);
    bytes.extend(92u32.to_be_bytes());
    bytes.extend(u32::try_from(inner.len()).expect("small").to_be_bytes());
    bytes.extend(inner);
    bytes
}

fn only(lab: &Lab, q: &str) -> String {
    let ids = lab.ids(q);
    assert_eq!(ids.len(), 1, "{q}: {ids:?}");
    support::item_ref(&ids[0])
}

/// What a browser that draws `accept` is given of the only item, fitted to `edge`.
fn asked(lab: &Lab, accept: &str, edge: Option<u32>, more: &[(&str, &str)]) -> Answer {
    let item = only(lab, "kind:photo");
    let query = edge.map_or_else(String::new, |edge| format!("?limit.max_edge={edge}"));
    let headers = [&[("Accept", accept)], more].concat();
    lab.get_as(
        &format!("/api/v1/items/{item}/content{query}"),
        Some(&lab.admin),
        &headers,
    )
}

#[track_caller]
fn shows(answer: &Answer, format: &str, size: (u32, u32)) {
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("content-type"), Some(format));
    let picture = image::load_from_memory(&answer.body).expect("a picture");
    assert_eq!((picture.width(), picture.height()), size);
}

const BROWSER: &str = "image/jpeg, image/png, image/webp";

#[test]
fn a_picture_is_its_file_where_it_fits_and_is_made_smaller_where_it_does_not() {
    let file = jpeg(400, 200);
    let lab = Lab::with("pictures-size", &[("a.jpg", &file)]);
    for edge in [None, Some(400), Some(1024)] {
        let whole = asked(&lab, BROWSER, edge, &[]);
        assert_eq!(whole.status, 200, "{edge:?}: {}", whole.text());
        assert_eq!(whole.body, file, "{edge:?}");
    }
    let small = asked(&lab, BROWSER, Some(100), &[]);
    shows(&small, "image/jpeg", (100, 50));
    shows(
        &asked(&lab, "image/webp", None, &[]),
        "image/webp",
        (400, 200),
    );

    let tag = small.header("etag").expect("a validator").to_owned();
    let again = asked(&lab, BROWSER, Some(100), &[("If-None-Match", &tag)]);
    assert_eq!((again.status, again.body.len()), (304, 0));
    let other = asked(&lab, BROWSER, Some(200), &[("If-None-Match", &tag)]);
    shows(&other, "image/jpeg", (200, 100));
}

#[test]
fn a_raw_is_the_picture_its_camera_made_and_one_without_says_so() {
    let lab = Lab::with("pictures-raw", &[("a.raf", &raw(&jpeg(320, 160)))]);
    shows(
        &asked(&lab, BROWSER, Some(2048), &[]),
        "image/jpeg",
        (320, 160),
    );
    shows(&asked(&lab, BROWSER, Some(64), &[]), "image/jpeg", (64, 32));
    let item = only(&lab, "kind:photo");
    let card = lab.get(&format!("/api/v1/items/{item}/artwork/thumb?edge=64"));
    shows(&card, "image/jpeg", (64, 32));
    let playback = lab.post(
        &format!("/api/v1/items/{item}/playback"),
        &json!({ "takes": [{ "format": "image/jpeg" }], "limits": { "max_edge": 64 } }),
    );
    let playback = playback.json();
    assert_eq!(playback["item"]["format"], "image/x-fuji-raf", "{playback}");
    assert_eq!(playback["choices"][0]["format"], "image/jpeg", "{playback}");

    let lab = Lab::with("pictures-raw-empty", &[("a.raf", &raw(b"no picture"))]);
    let refused = asked(&lab, BROWSER, Some(2048), &[]);
    assert_eq!(refused.status, 406, "{}", refused.text());
    let said = refused.json();
    assert_eq!(said["code"], "not_acceptable");
    let why = said["why"][0].as_str().expect("a reason");
    assert!(why.starts_with("Fujifilm raw (RAF)"), "{why}");
}
