//! HEIF pictures whose tiles are HEVC, decoded by FFmpeg's engine and drawn at a size.

#[path = "../../../providers/content/pictures/tests/support/heif.rs"]
mod heif;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use areyto_api::Output as _;
use areyto_api::guatiao::Map;
use areyto_api::kinds::output::{OutputAsk, OutputItem, OutputTake, Wanted};
use areyto_api::shape::{self, Shape};
use areyto_api::testing::mocks::MockLent;
use areyto_api::testing::read_all;
use areyto_content_pictures::{ID, PictureOutput, format, kind};
use cibucan_ffmpeg::{FfmpegConfig, FfmpegStep};
use heif::{Heif, icc, irot, nclx};
use image::{ImageDecoder as _, RgbImage};

/// What sets a decoder up for the tiles below: HEVC's Main profile, 4:2:0 of 8 bits.
const SETS: [&str; 3] = [
    "40010c02ffff01600000030080000003000003001e0000170240",
    "42010201600000030080000003000003001e0000a0208105c5e4932a804000000300400000030042",
    "4401c0608460a648",
];

/// The second of [`SETS`] saying full range and BT.601's colours, as a phone's do: FFmpeg names such a picture apart.
const SAYS_FULL_RANGE: &str =
    "42010201600000030080000003000003001e0000a0208105c5e4932a9b828302820000030002000003000210";

/// Tiles of 64 by 64, each of one colour in the numbers of BT.601's full range, as an encoder made them.
const TILES: [([u8; 3], &str); 4] = [
    ([220, 30, 30], "2601afe063429a7f6655fffeefbecbf152e73de0"),
    ([30, 200, 30], "2601afe063428f5217fffd63bfffedb6e73de0"),
    ([30, 30, 220], "2601afe063429a7faf2b7defe6dcfffe8ee73de0"),
    ([230, 220, 30], "2601afe063428f5fad157fffe760fb2eecd9cf78"),
];

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

/// `unit` with its length before it, as a HEIF file keeps it.
fn lengthed(unit: &[u8]) -> Vec<u8> {
    let length = u32::try_from(unit.len()).expect("small").to_be_bytes();
    [&length, unit].concat()
}

/// The `hvcC` box of the parameter sets `sets`: ISO/IEC 14496-15, 8.3.3.1.
fn setup(sets: &[Vec<u8>]) -> Vec<u8> {
    let of = |kind: u8| {
        sets.iter()
            .find(|set| set[0] >> 1 & 63 == kind)
            .expect("a parameter set")
    };
    // The profile and level are the twelve bytes after the first of the sequence's set, its escapes undone.
    let mut plain = Vec::new();
    for byte in &of(33)[3..] {
        if !(*byte == 3 && plain.ends_with(&[0, 0])) {
            plain.push(*byte);
        }
    }
    let mut setup = vec![1];
    setup.extend(&plain[..12]);
    setup.extend([0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0, 0, 0x0f, 3]);
    for kind in [32, 33, 34] {
        let set = of(kind);
        setup.extend([0x80 | kind, 0, 1]);
        setup.extend(u16::try_from(set.len()).expect("small").to_be_bytes());
        setup.extend(set);
    }
    setup
}

fn quarters() -> Heif {
    Heif {
        setup: setup(&SETS.map(hex)),
        tiles: TILES.iter().map(|(_, unit)| lengthed(&hex(unit))).collect(),
        said: vec![nclx(1, 13, 6)],
        ..Heif::grid(2, 2, &[])
    }
}

/// The engine on the processor alone: in this process, or in the tests' worker program.
fn engine(worker: bool) -> FfmpegStep {
    let program = env!("CARGO_BIN_EXE_areyto-ffmpeg-tests-worker");
    FfmpegStep::new(FfmpegConfig {
        hardware: "off".to_string(),
        mode: Some(if worker { "worker" } else { "library" }.to_string()),
        worker: worker.then(|| program.to_string()),
        ..FfmpegConfig::default()
    })
}

