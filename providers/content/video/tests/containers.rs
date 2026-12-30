//! MPEG program streams and AVI, from files made here: their tracks and lengths, a reading begun in the middle, the
//! ways they are offered converted, and files made to mislead.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{Cursor, Read, Seek, SeekFrom};

use areyto_api::cibucan::outlet::OutletInfo;
use areyto_api::cibucan::{Open, Run, Signal};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, FromValue, Map, Status};
use areyto_api::kinds::content_type::{Probe, Probed};
use areyto_api::kinds::output::{Engine, Lent, Offers, Output, OutputAsk, OutputItem, OutputTake};
use areyto_api::shape::{Shape, Track, detail};
use areyto_api::testing::mocks::{MockLent, MockStream};
use areyto_api::{ByteStream, ContentType};
use areyto_content_streams::testing::Films;
use areyto_content_streams::{avi, program};
use areyto_content_video::{Container, FILE_RECORD, StreamOutput, Video, VideoFile, kind, sniff};

/// Bytes of a header written bit by bit.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: u32,
}

impl Writer {
    fn put(&mut self, count: u32, value: u32) -> &mut Self {
        for at in (0..count).rev() {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = (value >> at & 1) as u8;
            *self.bytes.last_mut().expect("a byte") |= bit << (7 - self.bits % 8);
            self.bits += 1;
        }
        self
    }

    /// An unsigned Exp-Golomb number.
    fn golomb(&mut self, value: u32) -> &mut Self {
        let coded = value + 1;
        let width = 32 - coded.leading_zeros();
        self.put(width - 1, 0).put(width, coded)
    }
}

/// An H.264 sequence parameter set in a byte stream: High, level 4.0, 1920x1080 of 1920x1088, 23.976 a second.
fn sps() -> Vec<u8> {
    let mut set = Writer::default();
    set.put(8, 100).put(8, 0).put(8, 40).golomb(0);
    set.golomb(1).golomb(0).golomb(0).put(1, 0).put(1, 0);
    set.golomb(0).golomb(0).golomb(0);
    set.golomb(1).put(1, 0);
    set.golomb(119).golomb(67).put(1, 1).put(1, 1);
    set.put(1, 1).golomb(0).golomb(0).golomb(0).golomb(4);
    set.put(1, 1)
        .put(1, 1)
        .put(8, 1)
        .put(1, 0)
        .put(1, 0)
        .put(1, 0);
    set.put(1, 1).put(32, 1_001).put(32, 48_000).put(1, 1);
    set.put(1, 1);
    let mut unit = vec![0, 0, 1, 0x67];
    for byte in set.bytes {
        if byte <= 3 && unit.ends_with(&[0, 0]) {
            unit.push(3);
        }
        unit.push(byte);
    }
    unit
}

const AC3: [u8; 8] = [0x0b, 0x77, 0, 0, 0x1c, 0x40, 0xe1, 0];

/// A DTS core header: 5 channels and an effects channel at 48 kHz.
fn dts() -> Vec<u8> {
    let mut header = Writer::default();
    header
        .put(1, 1)
        .put(5, 31)
        .put(1, 0)
        .put(7, 15)
        .put(14, 1_023);
    header
        .put(6, 9)
        .put(4, 13)
        .put(5, 15)
        .put(5, 0)
        .put(3, 0)
        .put(2, 0);
    header.put(2, 2).put(16, 0);
    [&[0x7f, 0xfe, 0x80, 0x01][..], &header.bytes].concat()
}

/// Two MPEG-1 layer II frames of 128 kbit/s stereo at 44.1 kHz.
fn mp2() -> Vec<u8> {
    let mut frame = vec![0xff, 0xfd, 0x80, 0x00];
    frame.resize(417, 0);
    [frame.clone(), frame].concat()
}

/// A time stamp over five bytes, after four bits of `prefix`.
fn stamp(prefix: u8, time: u64) -> [u8; 5] {
    [
        prefix << 4 | ((time >> 30) as u8 & 7) << 1 | 1,
        (time >> 22) as u8,
        ((time >> 15) as u8) << 1 | 1,
        (time >> 7) as u8,
        (time as u8) << 1 | 1,
    ]
}

/// A program stream being written.
#[derive(Default)]
struct Ps {
    mpeg1: bool,
    bytes: Vec<u8>,
}

impl Ps {
    fn pack(&mut self, clock: u64) {
        self.bytes.extend([0, 0, 1, 0xba]);
        if self.mpeg1 {
            self.bytes.extend(stamp(2, clock));
            self.bytes.extend([0x80, 0x00, 0x01]);
        } else {
            self.bytes.extend([
                0x44 | ((clock >> 30) as u8 & 7) << 3 | ((clock >> 28) as u8 & 3),
                (clock >> 20) as u8,
                ((clock >> 15) as u8 & 31) << 3 | 4 | ((clock >> 13) as u8 & 3),
                (clock >> 5) as u8,
                (clock as u8 & 31) << 3 | 4,
                1,
                0x01,
                0x89,
                0xc3,
                0xf8,
            ]);
        }
    }

    fn packet(&mut self, id: u8, time: Option<u64>, payload: &[u8]) {
        let mut header = Vec::new();
        if self.mpeg1 {
            header.extend([0xff, 0xff]);
            match time {
                Some(time) => header.extend(stamp(2, time)),
                None => header.push(0x0f),
            }
        } else {
            match time {
                Some(time) => {
                    header.extend([0x80, 0x80, 5]);
                    header.extend(stamp(2, time));
                }
                None => header.extend([0x80, 0, 0]),
            }
        }
        self.bytes.extend([0, 0, 1, id]);
        let length = u16::try_from(header.len() + payload.len()).expect("a packet");
        self.bytes.extend(length.to_be_bytes());
        self.bytes.extend(header);
        self.bytes.extend(payload);
    }

    fn padding(&mut self, length: usize) {
        if length > 0 {
            self.bytes.extend([0, 0, 1, 0xbe]);
            self.bytes
                .extend(u16::try_from(length).expect("padding").to_be_bytes());
            self.bytes.extend(vec![0xff; length]);
        }
    }

