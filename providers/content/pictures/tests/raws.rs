//! Camera raws and TIFFs told apart, and the picture a raw's camera left inside, from files made here.

mod support;

use areyto_api::ContentType as _;
use areyto_api::guatiao::{Bytes, Status};
use areyto_api::kinds::content_type::{Probe, UnitAsk};
use areyto_api::testing::mocks::MockStream;
use areyto_content_pictures::{Pictures, format, kind, sniff};
use image::ImageFormat;
use support::{Tag, corners, encoded, jpeg, quarters, raw, shown, tiff, turned};

fn recognised(name: &str, bytes: &[u8]) -> Option<String> {
    let probe = Probe {
        name: name.to_string(),
        key: name.to_string(),
        size: Some(bytes.len() as u64),
        head: Some(Bytes::from(bytes[..bytes.len().min(4096)].to_vec())),
        ..Probe::default()
    };
    Pictures.recognise(probe).expect("recognised").format
}

fn unit(bytes: &[u8], ask: UnitAsk) -> areyto_api::kinds::content_type::Unit {
    let mut stream = MockStream::new(bytes.to_vec());
    Pictures
        .unit(kind::PHOTO.to_string(), &mut stream, ask)
        .expect("a unit")
}

fn a_true_tiff() -> Vec<u8> {
    encoded(&quarters(80, 40), ImageFormat::Tiff)
}

#[test]
fn a_raw_is_named_by_its_own_marks_first_and_its_name_second() {
    for big in [false, true] {
        let sony = raw(big, Some(1), &jpeg(64, 48), &jpeg(16, 12));
        assert_eq!(sniff(&sony), Some(format::ARW), "big: {big}");
        assert_eq!(recognised("a.nef", &sony).as_deref(), Some(format::ARW));

        let dng = tiff(big, &[vec![Tag::Long(0xc612, 0x0104)]], 1, &[]);
        assert_eq!(recognised("a.tif", &dng).as_deref(), Some(format::DNG));

        let sensor = tiff(big, &[vec![Tag::Short(0x0106, 32803)]], 1, &[]);
        assert_eq!(recognised("a.bin", &sensor).as_deref(), Some(format::RAW));
        assert_eq!(recognised("a.PEF", &sensor).as_deref(), Some(format::PEF));

        let unmarked = tiff(big, &[vec![Tag::Text(0x010f, "SONY")]], 1, &[]);
        assert_eq!(recognised("a.arw", &unmarked).as_deref(), Some(format::ARW));
        assert_eq!(
            recognised("a.tif", &unmarked).as_deref(),
            Some(format::TIFF)
        );
    }
    assert_eq!(sniff(b"FUJIFILMCCD-RAW 0201"), Some(format::RAF));
    assert_eq!(sniff(b"IIU\0\x18\0\0\0"), Some(format::RW2));
    assert_eq!(sniff(b"IIRO\x08\0\0\0"), Some(format::ORF));
    assert_eq!(sniff(b"MMOR\0\0\0\x08"), Some(format::ORF));
    assert_eq!(sniff(b"\0\0\0\x18ftypcrx "), Some(format::CR3));
    assert_eq!(sniff(b"II*\0\x10\0\0\0CR"), Some(format::CR2));
}

#[test]
fn a_true_tiff_stays_one_and_is_drawn() {
    let tiff = a_true_tiff();
    assert_eq!(recognised("scan.tif", &tiff).as_deref(), Some(format::TIFF));
    let unit = unit(
        &tiff,
        UnitAsk {
            edge: Some(40),
            takes: vec!["image/png".to_string()],
            ..UnitAsk::default()
        },
    );
    let drawn = shown(unit.bytes.as_ref());
    assert_eq!(
        (drawn.dimensions(), corners(&drawn).as_str()),
        ((40, 20), "RGBY")
    );
    let thumb = Pictures
        .thumbnail(&mut MockStream::new(tiff), 20)
        .expect("a thumbnail");
    assert_eq!(shown(thumb.bytes.as_ref()).dimensions(), (20, 10));
}

#[test]
fn a_raw_is_given_as_the_largest_jpeg_inside_in_both_byte_orders() {
    let (preview, small) = (jpeg(320, 200), jpeg(32, 20));
    for big in [false, true] {
        for (a, b) in [(&preview, &small), (&small, &preview)] {
            let bytes = raw(big, Some(1), a, b);
            let whole = unit(&bytes, UnitAsk::default());
            assert_eq!(whole.format, "image/jpeg");
            assert_eq!(
                whole.bytes.as_ref(),
                preview.as_slice(),
                "as the camera wrote it"
            );
            assert_eq!((whole.width, whole.height), (Some(320), Some(200)));
            let thumb = Pictures
                .thumbnail(&mut MockStream::new(bytes), 100)
                .expect("a thumbnail");
            assert_eq!(shown(thumb.bytes.as_ref()).dimensions(), (100, 63));
        }
    }
}

