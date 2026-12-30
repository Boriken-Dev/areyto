//! Pictures the tests make: solid quarters told apart by colour, and raws with JPEGs inside.
#![allow(dead_code, reason = "each test file uses its own of these")]

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

pub const RED: [u8; 3] = [220, 30, 30];
pub const GREEN: [u8; 3] = [30, 200, 30];
pub const BLUE: [u8; 3] = [30, 30, 220];
pub const YELLOW: [u8; 3] = [230, 220, 30];

/// A picture whose quarters are, from the top left by rows, red, green, blue and yellow.
pub fn quarters(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        Rgb(match (x * 2 < width, y * 2 < height) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => YELLOW,
        })
    }))
}

pub fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut out), format)
        .expect("a picture");
    out
}

pub fn jpeg(width: u32, height: u32) -> Vec<u8> {
    encoded(&quarters(width, height), ImageFormat::Jpeg)
}

/// `jpeg` with an EXIF segment that says it is to be turned by `turn`.
pub fn turned(jpeg: &[u8], turn: u8) -> Vec<u8> {
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend_from_slice(&[turn, 0, 0, 0, 0, 0, 0, 0]);
    let length = u16::try_from(exif.len() + 2).expect("a small segment");
    let mut out = vec![0xff, 0xd8, 0xff, 0xe1];
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&exif);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// The picture in `bytes` with the turn its file says done to it, as a browser shows it.
pub fn shown(bytes: &[u8]) -> RgbImage {
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("read")
        .into_decoder()
        .expect("a picture");
    let turn = image::ImageDecoder::orientation(&mut decoder).expect("a turn");
    let mut picture = DynamicImage::from_decoder(decoder).expect("decoded");
    picture.apply_orientation(turn);
    picture.to_rgb8()
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40)
}

/// The names of the four corners' colours, from the top left by rows.
pub fn corners(picture: &RgbImage) -> String {
    let (w, h) = picture.dimensions();
    [(1, 1), (3, 1), (1, 3), (3, 3)]
        .into_iter()
        .map(|(x, y)| {
            let at = picture.get_pixel(w * x / 4, h * y / 4).0;
            [(RED, 'R'), (GREEN, 'G'), (BLUE, 'B'), (YELLOW, 'Y')]
                .into_iter()
                .find(|(colour, _)| near(at, *colour))
                .map_or('?', |(_, name)| name)
        })
        .collect()
}

/// One tag of a directory made here.
#[derive(Clone)]
pub enum Tag {
    Short(u16, u16),
    Long(u16, u32),
    Text(u16, &'static str),
    /// Where the blob of this number is, and how long it is: a pair of tags.
    Blob(u16, u16, usize),
    /// The directories, by their number among all, that a tag names.
    Directories(u16, Vec<usize>),
}

/// A TIFF whose first `chained` directories follow one another, with `blobs` after them.
pub fn tiff(big: bool, directories: &[Vec<Tag>], chained: usize, blobs: &[Vec<u8>]) -> Vec<u8> {
    let short = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let count = |tags: &[Tag]| {
        tags.iter()
            .map(|t| if matches!(t, Tag::Blob(..)) { 2 } else { 1 })
            .sum::<usize>()
    };
    // Each directory has room after it for what its tags are too long for.
    let room = 64;
    let mut starts = Vec::new();
    let mut at = 8;
    for tags in directories {
        starts.push(at);
        at += 2 + count(tags) * 12 + 4 + room;
    }
    let mut places = Vec::new();
    for blob in blobs {
        places.push(at);
        at += blob.len();
    }
    let u32_of = |v: usize| u32::try_from(v).expect("a small file");
    let mut out = if big {
        b"MM\0*".to_vec()
    } else {
        b"II*\0".to_vec()
    };
    out.extend(long(8));
    for (index, tags) in directories.iter().enumerate() {
        let after = starts[index] + 2 + count(tags) * 12 + 4;
        let mut beyond: Vec<u8> = Vec::new();
        out.extend(short(u16::try_from(count(tags)).expect("few tags")));
        let mut entry = |out: &mut Vec<u8>, tag: u16, kind: u16, count: usize, value: &[u8]| {
            out.extend(short(tag));
            out.extend(short(kind));
            out.extend(long(u32_of(count)));
            if value.len() <= 4 {
                out.extend(value);
                out.extend(vec![0; 4 - value.len()]);
            } else {
                out.extend(long(u32_of(after + beyond.len())));
                beyond.extend(value);
            }
        };
        for tag in tags {
            match tag {
                Tag::Short(tag, value) => entry(&mut out, *tag, 3, 1, &short(*value)),
                Tag::Long(tag, value) => entry(&mut out, *tag, 4, 1, &long(*value)),
                Tag::Text(tag, text) => {
                    let text = [text.as_bytes(), b"\0"].concat();
                    entry(&mut out, *tag, 2, text.len(), &text);
                }
                Tag::Blob(offset, length, blob) => {
                    entry(&mut out, *offset, 4, 1, &long(u32_of(places[*blob])));
                    entry(&mut out, *length, 4, 1, &long(u32_of(blobs[*blob].len())));
                }
                Tag::Directories(tag, numbers) => {
                    let all: Vec<u8> = numbers
                        .iter()
                        .flat_map(|n| long(u32_of(starts[*n])))
                        .collect();
                    entry(&mut out, *tag, 4, numbers.len(), &all);
                }
            }
        }
        let next = if index + 1 < chained {
            starts[index + 1]
        } else {
            0
        };
        out.extend(long(u32_of(next)));
        assert!(beyond.len() <= room, "room for a directory's long values");
        beyond.resize(room, 0);
        out.extend(beyond);
    }
    for blob in blobs {
        out.extend(blob);
    }
    out
}

/// A raw as Sony's cameras lay one out: a preview in the first directory, a thumbnail in the second, and the sensor's
/// data in one the first names. `turn` is the Orientation of the raw, where it says one.
pub fn raw(big: bool, turn: Option<u16>, preview: &[u8], thumbnail: &[u8]) -> Vec<u8> {
    let mut first = vec![Tag::Short(0x0103, 6), Tag::Text(0x010f, "SONY")];
    first.extend(turn.map(|turn| Tag::Short(0x0112, turn)));
    first.push(Tag::Directories(0x014a, vec![2]));
    first.push(Tag::Blob(0x0201, 0x0202, 0));
    let second = vec![Tag::Short(0x0103, 6), Tag::Blob(0x0201, 0x0202, 1)];
    let sensor = vec![
        Tag::Short(0x0103, 32767),
        Tag::Short(0x0106, 32803),
        Tag::Blob(0x0111, 0x0117, 2),
    ];
    let blobs = [preview.to_vec(), thumbnail.to_vec(), vec![0x5a; 400]];
    tiff(big, &[first, second, sensor], 2, &blobs)
}