    /// A program stream map naming the picture's stream type.
    fn map(&mut self, id: u8, stream_type: u8) {
        let body = [0xe0, 0xff, 0, 0, 0, 4, stream_type, id, 0, 0, 0, 0, 0, 0];
        self.bytes.extend([0, 0, 1, 0xbc, 0, body.len() as u8]);
        self.bytes.extend(body);
    }
}

/// A DVD's sequence header, its extension, a group and a picture: 720x480, 16:9, 29.97, interlaced, main profile.
/// The picture is the first its group shows.
const MPEG2_START: [u8; 36] = [
    0, 0, 1, 0xb3, 0x2d, 0x01, 0xe0, 0x34, 0xff, 0xff, 0xe0, 0x18, //
    0, 0, 1, 0xb5, 0x14, 0x82, 0x00, 0x01, 0x00, 0x00, //
    0, 0, 1, 0xb8, 0, 0, 0, 0, //
    0, 0, 1, 0x00, 0, 0,
];

/// A picture shown `reference`th in its group.
fn picture(reference: u16) -> [u8; 8] {
    let [high, low] = (reference << 6).to_be_bytes();
    [0, 0, 1, 0x00, high, low, 0, 0]
}
/// MPEG-1's, with no extension: 352x288 square pixels at 25.
const MPEG1_START: [u8; 24] = [
    0, 0, 1, 0xb3, 0x16, 0x01, 0x20, 0x13, 0xff, 0xff, 0xe0, 0x18, //
    0, 0, 1, 0xb8, 0, 0, 0, 0, //
    0, 0, 1, 0x00,
];

/// A picture's time in ticks, and the first's.
const FRAME: u64 = 3_003;
const FIRST: u64 = 45_000;

/// What a key picture's packet holds before the sequence header.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    /// The end of the picture before.
    End,
    /// A whole picture: the packet's time is that one's.
    Picture,
}

/// [`disc`] with every key picture beginning its packet, as a disc's do.
fn dvd(frames: u64, padding: usize) -> Vec<u8> {
    disc(frames, padding, Before::Nothing, false)
}

/// `frames` pictures at 29.97 of a DVD, a key picture every twelfth, with AC-3, DTS, LPCM and MP2 sound and one
/// subpicture, each picture's pack padded by `padding` bytes. After the start, the sound of a key picture comes in the
/// reverse of the tracks' order. A key picture's packet holds `before` ahead of its sequence header. With `split`, the
/// key picture itself begins in the next packet, after its headers.
fn disc(frames: u64, padding: usize, before: Before, split: bool) -> Vec<u8> {
    let shared = before == Before::Picture;
    let mut ps = Ps::default();
    for at in 0..frames {
        let time = FIRST + at * FRAME;
        ps.pack(at * FRAME);
        let key = at % 12 == 0;
        let reference = (at % 12) as u16;
        // The sequence header, its extension and the group's, then the picture's own header.
        let (headers, own) = MPEG2_START.split_at(30);
        match key {
            true => {
                let stamped = time - if shared && at > 0 { FRAME } else { 0 };
                let before = match before {
                    Before::End if at > 0 => vec![0x5a; 40],
                    Before::Picture if at > 0 => picture(11).to_vec(),
                    _ => Vec::new(),
                };
                match split {
                    false => ps.packet(0xe0, Some(stamped), &[&before, &MPEG2_START[..]].concat()),
                    true => {
                        ps.packet(0xe0, Some(stamped), &[&before, headers].concat());
                        // What begins in this one after the key picture is the next picture, and its time.
                        let both = [own, &picture(1)].concat();
                        ps.packet(0xe0, Some(time + FRAME), &both);
                    }
                }
            }
            false if shared && at % 12 == 11 => {}
            false if split && at % 12 == 1 => {}
            false => ps.packet(0xe0, Some(time), &picture(reference)),
        }
        if at % 4 == 0 {
            let heard = time - 600;
            let mut sounds = vec![
                (0xbd, [&[0x80, 1, 0, 1][..], &AC3].concat()),
                (0xbd, [&[0x88, 1, 0, 1][..], &dts()].concat()),
                (
                    0xbd,
                    [&[0xa0, 1, 0, 4, 0, 0x01, 0x80][..], &[0; 16]].concat(),
                ),
                (0xc0, mp2()),
            ];
            if at > 0 {
                sounds.reverse();
            }
            for (id, payload) in sounds {
                ps.packet(id, Some(heard), &payload);
            }
        }
        if at == 0 {
            ps.packet(0xbd, Some(time), &[0x20, 0, 4, 0, 0]);
        }
        ps.padding(padding);
    }
    ps.bytes
}

fn probed(bytes: &[u8]) -> Probed {
    Video
        .probe(&mut MockStream::new(bytes.to_vec()))
        .expect("probed")
}

fn file(probed: &Probed) -> VideoFile {
    let rows = probed
        .own
        .iter()
        .find(|rows| rows.record == FILE_RECORD)
        .expect("a file row");
    rows.read::<VideoFile>()
        .expect("rows")
        .into_iter()
        .next()
        .expect("one")
}

fn tracks(probed: &Probed) -> Vec<Track> {
    let shape: &Shape = probed.shape.as_ref().expect("a shape");
    shape.stream.as_ref().expect("a stream").tracks.clone()
}

fn length(probed: &Probed) -> Option<u64> {
    probed
        .shape
        .as_ref()
        .and_then(|shape| shape.stream.as_ref())
        .and_then(|stream| stream.duration_ms)
}

fn said(map: &Map, key: &str) -> String {
    let Some(value) = map.get(key) else {
        return String::new();
    };
    String::from_value(value).unwrap_or_else(|_| {
        u64::from_value(value).map_or_else(
            |_| f64::from_value(value).map_or_else(|_| format!("{value:?}"), |n| n.to_string()),
            |n| n.to_string(),
        )
    })
}

/// Each track as its kind, codec and the details named.
fn listed(probed: &Probed, keys: &[&str]) -> Vec<String> {
    tracks(probed)
        .iter()
        .map(|track| {
            let mut line = format!("{} {}", track.kind, track.codec.as_deref().unwrap_or("-"));
            for key in keys {
                let value = said(&track.detail, key);
                if !value.is_empty() {
                    line.push_str(&format!(" {value}"));
                }
            }
            line
        })
        .collect()
}