/// The picture of `file` in `format`, its longer side `edge`.
fn drawn(file: Vec<u8>, engine: FfmpegStep, format: &str, edge: u32) -> Vec<u8> {
    let item = OutputItem {
        id: "photo-1".to_string(),
        content_type: ID.to_string(),
        item_kind: kind::PHOTO.to_string(),
        format: Some(format::HEIC.to_string()),
        shape: Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
        ..OutputItem::default()
    };
    let mut limits = Map::new();
    limits.set("max_edge", edge);
    let ask = OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: format.to_string(),
            limits: Map::new(),
        }],
        limits,
        ..OutputAsk::default()
    };
    let lent = MockLent::new(file).with_step("ffmpeg", Arc::new(engine));
    let offers = PictureOutput
        .offers(item.clone(), ask, lent.lend())
        .expect("offers");
    let offer = offers.offers.first();
    let wanted = Wanted {
        key: offer
            .unwrap_or_else(|| panic!("{:?}", offers.why))
            .key
            .clone(),
        unit: Some(0),
        ..Wanted::default()
    };
    let mut stream = PictureOutput
        .open(item, wanted, lent.lend())
        .expect("a picture");
    read_all(&mut *stream).expect("read")
}

fn pixels(picture: &[u8]) -> RgbImage {
    image::load_from_memory(picture)
        .expect("a picture")
        .to_rgb8()
}

#[test]
fn hevc_tiles_are_drawn_in_their_colours_and_places() {
    let [red, green, blue, yellow] = TILES.map(|(colour, _)| colour);
    let turned = Heif {
        said: vec![irot(1), nclx(1, 13, 6)],
        size: (128, 100),
        meta_last: true,
        ..quarters()
    };
    for (heif, worker, edge, size, wanted) in [
        (
            quarters(),
            false,
            128,
            (128, 128),
            [red, green, blue, yellow],
        ),
        (quarters(), true, 40, (40, 40), [red, green, blue, yellow]),
        (turned, false, 64, (50, 64), [green, yellow, red, blue]),
    ] {
        let picture = pixels(&drawn(heif.bytes(), engine(worker), "image/png", edge));
        assert_eq!(picture.dimensions(), size);
        for ((x, y), wanted) in [(1, 1), (3, 1), (1, 3), (3, 3)].into_iter().zip(wanted) {
            let got = picture.get_pixel(size.0 * x / 4, size.1 * y / 4).0;
            let near = got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 4);
            assert!(near, "{x} {y} at {edge}: {got:?} for {wanted:?}");
        }
    }
}

#[test]
fn tiles_that_say_full_range_themselves_are_drawn_in_their_colours() {
    let [first, _, last] = SETS;
    for worker in [false, true] {
        let heif = Heif {
            setup: setup(&[first, SAYS_FULL_RANGE, last].map(hex)),
            said: Vec::new(),
            ..quarters()
        };
        let picture = pixels(&drawn(heif.bytes(), engine(worker), "image/png", 128));
        for ((x, y), (wanted, _)) in [(32, 32), (96, 32), (32, 96), (96, 96)]
            .into_iter()
            .zip(TILES)
        {
            let got = picture.get_pixel(x, y).0;
            let near = got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 4);
            assert!(near, "{x} {y}: {got:?} for {wanted:?}");
        }
    }
}

