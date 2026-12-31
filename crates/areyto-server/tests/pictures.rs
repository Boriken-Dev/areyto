//! A picture asked at a size by its item's own address: the file itself where it fits, else one made of it.

extern crate alloc;

#[path = "../../../providers/content/pictures/tests/support/heif.rs"]
mod heif;
mod support;
#[path = "../../../providers/content/pictures/tests/support/tiles.rs"]
mod tiles;

use core::sync::atomic::Ordering;
use core::time::Duration;
use std::io::Cursor;
use std::sync::LazyLock;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_server::config::Convert;
use areyto_server::plugins::PluginHost;
use cibucan::{Edges, Open, Run, Signal, Step};
use heif::Heif;
use serde_json::json;
use support::{Answer, Lab};
use tiles::Tiles;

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

/// A converter that decodes the tiles these tests make, one for each test that counts what it did.
macro_rules! decoder {
    ($name:ident, $tiles:expr) => {
        mod $name {
            use super::*;

            pub static TILES: LazyLock<Tiles> = LazyLock::new(|| $tiles);

            #[derive(Default, Provider)]
            #[provider(Step, crate = ::areyto_api::guatiao, id = "test_tiles", name = "Tiles")]
            pub struct Decoder;

            impl Step for Decoder {
                fn edges(&self) -> Result<Edges, ProviderError> {
                    TILES.edges()
                }

                fn open(
                    &self,
                    open: Open,
                    wake: Object<dyn Signal>,
                ) -> Result<Object<dyn Run>, ProviderError> {
                    TILES.open(open, wake)
                }
            }

            mod linked {
                use super::Decoder;

                areyto_api::guatiao::local_providers!(
                    id = "areyto-picture-tests",
                    version = "0.0.0",
                    providers = [Decoder]
                );
            }

            pub fn link(host: &mut PluginHost) {
                host.register_local("picture-tests", linked::library)
                    .expect("linked");
            }

            pub fn decoded() -> usize {
                TILES.decoded.load(Ordering::SeqCst)
            }
        }
    };
}

decoder!(one, Tiles::default());
decoder!(small, Tiles::default());
decoder!(
    many,
    Tiles {
        rest: Duration::from_millis(40),
        ..Tiles::default()
    }
);

#[test]
fn a_picture_only_a_converter_decodes_is_shown_and_has_a_card() {
    let file = Heif::grid(2, 2, &[[200, 0, 0], [0, 200, 0], [0, 0, 200], [200; 3]]).bytes();
    let lab = Lab::converting("pictures-tiles", Convert::default(), one::link);
    lab.library(&[("a.heic", &file)]);
    lab.scan();
    // What the scan's enrichers had made of it.
    let scanned = one::decoded();
    shows(
        &asked(&lab, BROWSER, Some(100), &[]),
        "image/jpeg",
        (100, 100),
    );
    assert_eq!(one::decoded() - scanned, 4);
    shows(
        &asked(&lab, BROWSER, Some(100), &[]),
        "image/jpeg",
        (100, 100),
    );
    assert_eq!(one::decoded() - scanned, 4, "made once");

    let item = only(&lab, "kind:photo");
    let detail = lab.get(&format!("/api/v1/items/{item}")).json();
    assert_eq!(detail["item"]["art"], json!(["thumb"]), "{detail}");
    let card = format!("/api/v1/items/{item}/artwork/thumb?edge=64");
    shows(&lab.get(&card), "image/jpeg", (64, 64));
    shows(&lab.get(&card), "image/jpeg", (64, 64));
    assert_eq!(one::decoded() - scanned, 8, "made once");
}

#[test]
fn a_card_is_made_of_the_small_picture_inside_however_large_it_is_asked() {
    let file = Heif {
        size: (4096, 4096),
        tile: (2048, 2048),
        thumbnail: Some(((512, 512), heif::tile([0, 0, 200]))),
        ..Heif::grid(2, 2, &[[200, 0, 0]; 4])
    };
    let lab = Lab::converting("pictures-small", Convert::default(), small::link);
    lab.library(&[("a.heic", &file.bytes())]);
    lab.scan();
    let item = only(&lab, "kind:photo");
    let scanned = small::decoded();
    for (edge, side, decoded) in [(256, 256, 1), (512, 512, 2), (2048, 512, 2)] {
        let card = lab.get(&format!("/api/v1/items/{item}/artwork/thumb?edge={edge}"));
        shows(&card, "image/jpeg", (side, side));
        assert_eq!(
            small::decoded() - scanned,
            decoded,
            "{edge}: one decoded for each, and one kept"
        );
    }
}

#[test]
fn many_cards_asked_at_once_wait_their_turn_at_the_converter() {
    const CARDS: u8 = 24;
    /// The most pictures the server makes at once.
    const TURNS: usize = 4;
    let lab = Lab::converting(
        "pictures-many",
        // Places enough, so that what holds them back is the turns at drawing.
        Convert {
            at_once: Some(u32::from(CARDS)),
            ..Convert::default()
        },
        many::link,
    );
    let files: Vec<(String, Vec<u8>)> = (0..CARDS)
        .map(|n| {
            (
                format!("{n}.heic"),
                Heif::grid(1, 1, &[[n * 10, 0, 90]]).bytes(),
            )
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    lab.library(&files);
    lab.scan();
    let items = lab.ids("kind:photo");
    assert_eq!(items.len(), usize::from(CARDS));
    let scanned = many::decoded();
    std::thread::scope(|threads| {
        for item in &items {
            let card = format!(
                "/api/v1/items/{}/artwork/thumb?edge=64",
                support::item_ref(item)
            );
            let lab = &lab;
            threads.spawn(move || shows(&lab.get(&card), "image/jpeg", (64, 64)));
        }
    });
    assert_eq!(many::decoded() - scanned, usize::from(CARDS));
    let most = many::TILES.most.load(Ordering::SeqCst);
    assert!(most <= TURNS, "{most} at once");
}

#[test]
fn without_a_converter_it_says_so_and_its_card_waits_for_one() {
    let file = Heif::grid(1, 1, &[[200, 0, 0]]).bytes();
    let lab = Lab::with("pictures-no-tiles", &[("a.heic", &file)]);
    let refused = asked(&lab, BROWSER, Some(100), &[]);
    assert_eq!(refused.status, 406, "{}", refused.text());
    let said = refused.json();
    let why = said["why"][0].as_str().expect("a reason");
    assert!(why.contains("no converter on this node"), "{why}");
    let item = only(&lab, "kind:photo");
    let card = lab.get(&format!("/api/v1/items/{item}/artwork/thumb?edge=64"));
    assert_eq!(card.status, 404, "{}", card.text());
    let detail = lab.get(&format!("/api/v1/items/{item}")).json();
    assert_eq!(
        detail["item"]["art"],
        json!(["thumb"]),
        "not given up on: {detail}"
    );
}