const SHOWN: [&str; 7] = [
    "width",
    "height",
    detail::FRAME_RATE,
    "aspect",
    "channels",
    "sample_rate",
    detail::CODECS,
];

#[test]
fn a_program_stream_is_told_by_its_pack_header() {
    assert_eq!(sniff(&dvd(1, 0)), Some(Container::MpegPs));
    let mut old = Ps {
        mpeg1: true,
        ..Ps::default()
    };
    old.pack(0);
    assert_eq!(sniff(&old.bytes), Some(Container::MpegPs));
    assert_eq!(Container::MpegPs.name(), "mpegps");
    assert_eq!(Container::MpegPs.mime(), "video/mpeg");
    // A sequence header alone is video with no program stream around it.
    assert_eq!(sniff(&MPEG2_START), None);
    assert_eq!(sniff(&[0, 0, 1, 0xba, 0x10, 0, 0, 0]), None);
}

#[test]
fn a_disc_s_tracks_are_listed_in_the_order_they_appear() {
    let found = probed(&dvd(300, 0));
    assert_eq!(
        listed(&found, &SHOWN),
        [
            "video mpeg2 720 480 29.97 16:9 mp4v.61",
            "audio ac3 6 48000 ac-3",
            "audio dts 6 48000 dtsc",
            "audio pcm 2 48000 1",
            "audio mp2 2 44100 mp4a.69",
            "subtitle vobsub",
        ]
    );
    let picture = &tracks(&found)[0].detail;
    assert_eq!(said(picture, detail::PROFILE), "Main");
    assert_eq!(said(picture, detail::LEVEL), "Main");
    assert_eq!(
        picture
            .get(detail::INTERLACED)
            .and_then(|v| bool::from_value(v).ok()),
        Some(true)
    );
    assert_eq!(said(&tracks(&found)[3].detail, detail::BIT_DEPTH), "16");
    // From the earliest sound, 600 ticks before the first picture, to the end of the last picture.
    assert_eq!(length(&found), Some((600 + 300 * FRAME) / 90));
    let row = file(&found);
    assert_eq!(
        (row.format.as_str(), row.width, row.height, row.duration_ms),
        ("mpegps", Some(720), Some(480), length(&found))
    );
}

#[test]
fn an_mpeg1_system_stream_holds_mpeg1_pictures() {
    let mut ps = Ps {
        mpeg1: true,
        ..Ps::default()
    };
    for at in 0..250u64 {
        ps.pack(at * 3_600);
        let time = FIRST + at * 3_600;
        let other = picture((at % 10) as u16);
        let picture: &[u8] = if at % 10 == 0 { &MPEG1_START } else { &other };
        ps.packet(0xe0, Some(time), picture);
        ps.packet(0xc0, (at % 2 == 0).then_some(time), &mp2());
    }
    let found = probed(&ps.bytes);
    assert_eq!(
        listed(&found, &SHOWN),
        [
            "video mpeg1 352 288 25 mp4v.6a",
            "audio mp2 2 44100 mp4a.69"
        ]
    );
    assert_eq!(length(&found), Some(10_000));
}

#[test]
fn a_program_stream_map_says_h264() {
    let mut ps = Ps::default();
    ps.pack(0);
    ps.map(0xe0, 0x1b);
    for at in 0..48u64 {
        ps.pack(at * 3_754);
        ps.packet(0xe0, Some(FIRST + at * 3_754), &sps());
    }
    let found = probed(&ps.bytes);
    assert_eq!(
        listed(&found, &SHOWN),
        ["video h264 1920 1080 23.976 avc1.640028"]
    );
    let picture = &tracks(&found)[0].detail;
    assert_eq!(said(picture, detail::PROFILE), "High");
    assert_eq!(said(picture, detail::LEVEL), "4.0");
    // 48 pictures of 3,754 ticks, as the stream's own rate rounds to.
    assert_eq!(length(&found), Some((47 * 3_754 + 3_753) / 90));
}

#[test]
fn a_clock_that_begins_again_gives_no_length() {
    let joined = |first: u64, second: u64, padding: usize| {
        [dvd(first, padding), dvd(second, padding)].concat()
    };
    // Within the first bytes read, and far past them, the second part longer than the first either way.
    for bytes in [joined(120, 300, 0), joined(600, 1_800, 8_000)] {
        let found = probed(&bytes);
        assert_eq!(length(&found), None);
        assert_eq!(tracks(&found).len(), 6, "the tracks are read all the same");
    }
    // A part joined on so near the end that only the last clock shows it.
    let found = probed(&joined(900, 60, 8_000));
    assert_eq!(length(&found), None);
}

/// The five bytes of a time stamp, read.
fn read_stamp(b: &[u8]) -> u64 {
    let [a, b, c, d, e] = <[u8; 5]>::try_from(&b[..5])
        .expect("a stamp")
        .map(u64::from);
    ((a >> 1) & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1
}

/// Each sound packet's stream and sub-stream, and the first picture packet's time and payload, of what a reading gives.
fn packets(bytes: &[u8]) -> (Vec<(u8, u8)>, Option<u64>, Vec<u8>) {
    let (mut sounds, mut time, mut picture) = (Vec::new(), None, Vec::new());
    let mut at = 0;
    while at + 6 <= bytes.len() {
        assert_eq!(&bytes[at..at + 3], [0, 0, 1], "a unit at {at}");
        let id = bytes[at + 3];
        if id == 0xba {
            at += if bytes[at + 4] >> 4 == 2 { 12 } else { 14 };
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 4], bytes[at + 5]]));
        let body = &bytes[at + 6..at + 6 + length];
        // Padding has no header of its own.
        if id != 0xbe {
            // MPEG-2's header says how long it is; MPEG-1's is stuffing and then a time.
            let (stamped, payload) = if body[0] & 0xc0 == 0x80 {
                let stamped = (body[1] & 0x80 != 0).then(|| read_stamp(&body[3..]));
                (stamped, &body[3 + usize::from(body[2])..])
            } else {
                let from = body.iter().take_while(|&&b| b == 0xff).count();
                match body[from] >> 4 {
                    2 => (Some(read_stamp(&body[from..])), &body[from + 5..]),
                    _ => (None, &body[from + 1..]),
                }
            };
            match id {
                0xbd => sounds.push((id, payload[0])),
                0xc0 => sounds.push((id, 0)),
                0xe0 if picture.is_empty() => (time, picture) = (stamped, payload.to_vec()),
                _ => {}
            }
        }
        at += 6 + length;
    }
    (sounds, time, picture)
}