/// A camera's file names its colours by a profile alone, and its tiles say nothing of theirs.
#[test]
fn tiles_that_say_no_colours_are_read_in_full_range_and_a_profile_is_kept() {
    let mut profile = vec![7; 200];
    profile[16..20].copy_from_slice(b"RGB ");
    for kept in [Some(profile), None] {
        let heif = Heif {
            said: Vec::new(),
            said_of_tiles: kept.iter().map(|profile| icc(profile)).collect(),
            ..quarters()
        };
        let made = drawn(heif.bytes(), engine(false), "image/png", 128);
        let mut file =
            image::codecs::png::PngDecoder::new(std::io::Cursor::new(&made)).expect("a PNG");
        assert_eq!(file.icc_profile().expect("read"), kept);
        let picture = pixels(&made);
        for ((x, y), (wanted, _)) in [(32, 32), (96, 32), (32, 96), (96, 96)]
            .into_iter()
            .zip(TILES)
        {
            let got = picture.get_pixel(x, y).0;
            let near = got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 4);
            assert!(near, "{x} {y}: {got:?} for {wanted:?}");
        }
    }
}

#[test]
fn tiles_that_are_not_hevc_are_refused_in_words() {
    let mut heif = quarters();
    heif.tiles[2] = lengthed(&[0x26, 1, 0xff, 0xff, 0xff, 0xff]);
    let item = MockLent::new(heif.bytes()).with_step("ffmpeg", Arc::new(engine(false)));
    let wanted = Wanted {
        key: "png-128".to_string(),
        unit: Some(0),
        ..Wanted::default()
    };
    let photo = OutputItem {
        content_type: ID.to_string(),
        format: Some(format::HEIC.to_string()),
        shape: Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
        ..OutputItem::default()
    };
    let why = PictureOutput
        .open(photo, wanted, item.lend())
        .expect_err("a broken tile");
    assert!(why.message().contains("HEIC"), "{why}");
    assert!(item.kept().is_empty());
}

/// The parts of what an encoder wrote, by their marks.
fn units(stream: &[u8]) -> Vec<Vec<u8>> {
    let marks: Vec<usize> = (0..stream.len().saturating_sub(2))
        .filter(|at| stream[*at..].starts_with(&[0, 0, 1]))
        .collect();
    let ends = marks.iter().skip(1).copied().chain([stream.len()]);
    marks
        .iter()
        .zip(ends)
        .map(|(at, end)| {
            let mut unit = stream[at + 3..end].to_vec();
            while unit.last() == Some(&0) {
                unit.pop();
            }
            unit
        })
        .collect()
}

/// `count` pictures of `side` by `side`, each with light, shade and grain, coded each by itself.
fn encoded(side: u32, count: u32) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    use ffmpeg_next::format::Pixel;
    use ffmpeg_next::{Dictionary, codec, encoder, frame};

    let codec = encoder::find_by_name("libkvazaar").expect("an encoder of HEVC");
    let mut video = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
        .expect("an encoder");
    video.set_width(side);
    video.set_height(side);
    video.set_format(Pixel::YUV420P);
    video.set_time_base((1, 25));
    let mut options = Dictionary::new();
    options.set("kvazaar-params", "preset=ultrafast,period=1,qp=23");
    let mut encoder = video.open_with(options).expect("opened");
    let (mut sets, mut tiles) = (Vec::new(), Vec::new());
    let mut take = |encoder: &mut encoder::Video| {
        let mut packet = codec::packet::Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            let mut tile = Vec::new();
            for unit in units(packet.data().expect("bytes")) {
                match unit[0] >> 1 & 63 {
                    32..=34 if sets.len() < 3 => sets.push(unit),
                    0..32 => tile.extend(lengthed(&unit)),
                    _ => {}
                }
            }
            tiles.push(tile);
        }
    };
    let mut seed = 1u32;
    for number in 0..count {
        let mut picture = frame::Video::new(Pixel::YUV420P, side, side);
        for plane in 0..3 {
            let stride = picture.stride(plane);
            for (y, row) in picture.data_mut(plane).chunks_mut(stride).enumerate() {
                for (x, sample) in row.iter_mut().enumerate() {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let shade = 60 + (x + y + number as usize * 11) / 8 % 120;
                    *sample = (shade as u32 + seed % 9) as u8;
                }
            }
        }
        picture.set_pts(Some(number.into()));
        encoder.send_frame(&picture).expect("taken");
        take(&mut encoder);
    }
    encoder.send_eof().expect("ended");
    take(&mut encoder);
    (sets, tiles)
}

