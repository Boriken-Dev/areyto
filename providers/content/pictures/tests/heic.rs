//! HEIF pictures: what is read of their boxes, and how their tiles, decoded by a stand-in, come together.

extern crate alloc;

#[path = "support/heif.rs"]
mod heif;
mod support;
#[path = "support/tiles.rs"]
mod tiles;

use alloc::sync::Arc;
use core::sync::atomic::Ordering;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Map, Status};
use areyto_api::kinds::output::{Offers, OutputAsk, OutputItem, OutputTake, Wanted};
use areyto_api::shape::{self, Shape};
use areyto_api::testing::mocks::{MockLent, MockStream};
use areyto_api::testing::read_all;
use areyto_api::testing::suites::{self, OutputProbe};
use areyto_api::{ContentType as _, Output as _};
use areyto_content_pictures::{ID, PictureOutput, Pictures, format, kind};
use heif::{Heif, boxed, clap, icc, imir, irot, nclx, setup, tile};
use image::RgbImage;
use support::{BLUE, GREEN, RED, YELLOW, corners, shown};
use tiles::{Fault, Tiles};

fn item() -> OutputItem {
    OutputItem {
        id: "photo-1".to_string(),
        content_type: ID.to_string(),
        item_kind: kind::PHOTO.to_string(),
        format: Some(format::HEIC.to_string()),
        shape: Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
        ..OutputItem::default()
    }
}

/// An asker of PNG, whose colours are exact, at `edge`.
fn ask(edge: u32) -> OutputAsk {
    let mut limits = Map::new();
    limits.set("max_edge", edge);
    OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: "image/png".to_string(),
            limits: Map::new(),
        }],
        limits,
        ..OutputAsk::default()
    }
}

/// `bytes` on a node whose converter is `tiles`.
fn lent(bytes: Vec<u8>, tiles: &Tiles) -> MockLent {
    MockLent::new(bytes).with_step("tiles", Arc::new(tiles.clone()))
}

fn offers(lent: &MockLent, edge: u32) -> Result<Offers, ProviderError> {
    PictureOutput.offers(item(), ask(edge), lent.lend())
}

fn open(lent: &MockLent, key: &str) -> Result<Vec<u8>, ProviderError> {
    let wanted = Wanted {
        key: key.to_string(),
        unit: Some(0),
        ..Wanted::default()
    };
    let mut stream = PictureOutput.open(item(), wanted, lent.lend())?;
    read_all(&mut *stream)
}

/// What `lent` gives of its picture at `edge`.
fn given(lent: &MockLent, edge: u32) -> Result<Vec<u8>, ProviderError> {
    let answer = offers(lent, edge)?;
    let offer = answer.offers.first();
    open(
        lent,
        &offer
            .unwrap_or_else(|| panic!("no offer: {:?}", answer.why))
            .key,
    )
}

#[track_caller]
fn drawn(heif: &Heif, edge: u32) -> RgbImage {
    let lent = lent(heif.bytes(), &Tiles::default());
    shown(&given(&lent, edge).expect("a picture"))
}

fn quarters() -> Heif {
    Heif::grid(2, 2, &[RED, GREEN, BLUE, YELLOW])
}

/// Why `heif` is not drawn.
#[track_caller]
fn refused(heif: &Heif) -> String {
    let answer = offers(&lent(heif.bytes(), &Tiles::default()), 64).expect("an answer");
    assert!(answer.offers.is_empty(), "{:?}", answer.offers);
    answer.why.first().expect("a reason").clone()
}

#[test]
fn tiles_come_together_wherever_the_boxes_lie() {
    for (meta_last, grid_in_data) in [(false, false), (true, false), (false, true), (true, true)] {
        let heif = Heif {
            size: (120, 100),
            meta_last,
            grid_in_data,
            ..quarters()
        };
        for (edge, size) in [(4096, (120, 100)), (60, (60, 50)), (7, (7, 6))] {
            let picture = drawn(&heif, edge);
            assert_eq!(picture.dimensions(), size);
            assert_eq!(
                corners(&picture),
                "RGBY",
                "{meta_last} {grid_in_data} {edge}"
            );
        }
    }
}