#[test]
fn a_key_picture_that_shares_its_packet_is_timed_by_the_pictures_after_it() {
    // The key picture's own time, not that of the picture before it, which its packet is stamped with; and where the
    // picture itself begins only in the packet after its headers'.
    let key = (29_000 * 90 / FRAME) / 12 * 12;
    for (before, split) in [
        (Before::Picture, false),
        (Before::Nothing, true),
        (Before::Picture, true),
    ] {
        let bytes = disc(1_800, 4_000, before, split);
        let timing = program::head(&mut Cursor::new(&bytes))
            .expect("read")
            .timing();
        assert_eq!(timing.origin, FIRST, "{before:?} {split}");
        let (_, begins) = program::begin(Cursor::new(&bytes), bytes.len() as u64, &timing, 30_000)
            .expect("begun");
        assert_eq!(begins, key * FRAME / 90, "{before:?} {split}");
    }
}

#[test]
fn a_reading_s_first_picture_packet_begins_at_the_sequence_header_with_its_own_time() {
    // A demuxer gives a packet's time to what is first in it: the end of the picture before would take the key
    // picture's.
    let key = (29_000 * 90 / FRAME) / 12 * 12;
    for (before, split) in [
        (Before::Nothing, false),
        (Before::End, false),
        (Before::Picture, false),
        (Before::Picture, true),
    ] {
        let bytes = disc(1_800, 4_000, before, split);
        let timing = program::head(&mut Cursor::new(&bytes))
            .expect("read")
            .timing();
        let (mut reading, _) =
            program::begin(Cursor::new(&bytes), bytes.len() as u64, &timing, 30_000)
                .expect("begun");
        let mut read = Vec::new();
        reading.read_to_end(&mut read).expect("read");
        let (_, time, picture) = packets(&read);
        assert_eq!(time, Some(FIRST + key * FRAME), "{before:?} {split}");
        assert_eq!(picture[..30], MPEG2_START[..30], "{before:?} {split}");
    }
}

#[test]
fn an_mpeg1_stream_begun_in_the_middle_has_its_first_picture_stamped_too() {
    let mut ps = Ps {
        mpeg1: true,
        ..Ps::default()
    };
    for at in 0..1_800 {
        let time = FIRST + at * FRAME;
        ps.pack(at * FRAME);
        match at % 12 {
            0 => ps.packet(0xe0, Some(time), &[&[0x5a; 40][..], &MPEG1_START].concat()),
            reference => ps.packet(0xe0, Some(time), &picture(reference as u16)),
        }
        ps.padding(1_000);
    }
    let timing = program::head(&mut Cursor::new(&ps.bytes))
        .expect("read")
        .timing();
    let (mut reading, begins) = program::begin(
        Cursor::new(&ps.bytes),
        ps.bytes.len() as u64,
        &timing,
        30_000,
    )
    .expect("begun");
    let mut read = Vec::new();
    reading.read_to_end(&mut read).expect("read");
    let (_, time, picture) = packets(&read);
    let time = time.expect("stamped");
    assert_eq!(begins, (time - timing.origin) / 90);
    assert!((27_000..=29_000).contains(&begins), "{begins}");
    assert_eq!(picture, MPEG1_START);
}

#[test]
fn a_program_stream_is_read_from_a_key_picture_before_the_time_asked() {
    let bytes = dvd(1_800, 4_000);
    let size = bytes.len() as u64;
    let head = program::head(&mut Cursor::new(&bytes)).expect("read");
    let timing = head.timing();
    assert_eq!(timing.origin, FIRST);
    assert_eq!(
        timing.sounds,
        [
            (0xbd, Some(0x80)),
            (0xbd, Some(0x88)),
            (0xbd, Some(0xa0)),
            (0xc0, None)
        ]
    );
    let from = |at_ms| {
        let (mut reading, begins) =
            program::begin(Cursor::new(&bytes), size, &timing, at_ms).expect("begun");
        let mut read = Vec::new();
        reading.read_to_end(&mut read).expect("read");
        (read, begins)
    };
    // A second before 30 s: the last key picture at or before 29 s of the pictures' clock.
    let (read, begins) = from(30_000);
    let key = (29_000 * 90 / FRAME) / 12 * 12;
    assert_eq!(begins, key * FRAME / 90);
    assert_eq!(&read[..4], [0, 0, 1, 0xba]);
    let (sounds, _, picture) = packets(&read);
    assert_eq!(picture, MPEG2_START);
    // The tracks appear in the file's own order, whatever came first where the reading begins.
    let mut order = sounds.clone();
    let mut seen = Vec::new();
    order.retain(|sound| {
        let new = !seen.contains(sound);
        seen.push(*sound);
        new
    });
    assert_eq!(order, [(0xbd, 0x80), (0xbd, 0x88), (0xbd, 0xa0), (0xc0, 0)]);
    // What follows the beginning is the file's own bytes, to its end.
    assert!(read.ends_with(&bytes[bytes.len() - 100_000..]));
    // Within the first second, the whole file.
    let (read, begins) = from(900);
    assert_eq!((read == bytes, begins), (true, 0));
}