/// The memory this process holds, and what those it started hold together, in bytes.
fn held(system: &mut sysinfo::System) -> [u64; 2] {
    let me = sysinfo::get_current_pid().expect("this process");
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let of = |own: bool| {
        system
            .processes()
            .values()
            .filter(|process| match own {
                true => process.pid() == me,
                false => process.parent() == Some(me),
            })
            .map(sysinfo::Process::memory)
            .sum()
    };
    [of(true), of(false)]
}

/// Draws the picture in `file` twice, each time from the start, and says how long it took and what was held at most.
fn measured(file: &[u8], worker: bool, edge: u32) {
    let before = held(&mut sysinfo::System::new())[0];
    let (most, done) = ([0, 0].map(AtomicU64::new), AtomicBool::new(false));
    let (took, size) = std::thread::scope(|threads| {
        threads.spawn(|| {
            let mut system = sysinfo::System::new();
            while !done.load(Ordering::Relaxed) {
                for (most, now) in most.iter().zip(held(&mut system)) {
                    most.fetch_max(now, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut size = 0;
        let took = [(); 2].map(|()| {
            let started = Instant::now();
            size = drawn(file.to_vec(), engine(worker), "image/jpeg", edge).len();
            started.elapsed().as_secs_f64()
        });
        done.store(true, Ordering::Relaxed);
        (took, size)
    });
    let [own, of_worker] = most.map(|most| most.into_inner() / 1_000_000);
    println!(
        "16320 by 12240 in 768 tiles, {} MB, at {edge}, the engine in {}: {:.2} s, then {:.2} s; at most {own} MB held \
         here ({} MB before), {of_worker} MB in the worker; {} kB given",
        file.len() / 1_000_000,
        if worker { "its worker" } else { "this process" },
        took[0],
        took[1],
        before / 1_000_000,
        size / 1000,
    );
}

/// What a process of the measures is told to measure: whether the engine has a worker, the edge, and the file.
const MEASURED: &str = "AREYTO_TEST_MEASURED";

#[test]
#[ignore = "measures: cargo test --release --manifest-path testing/ffmpeg/Cargo.toml --test pictures -- --ignored --nocapture; needs FFmpeg built with libkvazaar"]
fn measure() {
    if let Ok(told) = std::env::var(MEASURED) {
        let mut told = told.splitn(3, ' ');
        let mut next = || told.next().expect("what to measure");
        let (worker, edge, path) = (next() == "worker", next(), next());
        let file = std::fs::read(path).expect("the file");
        measured(&file, worker, edge.parse().expect("an edge"));
        return;
    }
    ffmpeg_next::init().expect("the libraries");
    let (sets, tiles) = encoded(512, 768);
    assert_eq!(tiles.len(), 768);
    let heif = Heif {
        size: (16320, 12240),
        tile: (512, 512),
        setup: setup(&sets),
        tiles,
        said: vec![irot(3), nclx(12, 13, 6)],
        meta_last: true,
        ..Heif::grid(24, 32, &[])
    };
    let path = std::env::temp_dir().join(format!("areyto-measured-{}.heic", std::process::id()));
    std::fs::write(&path, heif.bytes()).expect("written");
    // Each in a process of its own, so that none is told by what another left behind.
    let this = std::env::current_exe().expect("this program");
    let ran = [
        ("library", 2048),
        ("worker", 2048),
        ("library", 4096),
        ("worker", 4096),
    ]
    .map(|(engine, edge)| {
        std::process::Command::new(&this)
            .args(["measure", "--exact", "--ignored", "--nocapture"])
            .env(MEASURED, format!("{engine} {edge} {}", path.display()))
            .status()
    });
    std::fs::remove_file(&path).expect("removed");
    for status in ran {
        assert!(status.expect("started").success());
    }
}