#[test]
fn every_tile_of_a_larger_grid_is_in_its_place() {
    let colours: Vec<[u8; 3]> = (0..35u8).map(|n| [n * 7, 255 - n * 7, n * 3]).collect();
    let heif = Heif::grid(5, 7, &colours);
    for (edge, side) in [(4096, 64), (112, 16)] {
        let picture = drawn(&heif, edge);
        assert_eq!(picture.dimensions(), (7 * side, 5 * side));
        for (at, colour) in colours.iter().enumerate() {
            let (x, y) = (at as u32 % 7, at as u32 / 7);
            for (dx, dy) in [(0, 0), (side - 1, side - 1), (side / 2, side / 2)] {
                let got = picture.get_pixel(x * side + dx, y * side + dy).0;
                assert_eq!(got, *colour, "tile {at} at {edge}");
            }
        }
    }
}

#[test]
fn it_is_turned_mirrored_and_cropped_in_the_order_the_file_says() {
    for (said, size, wanted) in [
        (vec![irot(1)], (100, 120), "GYRB"),
        (vec![irot(2)], (120, 100), "YBGR"),
        (vec![irot(3)], (100, 120), "BRYG"),
        (vec![imir(0)], (120, 100), "BYRG"),
        (vec![imir(1)], (120, 100), "GRYB"),
        (vec![irot(1), imir(1)], (100, 120), "YGBR"),
        (vec![imir(1), irot(1)], (100, 120), "RBGY"),
        (vec![clap(40, 20, 40, 40)], (40, 20), "YYYY"),
        // Turned, the green tile is the top left one.
        (vec![irot(1), clap(20, 40, -40, -40)], (20, 40), "GGGG"),
        (vec![clap(40, 20, -40, 40), irot(3)], (20, 40), "BBBB"),
    ] {
        let heif = Heif {
            size: (120, 100),
            said,
            ..quarters()
        };
        let picture = drawn(&heif, 4096);
        assert_eq!(
            (picture.dimensions(), corners(&picture)),
            (size, wanted.to_string())
        );
        assert_eq!(corners(&drawn(&heif, 16)), wanted);
    }
}

#[test]
fn a_picture_coded_whole_and_tiles_set_up_apart_are_drawn() {
    let whole = Heif {
        grid: None,
        size: (64, 64),
        tiles: vec![tile(BLUE)],
        ..quarters()
    };
    assert_eq!(corners(&drawn(&whole, 4096)), "BBBB");
    let mut other = setup();
    other[1] = 2;
    let apart = Heif {
        later: Some((3, other)),
        ..quarters()
    };
    assert_eq!(corners(&drawn(&apart, 32)), "RGBY");
}

#[test]
fn a_small_picture_beside_it_is_used_alone_where_it_is_large_enough() {
    let heif = Heif {
        thumbnail: Some(((32, 32), tile(BLUE))),
        ..quarters()
    };
    for (heif, edge, wanted, decoded) in [
        (heif.clone(), 32, "BBBB", 1),
        (heif.clone(), 16, "BBBB", 1),
        (heif.clone(), 33, "RGBY", 4),
        // One of other proportions was cropped, or is of something else.
        (
            Heif {
                thumbnail: Some(((32, 20), tile(BLUE))),
                ..heif.clone()
            },
            16,
            "RGBY",
            4,
        ),
        // One that does not decode is as good as none.
        (
            Heif {
                thumbnail: Some(((32, 32), b"nothing".to_vec())),
                ..heif
            },
            16,
            "RGBY",
            4,
        ),
    ] {
        let tiles = Tiles::default();
        let picture = shown(&given(&lent(heif.bytes(), &tiles), edge).expect("a picture"));
        assert_eq!(corners(&picture), wanted, "{edge}");
        assert_eq!(tiles.decoded.load(Ordering::Relaxed), decoded, "{edge}");
    }
}

#[test]
fn a_node_with_no_converter_says_so_and_one_who_draws_the_file_is_given_it() {
    let lent = MockLent::new(quarters().bytes());
    let answer = offers(&lent, 64).expect("an answer");
    assert!(answer.offers.is_empty());
    assert!(!answer.original.expect("judged").played);
    assert!(
        answer.why[0].contains("no converter on this node"),
        "{:?}",
        answer.why
    );
    let mut stream = MockStream::new(quarters().bytes());
    let card = Pictures.thumbnail(&mut stream, 64).expect_err("none lent");
    assert_eq!(
        card.status,
        Status::GUATIAO_ERR_UNSUPPORTED,
        "its outputs are asked"
    );

    let takes = OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: format::HEIC.to_string(),
            limits: Map::new(),
        }],
        ..OutputAsk::default()
    };
    let answer = PictureOutput
        .offers(item(), takes, lent.lend())
        .expect("an answer");
    assert!(answer.original.expect("judged").played);
}