// ---- AVI ----

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend(u32::try_from(body.len()).expect("a chunk").to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn list(form: &[u8; 4], body: &[u8]) -> Vec<u8> {
    chunk(b"LIST", &[&form[..], body].concat())
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn avih(frame_us: u32, frames: u32, width: u32, height: u32) -> Vec<u8> {
    chunk(
        b"avih",
        &words(&[
            frame_us, 0, 0, 0x10, frames, 0, 2, 0, width, height, 0, 0, 0, 0,
        ]),
    )
}

fn strh(
    kind: &[u8; 4],
    handler: &[u8; 4],
    scale: u32,
    rate: u32,
    length: u32,
    size: u32,
) -> Vec<u8> {
    let body = [
        &kind[..],
        handler,
        &words(&[0, 0, 0, scale, rate, 0, length, 0, 0, size, 0, 0]),
    ]
    .concat();
    chunk(b"strh", &body)
}

fn bitmap(width: u32, height: u32, code: &[u8; 4], private: &[u8]) -> Vec<u8> {
    let body = [
        &words(&[40, width, height, 0x0018_0001])[..],
        code,
        &words(&[0, 0, 0, 0, 0]),
        private,
    ]
    .concat();
    chunk(b"strf", &body)
}

fn wave(tag: u16, channels: u16, rate: u32, block: u16, bits: u16) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(tag.to_le_bytes());
    body.extend(channels.to_le_bytes());
    body.extend(rate.to_le_bytes());
    body.extend((rate * u32::from(channels) * 2).to_le_bytes());
    body.extend(block.to_le_bytes());
    body.extend(bits.to_le_bytes());
    body.extend(0u16.to_le_bytes());
    chunk(b"strf", &body)
}

/// A film of 25 frames a second with a key frame every tenth, and sound in chunks of 24 ms that lead the pictures by
/// half a second. Each chunk begins with its number.
struct Film {
    frames: u32,
    /// Whether it has an OpenDML index of two parts, the second in a `RIFF AVIX`.
    parted: bool,
    /// Whether the old index's offsets count from the file's beginning.
    absolute: bool,
    /// Frames at the beginning that a capture dropped: empty chunks.
    dropped: u32,
}

impl Film {
    const PLAIN: Film = Film {
        frames: 100,
        parted: false,
        absolute: false,
        dropped: 0,
    };

    fn made(&self) -> Vec<u8> {
        let sounds_all = self.frames * 40 / 24;
        // Each chunk of the media: its track, number and whether it is a key frame.
        let mut media = Vec::new();
        let mut sound = 0;
        for frame in 0..self.frames {
            while sound < sounds_all && sound * 24 <= frame * 40 + 500 {
                media.push((1usize, sound, true));
                sound += 1;
            }
            media.push((0, frame, frame % 10 == 0 && frame >= self.dropped));
        }
        media.extend((sound..sounds_all).map(|sound| (1, sound, true)));

        let indx = |track: usize| {
            let mut body = Vec::new();
            body.extend(4u16.to_le_bytes());
            body.extend([0, 0]);
            body.extend(2u32.to_le_bytes());
            body.extend(if track == 0 { b"00dc" } else { b"01wb" });
            body.extend([0; 12]);
            // Offsets are written once they are known.
            body.extend([0; 32]);
            chunk(b"indx", &body)
        };
        let stream = |track: usize| {
            let mut body = match track {
                0 => [
                    strh(b"vids", b"XVID", 1, 25, self.frames, 0),
                    bitmap(640, 360, b"XVID", &[]),
                ]
                .concat(),
                _ => [
                    strh(b"auds", &[1, 0, 0, 0], 1_152, 48_000, sounds_all, 0),
                    wave(0x55, 2, 48_000, 1_152, 0),
                ]
                .concat(),
            };
            if self.parted {
                body.extend(indx(track));
            }
            list(b"strl", &body)
        };
        let mut header = [avih(40_000, self.frames, 640, 360), stream(0), stream(1)].concat();
        if self.parted {
            header.extend(list(b"odml", &chunk(b"dmlh", &words(&[self.frames]))));
        }
        let header = list(b"hdrl", &header);
        let info = list(b"INFO", &chunk(b"INAM", b"Part Two\0"));

        let mut out = b"RIFF\0\0\0\0AVI ".to_vec();
        out.extend(&header);
        out.extend(info);

        let parts = if self.parted { 2 } else { 1 };
        let mut old = Vec::new();
        let mut indexes = [Vec::new(), Vec::new()];
        for part in 0..parts {
            if part > 0 {
                out.extend(b"RIFF\0\0\0\0AVIX");
            }
            let begins = out.len();
            out.extend(b"LIST\0\0\0\0movi");
            let movi = begins + 8;
            let share = media.len() / parts;
            let mine = &media[part * share..if part + 1 == parts {
                media.len()
            } else {
                (part + 1) * share
            }];
            let mut entries = [Vec::new(), Vec::new()];
            for &(track, number, key) in mine {
                let id: &[u8; 4] = if track == 0 { b"00dc" } else { b"01wb" };
                let mut body = number.to_le_bytes().to_vec();
                body.extend(vec![0; 21]);
                if track == 0 && number < self.dropped {
                    body.clear();
                }
                let at = out.len();
                out.extend(chunk(id, &body));
                let size = body.len() as u32;
                entries[track].push(((at + 8 - movi) as u32, size | u32::from(!key) << 31));
                let offset = if self.absolute { at } else { at - movi };
                old.extend(id);
                old.extend(words(&[if key { 0x10 } else { 0 }, offset as u32, size]));
            }
            if self.parted {
                for (track, entries) in entries.iter().enumerate() {
                    let mut body = Vec::new();
                    body.extend(2u16.to_le_bytes());
                    body.extend([0, 1]);
                    body.extend((entries.len() as u32).to_le_bytes());
                    body.extend(if track == 0 { b"00dc" } else { b"01wb" });
                    body.extend((movi as u64).to_le_bytes());
                    body.extend([0; 4]);
                    for (offset, size) in entries {
                        body.extend(words(&[*offset, *size]));
                    }
                    indexes[track].push(out.len() as u64);
                    out.extend(chunk(if track == 0 { b"ix00" } else { b"ix01" }, &body));
                }
            }
            let size = (out.len() - begins - 8) as u32;
            out[begins + 4..begins + 8].copy_from_slice(&size.to_le_bytes());
        }
        if self.parted {
            let mut from = 0;
            for offsets in &indexes {
                let at = from
                    + out[from..]
                        .windows(4)
                        .position(|w| w == b"indx")
                        .expect("an index of indexes");
                for (n, offset) in offsets.iter().enumerate() {
                    let entry = at + 8 + 24 + 16 * n;
                    out[entry..entry + 8].copy_from_slice(&offset.to_le_bytes());
                }
                from = at + 4;
            }
        } else {
            out.extend(chunk(b"idx1", &old));
        }
        out
    }
}

/// The frame numbers and sound chunk numbers a reading gives, and its header list.
fn chunks_of(bytes: &[u8]) -> (Vec<u32>, Vec<u32>) {
    let (mut frames, mut sounds) = (Vec::new(), Vec::new());
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("4")) as usize;
        if id == b"RIFF"
            || id == b"LIST"
                && &bytes[at + 8..at + 12] != b"hdrl"
                && &bytes[at + 8..at + 12] != b"INFO"
        {
            at += 12;
            continue;
        }
        let number = || u32::from_le_bytes(bytes[at + 8..at + 12].try_into().expect("4"));
        match id {
            b"00dc" => frames.push(number()),
            b"01wb" => sounds.push(number()),
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    (frames, sounds)
}

fn avi_from(bytes: &[u8], at_ms: u64) -> (Vec<u8>, u64) {
    let header = avi::header(&mut Cursor::new(bytes)).expect("a header");
    assert!(avi::indexed(&mut Cursor::new(bytes), &header).expect("read"));
    let (mut reading, begins) = avi::begin(Cursor::new(bytes), &header, at_ms).expect("begun");
    let mut read = Vec::new();
    reading.read_to_end(&mut read).expect("read");
    (read, begins)
}

#[test]
fn an_avi_is_read_from_its_header_list() {
    let bytes = Film::PLAIN.made();
    let found = probed(&bytes);
    assert_eq!(
        listed(&found, &SHOWN),
        ["video mpeg4 640 360 25 mp4v.20", "audio mp3 2 48000 mp3"]
    );
    assert_eq!(said(&tracks(&found)[0].detail, "tag"), "XVID");
    assert_eq!(length(&found), Some(4_000));
    assert_eq!(said(&found.facts, "title"), "Part Two");
    let row = file(&found);
    assert_eq!(
        (row.format.as_str(), row.width, row.height, row.duration_ms),
        ("avi", Some(640), Some(360), Some(4_000))
    );
    // Cut before its media, the header still says it all.
    let media = bytes.windows(4).position(|w| w == b"movi").expect("movi");
    let cut = probed(&bytes[..media + 4]);
    assert_eq!((tracks(&cut).len(), length(&cut)), (2, Some(4_000)));
}

#[test]
fn an_avi_names_its_codecs_by_four_characters_and_format_tags() {
    let film = |code: &[u8; 4], private: &[u8], sound: Vec<u8>| {
        let video = list(
            b"strl",
            &[
                strh(b"vids", code, 1_001, 30_000, 300, 0),
                bitmap(320, 240, code, private),
                chunk(b"strn", b"Main\0"),
            ]
            .concat(),
        );
        let audio = list(
            b"strl",
            &[strh(b"auds", &[0; 4], 4, 125, 100, 0), sound].concat(),
        );
        let header = list(
            b"hdrl",
            &[avih(33_366, 300, 320, 240), video, audio].concat(),
        );
        let body = [header, list(b"movi", &[])].concat();
        [&b"RIFF\0\0\0\0AVI "[..], &body].concat()
    };
    let ac3 = || wave(0x2000, 6, 48_000, 1_536, 0);
    for (code, codec) in [
        (b"DIVX", "mpeg4"),
        (b"xvid", "mpeg4"),
        (b"DX50", "mpeg4"),
        (b"FMP4", "mpeg4"),
        (b"DIV3", "msmpeg4v3"),
        (b"MP42", "msmpeg4v2"),
        (b"H264", "h264"),
        (b"MJPG", "mjpeg"),
        (b"MPG1", "mpeg1"),
    ] {
        let found = probed(&film(code, &[], ac3()));
        assert_eq!(tracks(&found)[0].codec.as_deref(), Some(codec), "{code:?}");
        assert_eq!(said(&tracks(&found)[0].detail, "name"), "Main");
        assert_eq!(length(&found), Some(10_010));
    }
    // H.264's own parameter sets say its profile and level.
    let found = probed(&film(b"H264", &sps(), ac3()));
    assert_eq!(
        said(&tracks(&found)[0].detail, detail::CODECS),
        "avc1.640028"
    );
    for (sound, codec, channels) in [
        (ac3(), "ac3", "6"),
        (wave(0x2001, 6, 48_000, 1, 0), "dts", "6"),
        (wave(0x0001, 2, 44_100, 4, 16), "pcm", "2"),
        (wave(0x00ff, 2, 48_000, 1, 16), "aac", "2"),
        (wave(0x674f, 2, 48_000, 1, 0), "vorbis", "2"),
        (wave(0x0055, 1, 22_050, 576, 0), "mp3", "1"),
    ] {
        let found = probed(&film(b"XVID", &[], sound));
        let track = &tracks(&found)[1];
        assert_eq!(track.codec.as_deref(), Some(codec));
        assert_eq!(said(&track.detail, "channels"), channels, "{codec}");
    }
}

#[test]
fn an_avi_is_read_from_a_key_frame_with_the_sound_of_that_moment() {
    for absolute in [false, true] {
        let bytes = Film {
            absolute,
            ..Film::PLAIN
        }
        .made();
        // A second before 3 s is frame 50, and it is a key frame.
        let (read, begins) = avi_from(&bytes, 3_000);
        assert_eq!(begins, 2_000);
        assert_eq!(&read[..4], b"RIFF");
        let (frames, sounds) = chunks_of(&read);
        assert_eq!(frames, (50..100).collect::<Vec<_>>());
        // The chunk whose middle is at or past 2 s on: those before the frame in the file, and the rest.
        assert_eq!(sounds, (83..166).collect::<Vec<_>>());
        let (read, begins) = avi_from(&bytes, 900);
        assert_eq!((read == bytes, begins), (true, 0));
    }
}

#[test]
fn a_capture_that_dropped_its_first_frames_begins_at_its_first_picture() {
    let bytes = Film {
        dropped: 5,
        ..Film::PLAIN
    }
    .made();
    // Frames 0 to 4 are empty and 5 to 9 need the key frame before them: the first is frame 10, at 400 ms.
    let (read, begins) = avi_from(&bytes, 0);
    assert_eq!((read == bytes, begins), (true, 400));
    // Begun in the middle, the empty frames are counted still.
    assert_eq!(avi_from(&bytes, 3_000).1, 2_000);
    assert_eq!(avi_from(&Film::PLAIN.made(), 0).1, 0);
}

#[test]
fn an_opendml_file_is_one_film_of_all_its_parts() {
    let bytes = Film {
        parted: true,
        ..Film::PLAIN
    }
    .made();
    assert_eq!(length(&probed(&bytes)), Some(4_000));
    // In the second part of the file.
    let (read, begins) = avi_from(&bytes, 4_000);
    assert_eq!(begins, 2_800);
    let (frames, sounds) = chunks_of(&read);
    assert_eq!(frames, (70..100).collect::<Vec<_>>());
    assert_eq!(sounds, (117..166).collect::<Vec<_>>());
    // The index of indexes is no part of a reading: its offsets are of the file.
    assert!(!read.windows(4).any(|w| w == b"indx"));
}

/// A file, counting the bytes read of it.
struct Counted {
    file: Cursor<Vec<u8>>,
    read: usize,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(buffer)?;
        self.read += read;
        Ok(read)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}

#[test]
fn parts_of_an_index_that_overlap_are_not_read_again() {
    // 4,096 places 32 bytes apart, each the head of a part that says it runs for four billion entries.
    const PARTS: u32 = 4_096;
    let mut head = b"ix00".to_vec();
    head.extend(words(&[24, 0x0100_0002, u32::MAX]));
    head.extend(b"00dc");
    head.extend([0; 12]);
    assert_eq!(head.len(), 32);
    let of_indexes = |from: u64| {
        let mut body = [4, 0, 0, 0].to_vec();
        body.extend(PARTS.to_le_bytes());
        body.extend(b"00dc");
        body.extend([0; 12]);
        for part in 0..u64::from(PARTS) {
            body.extend((from + 32 * part).to_le_bytes());
            body.extend([0; 8]);
        }
        chunk(b"indx", &body)
    };
    let made = |from: u64| {
        let stream = [
            strh(b"vids", b"XVID", 1, 25, 100, 0),
            bitmap(16, 16, b"XVID", &[]),
            of_indexes(from),
        ]
        .concat();
        let header = list(b"hdrl", &list(b"strl", &stream));
        let media = list(b"movi", &chunk(b"JUNK", &head.repeat(PARTS as usize)));
        [&b"RIFF\0\0\0\0AVI "[..], &header, &media].concat()
    };
    let parts = made(0)
        .windows(4)
        .rposition(|w| w == b"JUNK")
        .expect("the parts")
        + 8;
    let bytes = made(parts as u64);
    let size = bytes.len();
    let mut file = Counted {
        file: Cursor::new(bytes),
        read: 0,
    };
    let header = avi::header(&mut file).expect("a header");
    file.read = 0;
    // Past every time the parts hold, so none is left unread for being late.
    avi::begin(&mut file, &header, u64::MAX).expect("begun");
    assert!(file.read <= 2 * size, "{} bytes read of {size}", file.read);
}

// ---- Offered ----

/// A node with the test engine and the outlet of playlists, over a mock's loan.
struct Node(Object<dyn Lent>);

impl Lent for Node {
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.0.open(offset)
    }

    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.0.beside(name)
    }

    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        self.0.engines()
    }

    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        self.0.run(engine, open, wake)
    }

    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(vec![OutletInfo {
            id: "cibucan_hls".to_string(),
            format: "application/vnd.apple.mpegurl".to_string(),
            entry: "index.m3u8".to_string(),
            takes: vec!["video/mp2t".to_string()],
            whole: true,
            ..OutletInfo::default()
        }])
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        self.0.recall(name)
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.0.remember(name, bytes)
    }
}