#[test]
fn a_raw_is_turned_once_whichever_of_the_two_says_so() {
    let plain = jpeg(160, 80);
    // Turned a quarter clockwise, the bottom left comes to the top left.
    let upright = "BRYG";
    for (name, turn, inner) in [
        ("the raw alone", Some(6), plain.clone()),
        ("the JPEG alone", None, turned(&plain, 6)),
        ("both, the same", Some(6), turned(&plain, 6)),
        ("both, the raw's own", Some(6), turned(&plain, 3)),
        (
            "the raw's, over one that says none",
            Some(6),
            turned(&plain, 1),
        ),
    ] {
        let bytes = raw(false, turn, &inner, &jpeg(16, 8));
        for edge in [None, Some(80)] {
            let given = unit(
                &bytes,
                UnitAsk {
                    edge,
                    ..UnitAsk::default()
                },
            );
            let drawn = shown(given.bytes.as_ref());
            assert_eq!(corners(&drawn), upright, "{name}, {edge:?}");
            let size = if edge.is_some() { (40, 80) } else { (80, 160) };
            assert_eq!(drawn.dimensions(), size, "{name}, {edge:?}");
            assert_eq!((given.width, given.height), (Some(size.0), Some(size.1)));
        }
    }
    let upright_raw = raw(false, Some(1), &turned(&plain, 6), &jpeg(16, 8));
    let given = unit(&upright_raw, UnitAsk::default());
    assert_eq!(corners(&shown(given.bytes.as_ref())), "RGBY");
}

#[test]
fn a_raw_with_no_jpeg_inside_says_so() {
    let bytes = raw(false, Some(1), b"no picture", b"nor this");
    for refused in [
        Pictures
            .thumbnail(&mut MockStream::new(bytes.clone()), 64)
            .expect_err("nothing to draw"),
        Pictures
            .unit(
                kind::PHOTO.to_string(),
                &mut MockStream::new(bytes.clone()),
                UnitAsk::default(),
            )
            .expect_err("nothing to give"),
    ] {
        assert_eq!(refused.status, Status::GUATIAO_ERR_UNSUPPORTED);
        assert!(refused.message().contains("Sony raw (ARW)"), "{refused}");
        assert!(
            refused.message().contains("no finished picture"),
            "{refused}"
        );
    }
}

#[test]
fn hostile_directories_end_and_hold_nothing() {
    // A directory that follows itself, and one that names itself.
    let mut looped = tiff(false, &[vec![Tag::Directories(0x014a, vec![0])]], 1, &[]);
    let next = 8 + 2 + 12;
    looped[next..next + 4].copy_from_slice(&8u32.to_le_bytes());
    // A JPEG past the end, one longer than the file, and a count of tags past the end.
    let past = tiff(
        false,
        &[vec![
            Tag::Short(0x0106, 32803),
            Tag::Long(0x0201, u32::MAX),
            Tag::Long(0x0202, u32::MAX),
        ]],
        1,
        &[],
    );
    let mut many = tiff(false, &[vec![Tag::Short(0x0106, 32803)]], 1, &[]);
    many[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
    for (name, bytes) in [("looped", looped), ("past", past), ("many", many)] {
        assert!(
            Pictures.thumbnail(&mut MockStream::new(bytes), 64).is_err(),
            "{name}"
        );
    }
}

#[test]
fn a_raw_cut_short_anywhere_answers() {
    let bytes = raw(true, Some(6), &jpeg(64, 48), &jpeg(16, 12));
    for end in 0..bytes.len() {
        let mut stream = MockStream::new(bytes[..end].to_vec());
        // Its answer may be the smaller JPEG or an error; it is one of them.
        let _ = Pictures.thumbnail(&mut stream, 32);
    }
}

#[test]
fn a_fujifilm_raw_gives_the_jpeg_it_points_to_and_what_that_says() {
    let inner = turned(&jpeg(160, 80), 6);
    let mut bytes = b"FUJIFILMCCD-RAW ".to_vec();
    bytes.resize(84, 0);
    bytes.extend(92u32.to_be_bytes());
    bytes.extend(u32::try_from(inner.len()).expect("small").to_be_bytes());
    bytes.extend(&inner);
    let given = unit(&bytes, UnitAsk::default());
    assert_eq!(given.bytes.as_ref(), inner.as_slice());
    assert_eq!((given.width, given.height), (Some(80), Some(160)));
    assert!(Pictures.probe(&mut MockStream::new(bytes)).is_ok());
}