#[test]
fn a_decoder_that_is_busy_or_wrong_leaves_nothing_kept() {
    for (fault, status) in [
        (Fault::Busy, Status::GUATIAO_ERR_BUSY),
        (Fault::Loses, Status::GUATIAO_ERR_BAD_VALUE),
        (Fault::Swaps, Status::GUATIAO_ERR_BAD_VALUE),
        (Fault::Larger, Status::GUATIAO_ERR_BAD_VALUE),
    ] {
        let tiles = Tiles {
            fault,
            ..Tiles::default()
        };
        let lent = lent(quarters().bytes(), &tiles);
        assert_eq!(
            given(&lent, 64).expect_err("no picture").status,
            status,
            "{fault:?}"
        );
        assert!(lent.kept().is_empty(), "{fault:?}");
    }
}

#[test]
fn it_is_decoded_once_for_a_size() {
    let tiles = Tiles::default();
    let lent = lent(quarters().bytes(), &tiles);
    let first = given(&lent, 64).expect("a picture");
    assert_eq!(given(&lent, 64).expect("a picture"), first);
    assert_eq!(tiles.decoded.load(Ordering::Relaxed), 4);
}

#[test]
fn its_colours_are_kept_with_their_profile_or_turned_into_srgb() {
    let of = |said: Vec<Vec<u8>>| Heif {
        said,
        ..Heif::grid(2, 2, &[[200, 100, 100], [128; 3], [0; 3], [255; 3]])
    };
    let at = |picture: &RgbImage, x: u32, y: u32| picture.get_pixel(x, y).0;
    let plain = drawn(&of(vec![nclx(1, 13, 6)]), 128);
    assert_eq!(at(&plain, 0, 0), [200, 100, 100]);
    let wide = drawn(&of(vec![nclx(12, 13, 6)]), 128);
    let [r, g, b] = at(&wide, 0, 0);
    // The same red in Display P3 is a stronger one of sRGB.
    assert!(
        (208..=216).contains(&r) && (90..=98).contains(&g) && (92..=100).contains(&b),
        "{r} {g} {b}"
    );
    assert_eq!(at(&wide, 127, 0), [128; 3]);
    assert_eq!(at(&wide, 127, 127), [255; 3]);

    let mut profile = vec![7; 200];
    profile[16..20].copy_from_slice(b"RGB ");
    let heif = of(vec![nclx(12, 13, 6), icc(&profile)]);
    let bytes = given(&lent(heif.bytes(), &Tiles::default()), 128).expect("a picture");
    let mut decoder =
        image::codecs::png::PngDecoder::new(std::io::Cursor::new(&bytes)).expect("PNG");
    let kept = image::ImageDecoder::icc_profile(&mut decoder).expect("read");
    assert_eq!(kept, Some(profile));
    assert_eq!(at(&shown(&bytes), 0, 0), [200, 100, 100]);

    for transfer in [16, 18] {
        assert!(refused(&of(vec![nclx(9, transfer, 9)])).contains("HDR"));
    }
}

/// As phones write it: the picture itself says only its size and turn, its tiles and the small one the colours, and the
/// EXIF beside it repeats the turn.
#[test]
fn colours_said_of_the_tiles_alone_count_and_a_turn_said_twice_is_done_once() {
    let mut profile = vec![7; 200];
    profile[16..20].copy_from_slice(b"RGB ");
    let heif = Heif {
        size: (128, 96),
        meta_last: true,
        said: vec![irot(3)],
        said_of_tiles: vec![icc(&profile)],
        exif: Some(6),
        thumbnail: Some(((64, 48), tile(BLUE))),
        ..quarters()
    };
    for (edge, size, wanted, decoded) in [(128, (96, 128), "BRYG", 4), (64, (48, 64), "BBBB", 1)] {
        let tiles = Tiles::default();
        let bytes = given(&lent(heif.bytes(), &tiles), edge).expect("a picture");
        let picture = shown(&bytes);
        assert_eq!(picture.dimensions(), size);
        assert_eq!(corners(&picture), wanted);
        assert_eq!(tiles.decoded.load(Ordering::Relaxed), decoded);
        let mut decoder =
            image::codecs::png::PngDecoder::new(std::io::Cursor::new(&bytes)).expect("PNG");
        let kept = image::ImageDecoder::icc_profile(&mut decoder).expect("read");
        assert_eq!(kept.as_ref(), Some(&profile), "at {edge}");
    }
}