/// What the output offers of `bytes` to a player of H.264 with AC-3 or AAC.
fn offered(bytes: &[u8], format: &str) -> Offers {
    let found = probed(bytes);
    let item = OutputItem {
        id: "film".to_string(),
        content_type: "video".to_string(),
        item_kind: kind::MOVIE.to_string(),
        format: Some(format.to_string()),
        shape: found.shape.expect("a shape"),
        facets: Map::new(),
        beside: Vec::new(),
    };
    let ask = OutputAsk {
        takes: vec![OutputTake {
            piece_format: None,
            format: "application/vnd.apple.mpegurl; codecs=\"avc1.640034,mp4a.40.2,ac-3\""
                .to_string(),
            limits: Map::new(),
        }],
        ..OutputAsk::default()
    };
    let lent = MockLent::new(bytes.to_vec()).with_step("films", Arc::new(Films));
    StreamOutput::default()
        .offers(item, ask, Node(lent.lend()).into_object())
        .expect("offers")
}

#[test]
fn a_program_stream_and_an_avi_are_offered_converted() {
    let disc = offered(&dvd(300, 0), "video/mpeg");
    let first = disc
        .offers
        .first()
        .unwrap_or_else(|| panic!("{:?}", disc.why));
    // The test engine hands a picture on or encodes it with AAC: it has no way that keeps AC-3 beside H.264.
    assert!(first.key.starts_with("v0h264-a0aac"), "{}", first.key);
    assert!(
        first
            .differs
            .iter()
            .any(|w| w == "picture converted from MPEG-2 to H.264"),
        "{:?}",
        first.differs
    );
    assert_eq!(
        disc.original
            .and_then(|original| original.format)
            .as_deref(),
        Some("video/mpeg; codecs=\"mp4v.61,ac-3\"")
    );

    let film = offered(&Film::PLAIN.made(), "video/x-msvideo");
    let first = film
        .offers
        .first()
        .unwrap_or_else(|| panic!("{:?}", film.why));
    assert!(first.key.starts_with("v0h264-a0aac"), "{}", first.key);
}

#[test]
fn an_avi_with_no_index_is_not_begun_in_the_middle() {
    let mut bytes = Film::PLAIN.made();
    let index = bytes.windows(4).rposition(|w| w == b"idx1").expect("idx1");
    bytes.truncate(index);
    let found = offered(&bytes, "video/x-msvideo");
    assert!(found.offers.is_empty());
    assert!(
        found
            .why
            .iter()
            .any(|why| why.contains("part of the way through")),
        "{:?}",
        found.why
    );
}

// ---- Files made to mislead ----

fn refused(bytes: &[u8]) -> String {
    let why = Video
        .probe(&mut MockStream::new(bytes.to_vec()))
        .expect_err("refused");
    assert_eq!(why.status, Status::GUATIAO_ERR_BAD_VALUE, "{why}");
    why.message().to_string()
}

#[test]
fn a_program_stream_made_to_mislead_ends_in_words() {
    let mut packs = Ps::default();
    for at in 0..50_000 {
        packs.pack(at);
    }
    let mut padding = Ps::default();
    padding.pack(0);
    for _ in 0..200 {
        padding.padding(60_000);
    }
    let mut empty = Ps::default();
    empty.pack(0);
    for _ in 0..100_000 {
        empty.bytes.extend([0, 0, 1, 0xbe, 0, 0]);
    }
    let cut = dvd(1, 0)[..12].to_vec();
    for bytes in [packs.bytes, padding.bytes, empty.bytes, cut] {
        let why = refused(&bytes);
        assert!(why.contains("no track"), "{why}");
    }
    // A packet that says more than the file holds gives what is there.
    let mut long = Ps::default();
    long.pack(0);
    long.packet(0xc0, Some(FIRST), &mp2());
    let at = long.bytes.len() - 6 - mp2().len() - 8;
    long.bytes[at + 4..at + 6].copy_from_slice(&[0xff, 0xff]);
    assert_eq!(tracks(&probed(&long.bytes)).len(), 1);
    // Every sub-stream of private stream 1 in turn: the tracks stay few.
    let mut many = Ps::default();
    many.pack(0);
    for sub in (0..=255u8).cycle().take(100_000) {
        many.packet(0xbd, None, &[sub, 0, 0, 1, 0, 0, 0, 0]);
    }
    assert!(tracks(&probed(&many.bytes)).len() <= program::MAX_STREAMS);
}