#[test]
fn light_alone_is_drawn_grey() {
    let tiles = Tiles {
        grey: true,
        ..Tiles::default()
    };
    let picture = shown(&given(&lent(quarters().bytes(), &tiles), 128).expect("a picture"));
    assert_eq!(picture.get_pixel(0, 0).0, [RED[0]; 3]);
}

#[test]
fn numbers_past_reason_are_refused_in_words() {
    for (heif, said) in [
        (
            Heif {
                size: (65535, 65535),
                ..quarters()
            },
            "more pixels",
        ),
        (
            Heif {
                size: (20000, 20000),
                ..quarters()
            },
            "do not cover",
        ),
        (
            Heif {
                size: (20000, 20000),
                tile: (65535, 65535),
                ..quarters()
            },
            "more pixels coded as one",
        ),
        (
            Heif {
                tile: (u32::MAX, u32::MAX),
                ..quarters()
            },
            "more pixels coded as one",
        ),
        (
            Heif {
                grid: Some((255, 255)),
                ..quarters()
            },
            "more tiles",
        ),
        (
            Heif {
                grid: Some((2, 3)),
                ..quarters()
            },
            "not as many",
        ),
        (
            Heif {
                off: 1 << 20,
                ..quarters()
            },
            "cut short",
        ),
        // A grid made of itself, and of what is not there.
        (
            Heif {
                refers: Some(vec![1; 4]),
                ..quarters()
            },
            "more than coded tiles",
        ),
        (
            Heif {
                refers: Some(vec![999; 4]),
                ..quarters()
            },
            "more than coded tiles",
        ),
        (
            Heif {
                said: vec![clap(400, 20, 0, 0)],
                ..quarters()
            },
            "outside",
        ),
        (
            Heif {
                said: vec![boxed(b"zzzz", &[])],
                ..quarters()
            },
            "zzzz",
        ),
    ] {
        let why = refused(&heif);
        assert!(why.contains(said), "{said}: {why}");
    }
}

/// The least and the most of a file there is to tell what a place of it does.
fn hurt(bytes: Vec<u8>) {
    let lent = lent(bytes, &Tiles::default());
    if let Ok(answer) = offers(&lent, 8)
        && let Some(offer) = answer.offers.first()
    {
        // Drawn or refused: neither a panic nor a wait.
        let _ = open(&lent, &offer.key);
    }
}

#[test]
fn a_file_cut_short_anywhere_is_refused() {
    for meta_last in [false, true] {
        let heif = Heif {
            thumbnail: Some(((32, 32), tile(BLUE))),
            said: vec![irot(1), nclx(12, 13, 6)],
            meta_last,
            ..quarters()
        };
        let bytes = heif.bytes();
        for length in 0..bytes.len() {
            match offers(&lent(bytes[..length].to_vec(), &Tiles::default()), 64) {
                Ok(answer) => assert!(answer.offers.is_empty(), "{length} of {}", bytes.len()),
                Err(why) => assert_eq!(why.status, Status::GUATIAO_ERR_BAD_VALUE, "{length}"),
            }
        }
    }
}

#[test]
fn a_file_with_any_byte_changed_is_drawn_or_refused() {
    let heif = Heif {
        thumbnail: Some(((32, 32), tile(BLUE))),
        said: vec![clap(100, 100, 1, 1), irot(1), nclx(12, 13, 6)],
        ..quarters()
    };
    let bytes = heif.bytes();
    for at in 0..bytes.len() {
        for change in [0x01, 0x80, 0xff] {
            let mut changed = bytes.clone();
            changed[at] ^= change;
            hurt(changed);
        }
    }
}

#[test]
fn passes_the_output_suite() {
    let probe = |lent: MockLent| OutputProbe {
        item: item(),
        ask: ask(32),
        lent,
    };
    suites::output(
        &PictureOutput,
        &[
            probe(lent(quarters().bytes(), &Tiles::default())),
            probe(MockLent::new(quarters().bytes())),
        ],
    )
    .assert_ok();
}