#[test]
fn an_avi_made_to_mislead_ends_in_words() {
    let riff = |body: &[u8]| [&b"RIFF\0\0\0\0AVI "[..], body].concat();
    let stream = list(
        b"strl",
        &[
            strh(b"vids", b"XVID", 1, 25, 10, 0),
            bitmap(16, 16, b"XVID", &[]),
        ]
        .concat(),
    );
    let header = list(b"hdrl", &stream);

    // A header list that says it runs for gigabytes.
    let mut huge = riff(&header);
    huge[16..20].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    assert!(refused(&huge).contains("bytes"));

    // Empty chunks without end, and padding without end, with no media.
    let empty = riff(&[header.clone(), chunk(b"JUNK", &[]).repeat(100_000)].concat());
    assert!(refused(&empty).contains("no media list"));
    let padding = riff(&[header.clone(), chunk(b"JUNK", &[0; 4_096]).repeat(5_000)].concat());
    assert!(refused(&padding).contains("no media list"));

    // A hundred thousand streams.
    let many = riff(
        &[
            list(b"hdrl", &list(b"strl", &[]).repeat(100_000)),
            list(b"movi", &[]),
        ]
        .concat(),
    );
    assert!(refused(&many).contains("64 streams"));

    // Chunks that say they hold more than the list they are in, and itself among them.
    let mut inside = list(
        b"strl",
        &[
            strh(b"vids", b"XVID", 1, 25, 10, 0),
            chunk(b"LIST", b"strl"),
        ]
        .concat(),
    );
    inside[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let found = riff(&[list(b"hdrl", &inside), list(b"movi", &[])].concat());
    assert_eq!(tracks(&probed(&found)).len(), 1);

    // Nothing at all.
    assert!(refused(&riff(&[])).contains("no stream"));
    assert!(refused(b"RIFF\0\0\0\0AVI ").contains("no stream"));
}

#[test]
fn an_index_that_lies_ends_the_reading() {
    let film = Film::PLAIN.made();
    let index = film.windows(4).rposition(|w| w == b"idx1").expect("idx1");
    // Every offset past the file's end, every size the most there is, and lists that hold themselves.
    for field in [8, 12] {
        let mut lying = film.clone();
        for entry in lying[index + 8..].as_chunks_mut::<16>().0 {
            entry[field..field + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        let (read, _) = avi_from(&lying, 3_000);
        assert!(read.len() <= lying.len() + 8_192);
    }
    let mut looping = film.clone();
    // Past the key frame the reading begins at, where it reads the file in order.
    let later = [&b"00dc"[..], &25u32.to_le_bytes(), &60u32.to_le_bytes()].concat();
    let at = looping
        .windows(12)
        .position(|w| w == later)
        .expect("frame 60");
    looping[at..at + 12].copy_from_slice(b"LIST\xff\xff\xff\xffrec ");
    let (read, _) = avi_from(&looping, 3_000);
    assert!(read.len() <= looping.len() + 8_192);

    // An OpenDML part that says four billion entries.
    let mut parted = Film {
        parted: true,
        ..Film::PLAIN
    }
    .made();
    let part = parted.windows(4).position(|w| w == b"ix00").expect("ix00");
    parted[part + 12..part + 16].copy_from_slice(&u32::MAX.to_le_bytes());
    let (read, _) = avi_from(&parted, 3_000);
    assert!(read.len() <= parted.len() + 8_192);
}

#[test]
fn files_of_these_names_are_videos() {
    for (name, bytes, format) in [
        ("Film (2001).vob", dvd(1, 0), "video/mpeg"),
        ("Film (2001).mpg", dvd(1, 0), "video/mpeg"),
        ("Film (2001).avi", Film::PLAIN.made(), "video/x-msvideo"),
    ] {
        let found = Video
            .recognise(Probe {
                name: name.to_string(),
                head: Some(Bytes::from(bytes)),
                ..Probe::default()
            })
            .expect("recognised");
        assert_eq!(
            (
                found.item_kind.as_str(),
                found.confidence,
                found.format.as_deref()
            ),
            (kind::MOVIE, 90, Some(format)),
            "{name}"
        );
    }
}
